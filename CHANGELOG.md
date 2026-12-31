# Changelog

## Unreleased

- `LivePanel::take_events` reports volume button presses while tracking runs, and `TrackingSession::next_pose_with` hands them to lower-level hosts.
- `LivePanel::levels`, `set_volume` and `set_brightness` read and change the panel's levels while tracking, without waiting on USB.
- `Display::draw_unseen` keeps a scene alive while nobody is in front of the panel, drawn from where the viewer was last. `RenderFrame::tracked` tells the two apart and `LivePanel::resting_frame` gives the view to custom hosts.
- `Display::resized` takes the window's size from the host, so that a host can draw on another thread than its event loop's without waiting for it.
- `Display::set_queued` lets a second frame wait for the panel, which keeps the rate up while other programs are busy, for up to one refresh more delay.
- With a depth of 0, `RenderFrame::mono` is set and only the left attachment needs drawing: it is shown to both eyes, for half the work. `StereoOutput::encode_mono` does the same for custom hosts.
- `LivePanel` takes over a camera that a crashed program left running, instead of failing with "camera is not idle" until the panel is unplugged. `TrackingSession::take_over` does the same for hosts with an exclusive control link; `start` still leaves a running camera alone.
- Tracking errors keep their `io::ErrorKind`. An unplugged panel reports `NotConnected`.
- `desktop::select` finds the Sony by name on macOS, where winit reports only a model number. `desktop::name` gives any monitor's name.

## 0.2.0

- DisplayPort stereo cameras, depth adjustment, a CPU lens model and independent WGSL compositor.
- Optional background USB tracking, wgpu 30 pass and winit 0.30 presentation window.
- Calibrated row and color correction, adjustable optical guard and adaptive pose stabilization. The cubes example uses 80% depth, a 0.045-cycle guard and no prediction.
- Per-frame `StereoSettings` for depth, optional total eye separation, guard width, phase and leakage correction. Live tracking settings can change while rendering.
- Native macOS example with an AppKit display picker, Godot 4 editor project with a private Rust bridge, Rust cubes example and WMMD guide.
- English, Japanese and Simplified Chinese setup guides and a captured scene preview.

### Upgrading from 0.1

The existing USB API and dependency-free default remain available. Change the dependency to `0.2` and keep `serial` for desktop USB access. Add `desktop` for the managed window or `gpu` for a wgpu 30 render graph. Rust 1.88 or later is required. Hardware verification covers one ELF-MN1 on Apple silicon. Motion and high-contrast edges can still show ghosting.

## 0.1.0 (2026-12-12)

- Searchable offline catalog of 76 discovered USB requests, with evidence and arguments.
- Standalone Rust library for ELF-MN1 discovery, control, calibration and eye tracking.
- Optional desktop serial adapter and support for custom transports.
- Scoped tracking sessions with keepalive, geometric pose filtering and automatic cleanup.
- Portable optical parameters for external renderers. Native windowing and shader assets stay in the host application.
