# elf-mn1-sdk

An independent Rust SDK for the Sony ELF-MN1 Spatial Reality Display. Identify a panel, read its factory calibration, control brightness and audio, and get eye positions in display coordinates. No Unity, vendor runtime, or graphics API is required for USB access.

The core uses only Rust's standard library. Enable `serial` for desktop port discovery and blocking serial I/O. For another transport, implement `Transport` or use the frame codec directly. Video travels over DisplayPort separately. The optional desktop layer manages the second window, camera worker and stereo compositor on your existing GPU.

Tested on an ELF-MN1 with firmware `01.02.00` on Apple silicon. The optional adapter has also been compile-checked for x86-64 Windows and Linux. Hardware behavior on those two platforms remains unverified. This is a community project with no Sony affiliation.

## Render a game on the display

The display API is on the development branch. The published 0.1.0 release covers USB, calibration and tracking. To try the new output in a Rust game, use the Git dependency below.

```toml
[dependencies]
elf-mn1-sdk = { git = "https://github.com/r1cebank/elf-mn1-sdk.git", features = ["desktop"] }
```

[Game and WMMD integration](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/display.md) · [Godot 4 node](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/godot) · [Cubes app](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/cubes)

Use an extended 3840×2160 desktop at 60 Hz over USB-C DisplayPort Alt Mode. From the repository root, list screens, then replace 1 with the Sony's index. The second command reads calibration and starts the camera. Add `--static` to use a fixed viewer with the camera off.

```sh
cargo run --release --features desktop --example cubes -- --list
cargo run --release --features desktop --example cubes -- --screen 1 --depth 0.8
```

`Display::open` accepts an existing wgpu 30 device and winit 0.30 event loop. `Display::render` supplies two cameras and two targets per callback. The `gpu` feature alone lets an engine interleave its own textures. Other graphics backends can use the dependency-free off-axis matrices, optical model and WGSL source. The independent optical model is experimental.

## Try it from a checkout

Use Rust 1.88 or newer. Connect USB data and the display's video input, and close other apps using the camera. First run the offline decoder or list ports without opening them.

```sh
git clone https://github.com/r1cebank/elf-mn1-sdk.git
cd elf-mn1-sdk
cargo run --example decode
cargo run --features serial --example panel -- list
cargo run --features serial --example panel -- info
```

The following command **starts the camera for five seconds** and reports counts without saving eye coordinates. Face the camera while it runs.

```sh
cargo run --features serial --example panel -- track
```

If the OS omits interface numbers or you have several displays, pass the two known port names in command, notification order after `info` or `track`. Examples include `info COM4 COM5` and `track /dev/ttyACM0 /dev/ttyACM1`. Check the roles on your system first. Never assume the lower port number is the command port.

## Add to an application

Run `cargo add elf-mn1-sdk --features serial` or add the [crates.io package](https://crates.io/crates/elf-mn1-sdk) to your application's Cargo.toml.

```toml
[dependencies]
elf-mn1-sdk = { version = "0.1", features = ["serial"] }
```

Omit the feature for a custom transport. To use a local checkout, replace the `version` entry with `path = "../elf-mn1-sdk"`. For the development branch use `git = "https://github.com/r1cebank/elf-mn1-sdk.git"`.

### Inspect without changing settings

```rust,no_run
# #[cfg(feature = "serial")]
# fn main() -> std::io::Result<()> {
use elf_mn1_sdk::{Calibration, serial::{discover, Ports}};

let ports = Ports::from_ports(&discover()?)?;
let mut panel = ports.connect()?;
let calibration = Calibration::parse(&panel.calibration()?)?;
println!("Firmware {}. Panel size {:?} mm.", panel.firmware_version()?, calibration.panel_size);
# Ok(())
# }
# #[cfg(not(feature = "serial"))]
# fn main() {}
```

### Read a calibrated eye pair

```rust,no_run
# #[cfg(feature = "serial")]
# fn main() -> std::io::Result<()> {
use elf_mn1_sdk::{Calibration, Link, TrackingSession, serial::{discover, Ports, Serial}};
use std::time::{Duration, Instant};

let ports = Ports::from_ports(&discover()?)?;
let mut panel = ports.connect()?;
let calibration = Calibration::parse(&panel.calibration()?)?;
let mut events = Link::new(Serial::open(&ports.notifications)?);
let mut session = TrackingSession::start(&mut panel)?;
let pose = session.next_pose(&mut events, &calibration, Instant::now() + Duration::from_secs(3))?;
println!("Left {:?} mm, right {:?} mm", pose.left_mm, pose.right_mm);
session.stop()?;
# Ok(())
# }
# #[cfg(not(feature = "serial"))]
# fn main() {}
```

Use a dedicated reader thread for interactive rendering. Pass the latest valid pose and a host timestamp to the renderer. Keep consuming notifications during pauses. The session refreshes camera status every 60 seconds while polling. If polling stops, call `keep_alive()` periodically. On the tested firmware the stream expires after about 75 seconds without a refresh. Explicit stop reports errors. Dropping the guard attempts cleanup on ordinary early returns.

### Use your own transport

```rust
use elf_mn1_sdk::{Link, Transport};
use std::io;

fn identify<T: Transport>(port: T) -> io::Result<String> {
    Link::new(port).product_name()
}
```

Implement deadline-aware reads and complete writes. Use a separate link for each CDC channel. Commands block for up to two seconds per exchange. A timeout on a write may mean the display applied it before the response was lost. Read back the current state before retrying.

## Explore the command catalog

The SDK catalogs 76 request forms across 46 items, including controls from related Sony host paths. The table records argument sizes and ranges, source, measured reply length and hardware evidence. The offline example prints all commands or filters by hexadecimal item.

```sh
cargo run --example commands
cargo run --example commands -- 29
```

```rust
use elf_mn1_sdk::commands::{lookup, Evidence};

let brightness = lookup(0x0f, 0).unwrap();
assert_eq!(brightness.reply_len, Some(1));
assert_eq!(lookup(0x29, 0).unwrap().evidence, Evidence::Silent);
```

See `commands::COMMANDS` in the API documentation for the complete table. Metadata does not send requests. Of the 40 reads, 14 replied and 26 were silent on the tested firmware. Four writes were acknowledged. The other 32 writes are recorded as host evidence, including factory reset and boot controls. Two asynchronous event types are modeled separately by `Notification`.

## Developer reference

- `device::Link` provides typed commands and raw notifications. Brightness and audio writes accept 0–30 and verify readback. `show_application_video` changes the panel input.
- `calibration` parses five pages, maps sensor axes and prepares portable optics parameters. `tracking` validates eye pairs. `protocol` handles fragmentation, checksums and resynchronization.
- `docs/protocol.md` covers device identification, packet layouts, command IDs, units, observed quirks and troubleshooting. It is included in the package and the generated API documentation.
- Run `cargo doc --all-features --no-deps --open` for the API and `cargo test --all-features` for hardware-free tests.

Serial numbers, calibration labels and eye coordinates may identify a display or viewer. Remove them before sharing diagnostic logs. The SDK has no firmware updater, boot-mode setter or reset API.

MIT licensed. Developed by kari_mikumao.
