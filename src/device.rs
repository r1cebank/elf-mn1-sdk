use crate::{
    calibration::CALIBRATION_SIZE,
    protocol::{Decoder, EyePose, Frame, LOGGING_REQUEST, Notification, SUCCESS},
};
use std::{
    io::{self, Write},
    thread,
    time::{Duration, Instant},
};

const IO_TIMEOUT: Duration = Duration::from_secs(2);
/// Send the tracking-status getter this often during a long-running camera session.
pub const CAMERA_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(60);

/// Synchronous transport for one channel. Use absolute monotonic deadlines and return TimedOut on expiry.
pub trait Transport {
    /// Return at least one byte, or an error, by the deadline.
    fn read(&mut self, bytes: &mut [u8], deadline: Instant) -> io::Result<usize>;
    /// Send the entire frame by the deadline.
    fn write(&mut self, bytes: &[u8], deadline: Instant) -> io::Result<()>;
}

/// Save the received byte stream before protocol decoding or filtering.
pub struct ReceiveCapture<T, W> {
    transport: T,
    output: Option<W>,
}

impl<T, W> ReceiveCapture<T, W> {
    /// Wrap a transport, optionally recording raw received bytes to the writer.
    pub fn new(transport: T, output: Option<W>) -> Self {
        Self { transport, output }
    }
}

impl<T: Transport, W: Write> Transport for ReceiveCapture<T, W> {
    fn read(&mut self, bytes: &mut [u8], deadline: Instant) -> io::Result<usize> {
        let count = self.transport.read(bytes, deadline)?;
        if let Some(output) = &mut self.output {
            output.write_all(&bytes[..count]).map_err(|error| {
                io::Error::other(format!("could not save raw capture: {error}"))
            })?;
        }
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8], deadline: Instant) -> io::Result<()> {
        self.transport.write(bytes, deadline)
    }
}

/// A single in-flight request stream. Use a separate link for eye notifications.
pub struct Link<T> {
    transport: T,
    decoder: Decoder,
}

impl<T: Transport> Link<T> {
    /// Wrap one open transport with a fresh frame decoder.
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            decoder: Decoder::default(),
        }
    }

    /// Recover the underlying transport, discarding buffered partial frames.
    pub fn into_transport(self) -> T {
        self.transport
    }

    fn receive(&mut self, deadline: Instant) -> io::Result<Frame> {
        let mut bytes = [0; 512];
        loop {
            if let Some(frame) = self.decoder.next_frame() {
                return Ok(frame);
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "no complete ELF-MN1 frame",
                ));
            }
            let count = self.transport.read(&mut bytes, deadline)?;
            if count == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "serial stream ended",
                ));
            }
            self.decoder.push(&bytes[..count]);
        }
    }

    fn request(&mut self, item: u8, action: u8, payload: &[u8]) -> io::Result<Vec<u8>> {
        self.exchange(item, &Frame::request(item, action, payload)?)
    }

    fn exchange(&mut self, item: u8, request: &[u8]) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + IO_TIMEOUT;
        self.transport.write(request, deadline)?;
        while Instant::now() < deadline {
            let frame = self.receive(deadline)?;
            if frame.group == 1 && frame.item == item {
                if frame.action == SUCCESS {
                    return Ok(frame.payload);
                }
                return Err(io::Error::other(format!(
                    "ELF-MN1 item {item:#04x} replied with action {:#04x}",
                    frame.action
                )));
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("no reply to ELF-MN1 item {item:#04x}"),
        ))
    }

    fn read_item<const N: usize>(&mut self, item: u8, input: &[u8]) -> io::Result<[u8; N]> {
        Self::fixed_payload(item, self.request(item, 0, input)?)
    }

    fn fixed_payload<const N: usize>(item: u8, bytes: Vec<u8>) -> io::Result<[u8; N]> {
        bytes.try_into().map_err(|bytes: Vec<u8>| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "ELF-MN1 item {item:#04x}: expected {N} payload bytes, received {}",
                    bytes.len()
                ),
            )
        })
    }

    /// Read the padded model name, normally ELF-MN1.
    pub fn product_name(&mut self) -> io::Result<String> {
        let raw = self.read_item::<13>(4, &[0xff])?;
        Ok(String::from_utf8_lossy(&raw)
            .trim_end_matches(['\0', ' '])
            .to_owned())
    }

    /// Read the unsigned, 24-bit device serial number.
    pub fn serial_number(&mut self) -> io::Result<u32> {
        let [low, mid, high] = self.read_item::<3>(1, &[0xff])?;
        Ok(u32::from_le_bytes([low, mid, high, 0]))
    }

    /// Read the region byte. Its value mapping is still unknown.
    pub fn region_code(&mut self) -> io::Result<u8> {
        Ok(self.read_item::<1>(2, &[0xff])?[0])
    }

    /// Read the nonempty firmware version string.
    pub fn firmware_version(&mut self) -> io::Result<String> {
        let raw = self.request(3, 0, &[0xff])?;
        let end = raw.iter().position(|&byte| byte == 0).unwrap_or(raw.len());
        if end == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ELF-MN1 returned an empty firmware version",
            ));
        }
        std::str::from_utf8(&raw[..end])
            .map(str::to_owned)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Read the seven board ID bytes without assuming a text encoding.
    pub fn board_id(&mut self) -> io::Result<[u8; 7]> {
        self.read_item(0x0a, &[0xff])
    }

    /// Read the current panel brightness level.
    pub fn brightness(&mut self) -> io::Result<u8> {
        Ok(self.read_item::<1>(0x0f, &[0xff])?[0])
    }

    /// Set the display brightness in Sony's 0–30 range and check its readback.
    pub fn set_brightness(&mut self, level: u8) -> io::Result<()> {
        self.set_level(0x0f, level)
    }

    /// Read the original logging payload. The field meanings are provisional.
    pub fn logging_data(&mut self) -> io::Result<[u8; 28]> {
        let item = LOGGING_REQUEST[4];
        Self::fixed_payload(item, self.exchange(item, &LOGGING_REQUEST)?)
    }

    /// Read the current panel audio level.
    pub fn audio_volume(&mut self) -> io::Result<u8> {
        Ok(self.read_item::<1>(0x1b, &[0xff])?[0])
    }

    /// Set the panel's audio volume in Sony's 0–30 range and check its readback.
    pub fn set_audio_volume(&mut self, level: u8) -> io::Result<()> {
        self.set_level(0x1b, level)
    }

    fn set_level(&mut self, item: u8, level: u8) -> io::Result<()> {
        if level > 30 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "ELF-MN1 brightness and volume levels must be in 0..=30",
            ));
        }
        let ack = self.request(item, 1, &[level])?;
        if ack != [0xff] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unexpected acknowledgement for ELF-MN1 item {item:#04x}"),
            ));
        }
        // Volume can acknowledge a write before the getter reflects the new level.
        // Only repeat the read, never the write.
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let [actual] = self.read_item::<1>(item, &[0xff])?;
            if actual == level {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("ELF-MN1 item {item:#04x} still reads {actual}, expected {level}"),
                ));
            }
            thread::sleep(Duration::from_millis(40));
        }
    }

    /// Read tracking status and refresh the camera stream deadline.
    /// Firmware 01.02.00 reports 0 for idle and 1 while streaming.
    pub fn tracking_status(&mut self) -> io::Result<u8> {
        Ok(self.read_item::<1>(0x30, &[0xff])?[0])
    }

    /// Read the boot-mode byte without changing it. Mode names are unknown.
    pub fn boot_mode_raw(&mut self) -> io::Result<u8> {
        Ok(self.read_item::<1>(0x3b, &[0xff])?[0])
    }

    /// Read the device size record. Use calibration for physical dimensions in millimeters.
    pub fn dimensions(&mut self) -> io::Result<PanelDimensions> {
        let raw = self.read_item::<10>(0x2d, &[0xff])?;
        Ok(PanelDimensions {
            width: u32::from_le_bytes(raw[..4].try_into().unwrap()),
            height: u32::from_le_bytes(raw[4..8].try_into().unwrap()),
            tail: [raw[8], raw[9]],
        })
    }

    /// Read panel temperature in degrees Celsius with half-degree resolution.
    pub fn temperature(&mut self) -> io::Result<f32> {
        let [_, high, low] = self.read_item::<3>(9, &[0xff])?;
        Ok(f32::from(i16::from_be_bytes([high, low]) >> 7) / 2.0)
    }

    /// Read the active input mode byte. Application video was observed as zero.
    pub fn panel_mode(&mut self) -> io::Result<u8> {
        let [mode] = self.read_item::<1>(0x40, &[0xff])?;
        Ok(mode)
    }

    /// Select the host's video input. This changes the panel's display mode.
    pub fn show_application_video(&mut self) -> io::Result<()> {
        self.request(0x40, 1, &[0]).map(|_| ())
    }

    /// Read all five factory calibration pages in offset order.
    pub fn calibration(&mut self) -> io::Result<[u8; CALIBRATION_SIZE]> {
        let mut result = [0; CALIBRATION_SIZE];
        for (index, page) in result.chunks_exact_mut(128).enumerate() {
            let offset = (index as u16 * 128).to_be_bytes();
            page.copy_from_slice(&self.read_item::<128>(0x3d, &offset)?);
        }
        Ok(result)
    }

    fn camera_command(&mut self, item: u8) -> io::Result<()> {
        if self.request(item, 1, &[0xff])? != [0xff] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected camera acknowledgement",
            ));
        }
        Ok(())
    }

    /// Start the camera without checking for an existing session. Prefer [`crate::TrackingSession`].
    pub fn start_tracking(&mut self) -> io::Result<()> {
        self.camera_command(0x20)
    }

    /// Stop the camera and validate its acknowledgement.
    pub fn stop_tracking(&mut self) -> io::Result<()> {
        self.camera_command(0x2f)
    }

    /// Read the next recognized camera or volume event from the notification port.
    pub fn notification(&mut self, deadline: Instant) -> io::Result<Notification> {
        while Instant::now() < deadline {
            if let Some(event) = Notification::from_frame(&self.receive(deadline)?) {
                return Ok(event);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "no ELF-MN1 notification",
        ))
    }

    /// Wait for raw sensor data. Zero or implausible eye coordinates are returned unchanged.
    pub fn eye_pose(&mut self, deadline: Instant) -> io::Result<EyePose> {
        while Instant::now() < deadline {
            if let Notification::Eyes(pose) = self.notification(deadline)? {
                return Ok(pose);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "no eye-pose notification",
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Raw device size record from item 0x2d.
pub struct PanelDimensions {
    /// First little-endian dimension, in device units.
    pub width: u32,
    /// Second little-endian dimension, in device units.
    pub height: u32,
    /// Trailing bytes with unverified meaning.
    pub tail: [u8; 2],
}
