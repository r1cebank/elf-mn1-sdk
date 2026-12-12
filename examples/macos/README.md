# ELF-MN1 Cubes for macOS

A native AppKit picker and a Rust renderer using winit and wgpu's Metal backend. Use a Mac with Xcode command line tools, Rust 1.88 or later and an extended Sony display at 3840×2160, 60 Hz. Run from the SDK root.

```sh
bash examples/macos/build.sh
open "target/ELF-MN1 Cubes.app"
```

The picker lists 4K outputs using the renderer's own monitor indices. Choose the Sony. The depth slider scales the camera separation. Leave IPD blank for automatic tracking or enter a total separation in millimeters. Uncheck live tracking for a centered 400 mm viewer with the camera off. Both modes read calibration and temperature over USB.

Start opens a borderless scene for 90 seconds. Escape closes it early and Space toggles mono. The picker replaces itself with the renderer so it cannot reappear on exit. To see diagnostics, run `cargo run --release --features desktop --example cubes -- --list` and then use `--screen INDEX` instead of `--list`.

The build script creates an ad hoc signed app for local development. Distribution requires your own signing and packaging. [Renderer source](../cubes/main.rs) uses the same [scene](../cubes/scene.rs) as the portable Cargo example. See the [game integration guide](../../docs/display.md) to reuse an existing event loop and GPU device.
