# Give a game a second, glasses-free display

The screen is a window into the game world. Put its origin where you want zero disparity. Move the anchor with the game camera, and keep both virtual eye cameras parallel. The SDK handles the asymmetric projections, viewer position, subpixel routing, and the independent USB worker.

## Connection and first light

Use a USB-C connection with DisplayPort Alt Mode **and** USB data. Let the OS negotiate the video link and configure a separate extended desktop, 3840×2160 at 60 Hz. Keep the display upright with the camera above it. Disable mirroring, HDR, desktop zoom, rotation and GPU scaling for the panel. This SDK presents to an OS display surface. It does not change USB-C port policy, persist display settings, switch inputs or replace a display driver.

Run these in a checkout, replacing 1 with the index from the first command. On macOS, winit sometimes lists only model numbers. Indices can change after reconnecting.

```sh
cargo run --release --features desktop --example cubes -- --list
cargo run --release --features desktop --example cubes -- --screen 1 --static --seconds 20
cargo run --release --features desktop --example cubes -- --screen 1 --depth 0.8
```

The static test reads the attached device's calibration and temperature. It assumes a centered viewer at 400 mm with 64 mm eye separation and leaves the camera off. The third command **starts the camera**. Face the display and move slightly. The orange cube should float in front of the border, mint should be near the screen and blue should recede. Press Space for mono or Escape to close. Add `--seconds 60` for automatic exit. Supply `--ports COMMAND EVENTS` if the OS cannot identify the CDC interfaces. With multiple panels, pair each monitor with the correct two ports yourself.

The cubes app uses 80% depth, stabilized tracking, zero prediction and a 0.045-cycle optical guard. Try `--guard 0` for the unmodified optical response, `--raw` to bypass stabilization, or `--lead-ms N` to experiment with horizontal prediction up to 60 ms. Change one parameter at a time. On macOS the window covers the Sony above the menu bar without changing the main display's menu settings.

## Choose the integration layer

| Application | Features | Entry point |
| --- | --- | --- |
| Custom engine with its own USB transport | none | `StereoFrame::new`, `Camera::view_projection`, `Optics::uniforms`, `SHADER` |
| Engine with a different graphics API | `serial` | `LivePanel::open` and `frame` |
| Existing wgpu 30 render graph | `serial,gpu` | `StereoOutput::from_textures` and `encode` |
| WMMD or a winit 0.30 game | `desktop` | `Display::open` and `render` |
| Godot 4 desktop | `serial` | [ElfMn1 node, shader and private bridge](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/godot) |

The SDK has no dependency on WMMD, Godot or the Mac toolkit. The optional GPU backend enables Metal, Vulkan and DX12. The hardware checks so far are on macOS only.

## Game loop

1. Pick a screen anchor and its height in world units. For example, use 2.0 for a two-meter-tall portrait window in a game using meters. Its width is half its height on the tested panel. Local +X points right, +Y up, +Z toward the viewer. The cameras look down −Z. Keep the anchor transform rigid.
2. Advance input, animation, audio and physics once per simulation step. Render the same scene state for both eyes. Use separate per-eye uniforms, depth targets and temporal histories. Share immutable assets and simulation state.
3. For each camera, use `camera.view_projection(screen_height, near, far)?` multiplied on the right by the inverse anchor transform. The result is column-major with depth in 0..1. For engines that own projection construction, use `position(screen_height)` and `frustum(near)` instead. Do not add a second eye offset or toe in the cameras.
4. Draw screen-plane HUD elements identically in both eye targets. Apply tone mapping and antialiasing **before** interleaving. Preserve the final physical pixel grid. Avoid scaling the result even by a single pixel.

Depth 1 uses the measured baseline. A smaller value reduces depth around the screen plane. Zero produces the same centered view for both eyes. This leaves the actual viewer position used for lens routing unchanged. Reducing depth will not correct a scaled or incorrectly positioned output.

## Settings for a game menu

Store preferences per viewer in the host application. Use a new tracking frame for each update. The SDK writes none of these values to the panel.

```rust
use elf_mn1_sdk::display::{StereoFrame, StereoSettings};

fn prepare(frame: StereoFrame, user_ipd: Option<f32>) -> std::io::Result<StereoFrame> {
    StereoSettings {
        depth: 0.8,
        ipd_mm: user_ipd,
        guard_cycles: 0.045,
        ..Default::default()
    }.apply(frame)
}
```

| Rust field | Default | Rust cubes argument | Effect |
|---|---|---|---|
| `depth` | 1 | `--depth` | Scale the selected camera separation from 0 to 1. The Rust demo starts at 0.8. |
| `ipd_mm` | `None` | `--ipd-mm` | Total millimeters, 25–100. Preserve tracked midpoint and 3D eye axis. Apply before depth. |
| `guard_cycles` | 0 | `--guard` | Attenuate boundary contrast from 0 to 0.1. Both demos start at 0.045. |
| `phase_offset_cycles` | 0 | `--phase` | Add −0.5 to +0.5 cycles to the phase origin. Leave at zero for factory alignment. |
| `leakage_gain` | `None` | `--gain` | Keep the model's compensation or override with 0–1. Zero disables correction. |

Check settings with `validate()` before opening a display. The IPD option controls virtual camera geometry. It does not change the physical midpoint used to aim light. Higher contrast, larger disparity and motion can make residual double outlines more apparent. These controls cannot guarantee optical separation.

For the desktop path pass the same settings directly to `display.render_with(settings, draw)`. This replaces the simple `render(depth, draw)` call and uses the explicit per-frame guard. Change stabilization and motion prediction through `display.tracking_mut()` when it returns a live worker. Games that own their render targets can apply settings to the returned frame before preparing projections and encoding both eye views. Use either path once per frame.

## WMMD and winit

Call this once from the host's resumed handler. Pass the host's existing GPU handles. The SDK creates the extra window, targets, worker and presentation surface. It does not create another device or drive a second event loop.

```rust,ignore
use elf_mn1_sdk::display::{desktop::Display, gpu::EYE_FORMAT, PORTRAIT};
use wmmd_render_wgpu::RenderTarget;

let mut sony = Display::open(events, Some(screen_index), &ctx.instance,
                         &ctx.adapter, &ctx.device, &ctx.queue)?;
sony.set_guard(0.045)?; // Optional, same setting as the cubes example.
```

Route redraw requests to `sony.window().id()`. Request another redraw at the game's frame cadence. In the draw handler, adapt the application's per-eye draw function to this shape.

```rust,ignore
let status = sony.render(0.8, |frame| {
    for (camera, view) in frame.view.cameras.into_iter().zip(frame.eyes) {
        let target = RenderTarget::sdr(view, PORTRAIT[0], PORTRAIT[1], EYE_FORMAT);
        draw_eye(camera, target, frame.encoder);
    }
})?;
```

The callback gets RGBA8 unorm attachments. The SDK submits the encoder, composites and presents. `draw_eye` is your scene renderer. Renderers submitting their own eye work must submit to the same queue before the callback returns. The [cubes app](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/cubes) shows a complete winit lifecycle.

With a depth of 0 both cameras are the same and `RenderFrame::mono` is set. Draw only the left eye then: it is shown to both, for half the work. That suits a scene kept alive with `Display::draw_unseen` while nobody is in front of the panel. Ease the depth toward 0 and back over some frames, so that nobody sees it jump.

### Keep existing eye textures

If your renderer already owns two sampleable SDR targets and a presentation surface, create a pass once with `StereoOutput::from_textures(&device, surface_format, [&left, &right])?`. Render cameras from the same `StereoFrame` used for composition. Append `pass.encode(&queue, &mut encoder, &surface_image.texture, frame.optics)?`, submit once and present. The pass accepts single-sample BGRA8/RGBA8 unorm textures. The entire input UV range maps to each portrait view, so render a 1:2 projection or resolve your viewport into a portrait texture first. Only the final 3840×2160 output must be pixel exact. Recreate the pass when replacing the source textures.

### Motion and latency

`LivePanel` stabilizes the measured eye separation and small changes in the viewer's center on each new sensor sample. Larger changes bypass center smoothing. A gap over 40 ms resets the filter. Use `set_stabilization(false)` to bypass it, or `Stabilizer::update` for your own stream. Horizontal prediction is off by default. The optional `set_prediction` extrapolates from three sensor intervals, caps travel at 12 mm and suppresses prediction on gaps and stale samples. Adding 22 ms of lead produced visible jitter on the test unit.

Sample as late as possible. The desktop path reads the current pair after acquiring the drawable. `LivePanel::timed_frame` and `RenderFrame::pose_age` measure time since host receipt, excluding camera processing and subsequent presentation latency. The cubes app targets absolute 60 Hz deadlines and reports frame intervals and pose ages on exit. Timing counts draw callbacks, excludes gaps on reacquisition and does not measure physical scanout.

One frame at a time is on its way to the panel by default, so a frame that misses a refresh halves the rate. If your scene shares the computer with other busy programs, `Display::set_queued(2)` starts the next frame meanwhile. In one scene on an M5 Max with the processor and GPU busy elsewhere, this took the rate from about 25 to 48 a second. The image can then be one refresh further behind the viewer's eyes.

### Ownership and loss

`LivePanel::open` requires one unambiguous device and application video. It holds both serial ports exclusively, so a camera that is already running was left on by a program that crashed, and is stopped and started anew. For manual pairing use `LivePanel::connect(Ports { command, notifications })`. Opening and closing can block for USB timeouts. Connect during initialization. The worker drains events, refreshes camera status every 60 seconds and reads temperature every 15 seconds. It keeps the newest usable sample and starts presenting after five valid samples. Pose age is measured at host receipt. Over 250 ms without fresh data gives `None` or `Status::Acquiring`. Keep polling. The desktop compositor leaves the last image in place, including during a pause. `Status::Retry` allows another redraw on temporary surface loss. On disconnect or a terminal error close the output, rediscover ports and screens, then reopen. Use `Display::close` or `LivePanel::stop` to check shutdown, or drop the owner for best-effort cleanup. Never start two owners for one camera.

## Optical model and limits

The new WGSL and Godot passes were written from the geometry, public SDK calibration fields and measured image behavior. Neither pass loads or embeds Sony shader source, bytecode, textures or runtime libraries. This is an independent experimental model. No formal clean-room certification is claimed.

The 4K transport carries a centered 1080×2160 aperture at x = 1380. Use zero-based integer pixel indices from the top left, RGB emitter offsets (2, 1, 0) and the center origin (1920, 1080). Evaluate refraction separately on the horizontal and vertical axes. For signed displacement d from the head midpoint, gap g, refractive index n and distance z, subtract `g d / sqrt(n² z² + (n² − 1) d²)` in physical units before projecting onto the normal of the slanted lens rows.

The effective pitch scales by `1 + 7.0743e-6 (T − Tcal)`. The phase origin in cycles is `0.25 − offset_average / lens_count` plus a vertical residual divided by the same count. Linearly interpolate the ten residuals at `clamp(y / 216 − 0.5, 0, 9)`. The transition half-width is half a phase bin. The compositor adds a small symmetric correction proportional to the difference between eye colors and clamps each before mixing. These are empirical observations from one calibration and comparisons against reference output. See `Optics::weights` for the unguarded left-eye fractions and `Optics::composite` for a CPU implementation including both color correction and the optional guard.

### Reducing visible ghosting

The SDK's default optical guard is zero. To try the setting used by the cubes, call `display.set_guard(0.045)?` or pass `frame.optics.with_guard(0.045)?` to your compositor. Values range from 0 to 0.1 lens cycles. Near boundaries between viewing zones the guard reduces light specific to one eye while retaining the minimum intensity shared by both eyes per channel. This preserves identical HUD pixels, the camera geometry and the depth setting. A wider guard can dim fine stereo edges or change their color. Judge the result both at rest and during motion.

With the guard disabled, eight synthetic views using one display's calibration agreed with the reference rendering within one 8-bit code value per channel. This checks pixel math only. It cannot measure physical light leakage, viewer tracking accuracy or end-to-end latency.
