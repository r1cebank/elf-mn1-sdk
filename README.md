# elf-mn1-sdk

[English](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.md) · [日本語](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.ja.md) · [简体中文](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.zh-CN.md)

Build glasses-free 3D for Sony’s ELF-MN1 in Rust, Godot or your own renderer. The SDK reads panel calibration, tracks the viewer over USB and combines two eye images for DisplayPort output. No Unity or Sony runtime is required.

[API](https://docs.rs/elf-mn1-sdk) · [Game and WMMD guide](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/display.md) · [macOS project](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/macos) · [Godot project](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/godot) · [USB protocol](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/protocol.md)

<img src="https://raw.githubusercontent.com/r1cebank/elf-mn1-sdk/main/docs/cubes.png" alt="Orange, mint and blue cubes around the screen plane in the Mac demo" width="240">

*Mono screenshot from the Metal test scene. On the Sony, orange floats in front of the frame, mint sits near the screen and blue recedes. A conventional screenshot cannot show the optical depth.*

## Run the cubes

Use Rust 1.88 or later. Connect USB data and DisplayPort Alt Mode video. Set the Sony to an extended 3840×2160 desktop at 60 Hz, with the camera above the screen. Disable mirroring, rotation, HDR and scaling. Close other apps using the camera.

```sh
git clone https://github.com/r1cebank/elf-mn1-sdk.git
cd elf-mn1-sdk
cargo run --locked --release --features desktop --example cubes -- --list
cargo run --locked --release --features desktop --example cubes -- --screen 1 --seconds 90
```

Replace 1 with the Sony’s index from the list. The last command starts the camera for 90 seconds. Face the panel and wait for a valid eye pair. Space toggles mono and Escape quits. Add `--static` to read calibration without starting tracking. Static mode assumes a centered viewer 400 mm away.

### Native Mac app

Install Xcode command line tools. From the checkout, build a locally signed AppKit picker and the Rust Metal renderer.

```sh
bash examples/macos/build.sh
open "target/ELF-MN1 Cubes.app"
```

Select the Sony, set depth and choose live or static mode. Leave IPD blank to follow the tracker. The app is signed for local development.

### Godot 4

```sh
cargo build --locked --release --features serial --example godot_bridge
```

Import `examples/godot/project.godot`, disable game embedding and press F5. Select the Sony, confirm the helper path and click **Start tracked demo**. For an existing world, copy the [node and shader](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/godot) and add the node at the desired screen plane. The bridge uses private process pipes and no network service.

## Integrate version 0.2

```toml
[dependencies]
elf-mn1-sdk = { version = "0.2", features = ["desktop"] }
```

For a local checkout replace `version = "0.2"` with `path = "../elf-mn1-sdk"`. To try main before publication use `git = "https://github.com/r1cebank/elf-mn1-sdk.git"` instead. USB applications upgrading from 0.1 can keep `serial`.

| Feature | What your application owns |
| --- | --- |
| None | Supply a `Transport` or captured data. Use the codec, calibration, stereo cameras and CPU optics with only the standard library. |
| `serial` | Use desktop discovery and a `LivePanel` worker. Supply the graphics backend. |
| `gpu` | Use `StereoOutput::from_textures` with existing wgpu 30 targets. Supply poses or add `serial`. |
| `desktop` | Pass your winit 0.30 event loop and wgpu device to `Display::open`. The SDK manages the extra window, camera and output. |

Advance simulation and physics once per frame. Render both cameras from the same world state. For a custom renderer apply settings once to the latest frame.

```rust
use elf_mn1_sdk::display::{StereoFrame, StereoSettings};

fn prepare(frame: StereoFrame, ipd_mm: Option<f32>) -> std::io::Result<StereoFrame> {
    StereoSettings {
        depth: 0.8,
        guard_cycles: 0.045,
        ipd_mm,
        ..Default::default()
    }
    .apply(frame)
}
```

With a managed window call `display.render_with(settings, draw)` directly. Depth scales the eye separation from 0 to 1. An optional total IPD in millimeters preserves the tracked midpoint and eye direction. The optical guard, phase offset and leakage gain are software settings. Change stabilization and prediction through `tracking_mut()`. The [integration guide](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/display.md) covers projections, settings ranges, WMMD, tracking loss and shutdown.

## USB and diagnostics

```sh
cargo run --example decode
cargo run --example commands
cargo run --example commands -- 29
cargo run --features serial --example panel -- list
cargo run --features serial --example panel -- info
cargo run --features serial --example panel -- track
```

The first three commands run offline. The last starts tracking for five seconds. If the OS omits interface numbers, pass the command port then the notification port after `info` or `track`. Check roles before opening ports.

The next two examples use the SDK’s own feature flags. In a separate app with the SDK’s `serial` feature enabled, copy only the first `fn main()` and its body, omitting the `#[cfg]` lines.

### Read calibration

```rust,no_run
#[cfg(feature = "serial")]
fn main() -> std::io::Result<()> {
    use elf_mn1_sdk::{
        Calibration,
        serial::{Ports, discover},
    };

    let ports = Ports::from_ports(&discover()?)?;
    let mut panel = ports.connect()?;
    let calibration = Calibration::parse(&panel.calibration()?)?;
    println!(
        "Firmware {}. Panel size {:?} mm.",
        panel.firmware_version()?,
        calibration.panel_size
    );
    Ok(())
}

#[cfg(not(feature = "serial"))]
fn main() {}
```

### Read one eye pair

```rust,no_run
#[cfg(feature = "serial")]
fn main() -> std::io::Result<()> {
    use elf_mn1_sdk::{
        Calibration, Link, TrackingSession,
        serial::{Ports, Serial, discover},
    };
    use std::time::{Duration, Instant};

    let ports = Ports::from_ports(&discover()?)?;
    let mut panel = ports.connect()?;
    let calibration = Calibration::parse(&panel.calibration()?)?;
    let mut events = Link::new(Serial::open(&ports.notifications)?);
    let mut session = TrackingSession::start(&mut panel)?;
    let pose = session.next_pose(
        &mut events,
        &calibration,
        Instant::now() + Duration::from_secs(3),
    )?;
    println!("Left {:?} mm, right {:?} mm", pose.left_mm, pose.right_mm);
    session.stop()?;
    Ok(())
}

#[cfg(not(feature = "serial"))]
fn main() {}
```

For games, keep draining notifications during pauses. `LivePanel` handles this on a worker. With a manual session, polling refreshes status every 60 seconds. Call `keep_alive()` if you stop polling. The tested firmware stops streaming after about 75 seconds without refresh. Call `stop()` to report cleanup errors.

### Bring your own transport

```rust
use elf_mn1_sdk::{Link, Transport};
use std::io;

fn identify<T: Transport>(port: T) -> io::Result<String> {
    Link::new(port).product_name()
}
```

Use one link per CDC channel. Implement deadline-aware reads and complete writes. Commands can block for two seconds per exchange. A timed-out write may have taken effect. Read the value back before retrying.

### Command catalog

```rust
use elf_mn1_sdk::commands::{Evidence, lookup};

fn main() {
    let brightness = lookup(0x0f, 0).unwrap();
    assert_eq!(brightness.reply_len, Some(1));
    assert_eq!(lookup(0x29, 0).unwrap().evidence, Evidence::Silent);
}
```

The catalog covers 76 request forms across 46 items. Of 40 reads, 14 replied and 26 were silent on the tested firmware. Four writes were acknowledged. The other 32 writes are host evidence. Catalog lookup sends nothing. The SDK does not expose firmware update, reset or boot-mode setters.

## Compatibility and limits

Live 3D was tested on one Apple silicon Mac and ELF-MN1 firmware `01.02.00`. CI builds on macOS, Linux and Windows. Linux and Windows hardware remain unverified. Motion and bright foreground edges can still show ghosting. Keep the final pixel grid intact and remove serial numbers, calibration labels and eye positions from shared logs.

Run `cargo test --locked --all-features` for hardware-free tests or `cargo doc --all-features --no-deps --open` for the API.

Independent community project by kari_mikumao. MIT licensed. No Sony affiliation.
