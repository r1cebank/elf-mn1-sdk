//! Show a read-only panel summary or explicitly request a short tracking sample.
use elf_mn1_sdk::{
    Calibration, Link, TrackingSession,
    serial::{Ports, Serial, discover},
};
use std::{
    env, io,
    time::{Duration, Instant},
};

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() || args == ["list"] {
        for port in discover()? {
            println!("{}  interface {:?}", port.name, port.interface);
        }
        return Ok(());
    }
    let (command, names) = args.split_first().unwrap();
    if !matches!(command.as_str(), "info" | "track") || !matches!(names.len(), 0 | 2) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: panel list | info [COMMAND EVENTS] | track [COMMAND EVENTS]",
        ));
    }
    let ports = match names {
        [cmd, events] if cmd != events => Ports {
            command: cmd.clone(),
            notifications: events.clone(),
        },
        [] => Ports::from_ports(&discover()?)?,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected two distinct ports",
            ));
        }
    };
    let mut panel = ports.connect()?;
    println!(
        "ELF-MN1 firmware {}  temperature {} °C",
        panel.firmware_version()?,
        panel.temperature()?
    );
    let calibration = Calibration::parse(&panel.calibration()?)?;
    println!("Panel size {:?} mm", calibration.panel_size);
    if command == "track" {
        let mut events = Link::new(Serial::open(&ports.notifications)?);
        let mut session = TrackingSession::start(&mut panel)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut count = 0;
        while Instant::now() < deadline {
            match session.next_pose(&mut events, &calibration, deadline) {
                Ok(pose) => {
                    count += 1;
                    if count == 1 {
                        println!("First valid frame {}", pose.frame);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::TimedOut => break,
                Err(e) => return Err(e),
            }
        }
        let samples = session.samples_received();
        session.stop()?;
        println!(
            "{samples} eye records, {count} valid poses, final tracking status {}",
            panel.tracking_status()?
        );
    }
    Ok(())
}
