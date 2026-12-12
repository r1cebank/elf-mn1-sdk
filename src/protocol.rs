use std::{collections::VecDeque, io};

const SYNC: u8 = 0x59;
const LOGGING_SYNC: u8 = 0x5a;
const VERSION: u8 = 1;
const OVERHEAD: usize = 8;
const MAX_PAYLOAD: usize = u8::MAX as usize - (OVERHEAD - 2);
/// Successful reply action.
pub const SUCCESS: u8 = 0x41;

/// The exact logging request recovered from Sony's iOS SDK.
pub const LOGGING_REQUEST: [u8; 9] = [LOGGING_SYNC, 0x07, VERSION, 0, 0x17, 0, 1, 0xff, 0x1f];

#[derive(Debug, PartialEq, Eq)]
/// Logical protocol frame without sync, length, version or checksum.
pub struct Frame {
    /// Request (0), reply (1), or notification (2).
    pub group: u8,
    /// Device command or event identifier.
    pub item: u8,
    /// Read (0), write (1), or response status depending on group.
    pub action: u8,
    /// Payload without framing bytes.
    pub payload: Vec<u8>,
}

fn checksum(bytes: impl Iterator<Item = u8>) -> u8 {
    bytes.fold(0, u8::wrapping_add)
}

impl Frame {
    /// Encode a standard 0x59 frame. Reject payloads larger than 249 bytes.
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        if self.payload.len() > MAX_PAYLOAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "payload exceeds wire length",
            ));
        }
        let len = self.payload.len() as u8;
        let mut bytes = vec![
            SYNC,
            len + 6,
            VERSION,
            self.group,
            self.item,
            self.action,
            len,
        ];
        bytes.extend_from_slice(&self.payload);
        bytes.push(checksum(bytes[1..].iter().copied()));
        Ok(bytes)
    }

    /// Build a group-zero request without sending it. Use typed commands for device access.
    pub fn request(item: u8, action: u8, payload: &[u8]) -> io::Result<Vec<u8>> {
        Self {
            group: 0,
            item,
            action,
            payload: payload.to_vec(),
        }
        .encode()
    }
}

#[derive(Debug, Default)]
/// Incremental checksum-validating decoder. Drain complete frames after each push.
pub struct Decoder {
    pending: VecDeque<u8>,
}

impl Decoder {
    /// Append an arbitrary fragment of a serial byte stream.
    pub fn push(&mut self, bytes: &[u8]) {
        self.pending.extend(bytes);
    }

    /// Return one complete frame, skipping corrupt bytes and retaining incomplete input.
    pub fn next_frame(&mut self) -> Option<Frame> {
        loop {
            while self
                .pending
                .front()
                .is_some_and(|byte| !matches!(*byte, SYNC | LOGGING_SYNC))
            {
                self.pending.pop_front();
            }
            if self.pending.len() < 7 {
                return None;
            }
            // The only observed 5a reply is the fixed logging record.
            if self.pending[0] == LOGGING_SYNC
                && self
                    .pending
                    .range(1..7)
                    .copied()
                    .ne([0x22, VERSION, 1, 0x17, SUCCESS, 28])
            {
                self.pending.pop_front();
                continue;
            }
            let length = usize::from(self.pending[1]) + 2;
            if self.pending[2] != VERSION || usize::from(self.pending[6]) + OVERHEAD != length {
                self.pending.pop_front();
                continue;
            }
            if self.pending.len() < length {
                return None;
            }
            if checksum(self.pending.range(1..length - 1).copied()) != self.pending[length - 1] {
                self.pending.pop_front();
                continue;
            }
            let frame = Frame {
                group: self.pending[3],
                item: self.pending[4],
                action: self.pending[5],
                payload: self.pending.range(7..length - 1).copied().collect(),
            };
            self.pending.drain(..length);
            return Some(frame);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// Raw eye positions in sensor coordinates. Absence of a viewer may yield zero samples.
pub struct EyePose {
    /// Left sensor XYZ in millimeters.
    pub left: [f32; 3],
    /// Right sensor XYZ in millimeters.
    pub right: [f32; 3],
    /// Wrapping sequence counter for the current camera stream.
    pub frame: u32,
    /// Millisecond ticks on firmware 01.02.00. The counter can span camera sessions.
    pub device_time_raw: u32,
}

/// Known records on the notification port. The first volume byte has no verified meaning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notification {
    /// Eye sample, including untracked coordinates.
    Eyes(EyePose),
    /// Startup text record, preserved verbatim.
    CameraStartup([u8; 32]),
    /// Volume notification layout inferred from host code.
    AudioVolume {
        /// Uninterpreted first byte.
        raw_first: u8,
        /// Panel volume according to the host callback.
        level: u8,
    },
}

impl Notification {
    /// Recognize a supported event by group, action, item and payload length.
    pub fn from_frame(frame: &Frame) -> Option<Self> {
        if (frame.group, frame.action) != (2, 1) {
            return None;
        }
        match (frame.item, frame.payload.as_slice()) {
            (0x3f, &[raw_first, level]) => Some(Self::AudioVolume { raw_first, level }),
            (0x3a, payload) if payload.len() == 32 => {
                let record: &[u8; 32] = payload.try_into().ok()?;
                if record
                    .windows(b"Long range".len())
                    .any(|w| w == b"Long range")
                {
                    return Some(Self::CameraStartup(*record));
                }
                Some(Self::Eyes(EyePose::from_payload(record)))
            }
            _ => None,
        }
    }
}

impl EyePose {
    /// Extract only eye records, excluding startup messages.
    pub fn from_notification(frame: &Frame) -> Option<Self> {
        match Notification::from_frame(frame)? {
            Notification::Eyes(pose) => Some(pose),
            _ => None,
        }
    }

    fn from_payload(payload: &[u8; 32]) -> Self {
        let word = |index: usize| {
            u32::from_le_bytes(payload[index * 4..index * 4 + 4].try_into().unwrap())
        };
        // The Android runtime converts the signed wire values and swaps the eye triplets.
        let coord = |index| (word(index) as i32) as f32 / 16.0;
        Self {
            left: [coord(3), coord(4), coord(5)],
            right: [coord(0), coord(1), coord(2)],
            frame: word(6),
            device_time_raw: word(7),
        }
    }
}
