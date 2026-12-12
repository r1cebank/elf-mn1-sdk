//! Private stdio link. No network, service, files or raw serial protocol in the engine.
//! One '?' requests one snapshot. EOF or any other byte closes the session.
use elf_mn1_sdk::{
    PanelPose,
    display::Viewer,
    serial::{Ports, discover},
};
use std::io::{self, Read, Write};

fn main() -> io::Result<()> {
    let mut fixed = false;
    let mut stabilize = true;
    let mut lead_ms = 0u64;
    let mut names = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(option) = args.next() {
        match option.as_str() {
            "--static" => fixed = true,
            "--raw" => stabilize = false,
            "--lead-ms" => {
                lead_ms = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|&n| n <= 60)
                    .ok_or_else(|| io::Error::other("expected lead between 0 and 60 ms"))?
            }
            _ if option.starts_with('-') => return Err(io::Error::other("unknown bridge option")),
            _ => names.push(option),
        }
    }
    let mut input = io::stdin().lock();
    let mut request = [0];
    if input.read(&mut request)? == 0 || request[0] != b'?' {
        return Ok(());
    }
    let ports = match names.as_slice() {
        [] => Ports::from_ports(&discover()?)?,
        [cmd, events] => Ports {
            command: cmd.clone(),
            notifications: events.clone(),
        },
        _ => {
            return Err(io::Error::other(
                "expected [--static] [--raw] [--lead-ms N] [COMMAND EVENTS]",
            ));
        }
    };
    let mut panel = Viewer::connect(ports, fixed.then_some(PanelPose::centered(400., 64.)))?;
    if let Viewer::Tracked(live) = &mut panel {
        live.set_stabilization(stabilize);
        live.set_prediction(std::time::Duration::from_millis(lead_ms));
    }
    let mut output = io::stdout().lock();
    loop {
        let mut packet = [0u8; 129];
        if let Some(frame) = panel.frame()? {
            packet[0] = 1;
            let values = frame.cameras[0]
                .panel_mm
                .into_iter()
                .chain(frame.cameras.into_iter().flat_map(|c| c.eye_mm))
                .chain(frame.optics.uniforms().into_iter().flatten());
            for (slot, value) in packet[1..].as_chunks_mut::<4>().0.iter_mut().zip(values) {
                slot.copy_from_slice(&value.to_le_bytes());
            }
        }
        if let Err(e) = output.write_all(&packet).and_then(|_| output.flush()) {
            if e.kind() == io::ErrorKind::BrokenPipe {
                break;
            }
            return Err(e);
        }
        if input.read(&mut request)? == 0 || request[0] != b'?' {
            break;
        }
    }
    panel.stop()
}
