//! Optional blocking USB CDC adapter for desktop systems (`serial` feature).
use crate::{Link, Transport, USB_PID, USB_VID};
use serialport::{SerialPort, SerialPortType};
use std::{
    io::{self, Read, Write},
    time::{Duration, Instant},
};

/// One port whose USB identifiers match the display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// OS path or COM name, suitable for [`Serial::open`].
    pub name: String,
    /// CDC control or data interface number, if exposed by the driver.
    pub interface: Option<u8>,
}

/// Enumerate matching ports without sending any commands.
pub fn discover() -> io::Result<Vec<Port>> {
    let mut ports = Vec::new();
    for info in serialport::available_ports()? {
        if let SerialPortType::UsbPort(usb) = info.port_type
            && (usb.vid, usb.pid) == (USB_VID, USB_PID)
            && !info.port_name.starts_with("/dev/tty.")
        {
            ports.push(Port {
                name: info.port_name,
                interface: usb.interface,
            });
        }
    }
    ports.sort_by_key(|p| p.interface);
    Ok(ports)
}

/// Named CDC channels for a single panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ports {
    /// Request and response channel.
    pub command: String,
    /// Asynchronous events and eye samples.
    pub notifications: String,
}

impl Ports {
    /// Require one unambiguous pair. Drivers may report CDC control (0,2)
    /// or data (1,3) interfaces. Never guess from port ordering.
    pub fn from_ports(ports: &[Port]) -> io::Result<Self> {
        let [a, b] = ports else {
            return Err(io::Error::new(
                if ports.is_empty() {
                    io::ErrorKind::NotFound
                } else {
                    io::ErrorKind::InvalidInput
                },
                format!("expected two ELF-MN1 ports, found {}", ports.len()),
            ));
        };
        let (command, notifications) = match (a.interface, b.interface) {
            (Some(0), Some(2)) | (Some(1), Some(3)) => (a, b),
            (Some(2), Some(0)) | (Some(3), Some(1)) => (b, a),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "ambiguous interface numbers, specify both port names",
                ));
            }
        };
        if command.name == notifications.name {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "duplicate port",
            ));
        }
        Ok(Self {
            command: command.name.clone(),
            notifications: notifications.name.clone(),
        })
    }

    /// Open the command channel and verify the protocol model name.
    pub fn connect(&self) -> io::Result<Link<Serial>> {
        let mut link = Link::new(Serial::open(&self.command)?);
        if link.product_name()? != "ELF-MN1" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected model",
            ));
        }
        Ok(link)
    }
}

/// A blocking 115200 baud, 8N1 serial port with no flow control.
pub struct Serial(Box<dyn SerialPort>);

impl Serial {
    /// Open a named CDC port. Does not send a protocol frame.
    pub fn open(name: &str) -> io::Result<Self> {
        Ok(Self(
            serialport::new(name, 115200)
                .timeout(Duration::from_secs(2))
                .open()?,
        ))
    }

    fn set_deadline(&mut self, deadline: Instant) -> io::Result<()> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.0
            .set_timeout(remaining.max(Duration::from_millis(1)))?;
        Ok(())
    }
}

impl Transport for Serial {
    fn read(&mut self, bytes: &mut [u8], deadline: Instant) -> io::Result<usize> {
        loop {
            self.set_deadline(deadline)?;
            match self.0.read(bytes) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => return other,
            }
        }
    }

    fn write(&mut self, mut bytes: &[u8], deadline: Instant) -> io::Result<()> {
        while !bytes.is_empty() {
            self.set_deadline(deadline)?;
            match self.0.write(bytes) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

#[test]
fn resolves_roles_without_guessing() {
    let port = |name: &str, interface| Port {
        name: name.into(),
        interface,
    };
    for (a, b) in [(1, 3), (0, 2)] {
        let p = Ports::from_ports(&[port("events", Some(b)), port("cmd", Some(a))]).unwrap();
        assert_eq!(p.command, "cmd");
        assert_eq!(p.notifications, "events");
    }
    for list in [
        vec![],
        vec![port("a", None), port("b", None)],
        vec![port("a", Some(0)), port("b", Some(3))],
        vec![port("a", Some(1)), port("b", Some(3)), port("c", Some(1))],
    ] {
        assert!(Ports::from_ports(&list).is_err());
    }
}
