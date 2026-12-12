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

The cubes app defaults to 80% depth. Use `--lead-ms 0` to compare unpredicted tracking with the default 22 ms of horizontal prediction. The maximum is 60 ms. On macOS the desktop window covers the full screen above the menu bar, without changing the main display's menu settings.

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

## WMMD and winit

Call this once from the host's resumed handler. Pass the host's existing GPU handles. The SDK creates the extra window, targets, worker and presentation surface. It does not create another device or drive a second event loop.

```rust,ignore
use elf_mn1_sdk::display::{desktop::Display, gpu::EYE_FORMAT, PORTRAIT};
use wmmd_render_wgpu::RenderTarget;

let sony = Display::open(events, Some(screen_index), &ctx.instance,
                         &ctx.adapter, &ctx.device, &ctx.queue)?;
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

### Keep existing eye textures

If your renderer already owns two sampleable SDR targets and a presentation surface, create a pass once with `StereoOutput::from_textures(&device, surface_format, [&left, &right])?`. Render cameras from the same `StereoFrame` used for composition. Append `pass.encode(&queue, &mut encoder, &surface_image.texture, frame.optics)?`, submit once and present. The pass accepts single-sample BGRA8/RGBA8 unorm textures. The entire input UV range maps to each portrait view, so render a 1:2 projection or resolve your viewport into a portrait texture first. Only the final 3840×2160 output must be pixel exact. Recreate the pass when replacing the source textures.

### Motion and latency

`LivePanel::frame` estimates lateral motion over three sensor intervals and translates the virtual cameras and lens model together. The default 22 ms estimate comes from replay experiments with assumed presentation delays. It is not a measurement of your display pipeline. The implementation ignores small movements, caps displacement at 12 mm, suppresses prediction for gaps and older samples, and never changes the measured baseline. Use `set_prediction(Duration::ZERO)` if your engine already predicts poses. The lower-level `TrackingSession` returns unpredicted samples. Live motion quality depends on USB scheduling, viewer distance and your render queue.

### Ownership and loss

`LivePanel::open` requires one unambiguous device, application video and an idle camera. For manual pairing use `LivePanel::connect(Ports { command, notifications })`. Opening and closing can block for USB timeouts. Connect during initialization. The worker drains events, refreshes camera status every 60 seconds and reads temperature every 15 seconds. It keeps the newest usable sample and starts presenting after five valid samples. Pose age is measured at host receipt. Over 250 ms without fresh data gives `None` or `Status::Acquiring`. Keep polling. The desktop compositor leaves the last image in place, including during a pause. `Status::Retry` allows another redraw on temporary surface loss. On disconnect or a terminal error close the output, rediscover ports and screens, then reopen. Use `Display::close` or `LivePanel::stop` to check shutdown, or drop the owner for best-effort cleanup. Never start two owners for one camera.

## Optical model and limits

The new WGSL and Godot passes were written from the geometry, public SDK calibration fields and measured image behavior. Neither pass loads or embeds Sony shader source, bytecode, textures or runtime libraries. This is an independent experimental model. No formal clean-room certification is claimed.

The 4K transport carries a centered 1080×2160 aperture at x = 1380. Pixel centers count down from the top. At each RGB emitter, project a ray toward the eye midpoint through the refracting sheet. Snell's law gives the lateral travel factor for gap g, index n, distance z and lateral vector r as `g / sqrt(n² z² + (n² − 1) |r|²)`. Resolve the crossing perpendicular to the slanted lens rows, then evaluate a periodic two-eye aperture. An edge ramp reduces abrupt transitions. The CPU `weights` method is a reference for ports to other shaders.

The row direction and RGB order come from panel observations. The 7 ppm/°C effective expansion, phase origin relative to half the lens-count field and 0.12-subpixel transition half-width are estimates from one display. The model omits the vertical correction table and vendor color corrections. More units and viewer tests are needed. Synthetic GPU tests and eye-image disparity cannot establish optical separation through a physical lens.
