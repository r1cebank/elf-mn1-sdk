//! A second window on the host's existing winit event loop and wgpu device.
//! Connect USB separately with [LivePanel]. The host retains its main window.
use super::{LivePanel, OUTPUT, StereoFrame, StereoSettings, Viewer, gpu::StereoOutput};
use std::{io, sync::Arc};
use wgpu::{CurrentSurfaceTexture, Device, Queue, Surface, SurfaceConfiguration, TextureFormat};
use winit::{event_loop::ActiveEventLoop, monitor::MonitorHandle, window::Window};

/// Select the named Sony monitor or an explicit zero-based winit monitor index.
/// Reject ambiguous names, unsupported raster sizes and non-60 Hz timings.
pub fn select(event_loop: &ActiveEventLoop, index: Option<usize>) -> io::Result<MonitorHandle> {
    let mut choices = event_loop
        .available_monitors()
        .enumerate()
        .filter(|(i, m)| {
            if let Some(requested) = index {
                return *i == requested;
            }
            let name = name(m).unwrap_or_default().to_ascii_lowercase();
            ["sr display mn", "elf-mn1"]
                .iter()
                .any(|s| name.contains(s))
        });
    let (_, screen) = choices.next().ok_or_else(|| {
        io::Error::other("no named Sony monitor, list screens and select an index")
    })?;
    if choices.next().is_some() {
        return Err(io::Error::other("multiple Sony monitors, select an index"));
    }
    let size = screen.size();
    if [size.width, size.height] != OUTPUT
        || screen
            .refresh_rate_millihertz()
            .is_some_and(|hz| hz != 0 && !(59000..=61000).contains(&hz))
    {
        return Err(io::Error::other(
            "extend the Sony at 3840×2160 60 Hz without scaling",
        ));
    }
    Ok(screen)
}

/// The monitor's own name. On macOS winit gives only its model number, so ask
/// AppKit, which has the name from the monitor's EDID.
pub fn name(monitor: &MonitorHandle) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        use objc2::{MainThreadMarker, rc::Retained};
        use objc2_app_kit::NSScreen;
        use winit::platform::macos::MonitorHandleExtMacOS;
        let wanted = monitor.ns_screen()?;
        NSScreen::screens(MainThreadMarker::new()?)
            .iter()
            .find(|screen| std::ptr::eq(Retained::as_ptr(screen).cast(), wanted))
            .map(|screen| screen.localizedName().to_string())
    }
    #[cfg(not(target_os = "macos"))]
    monitor.name()
}

/// Open a borderless output without changing the desktop mode or starting USB.
pub fn window(event_loop: &ActiveEventLoop, monitor: &MonitorHandle) -> io::Result<Arc<Window>> {
    let attrs = Window::default_attributes()
        .with_title("ELF-MN1")
        .with_decorations(false)
        .with_resizable(false)
        .with_position(monitor.position())
        .with_inner_size(monitor.size());
    #[cfg(not(target_os = "macos"))]
    let attrs = attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(Some(
        monitor.clone(),
    ))));
    let window = Arc::new(event_loop.create_window(attrs).map_err(io::Error::other)?);
    #[cfg(target_os = "macos")]
    {
        window.set_outer_position(monitor.position());
        cover_screen(&window, monitor)?;
    }
    window.set_cursor_visible(false);
    Ok(window)
}

/// Result of a frame attempt. While acquiring or reacquiring a viewer the
/// previous image stays on screen. No stale pose is passed to the callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Waiting for a fresh, stable eye pair.
    Acquiring,
    /// Surface temporarily unavailable. Try again on a later redraw.
    Retry,
    /// Frame sent to the presentation queue, with camera sequence number.
    Presented(u32),
}

/// The scene callback runs once per stereo pair. Its encoder is submitted
/// automatically after the compositor pass.
pub struct RenderFrame<'a> {
    /// Cameras and optical state sampled together.
    pub view: StereoFrame,
    /// Pose age at render start. Zero for a static or resting viewer.
    pub pose_age: std::time::Duration,
    /// Whether the view follows eyes seen now. False only for the resting
    /// view of [`Display::draw_unseen`]. True for a static viewer.
    pub tracked: bool,
    /// Both eyes see the same, as with a depth of 0. The left attachment is
    /// shown to both then, so the right one need not be drawn.
    pub mono: bool,
    /// Left then right RGBA8 unorm attachments, 1080×2160 each.
    pub eyes: &'a [wgpu::TextureView; 2],
    /// Record any eye-specific render passes here.
    pub encoder: &'a mut wgpu::CommandEncoder,
}

/// A calibrated output on an existing renderer. Owns the camera until dropped.
/// Clones lightweight GPU handles and allocates only the two eye targets and pass.
pub struct Display {
    camera: Viewer,
    window: Arc<Window>,
    surface: Surface<'static>,
    config: SurfaceConfiguration,
    device: Device,
    queue: Queue,
    output: StereoOutput,
    guard: f32,
    unseen: bool,
    /// The window's size as the host tells it, once it does.
    told: Option<[u32; 2]>,
}

impl Display {
    /// Open the second window and start tracking from a host application.
    /// Pass your existing event loop and GPU context. Call once from resumed.
    pub fn open(
        events: &ActiveEventLoop,
        index: Option<usize>,
        instance: &wgpu::Instance,
        adapter: &wgpu::Adapter,
        device: &Device,
        queue: &Queue,
    ) -> io::Result<Self> {
        let screen = select(events, index)?;
        let window = window(events, &screen)?;
        let surface = instance
            .create_surface(window.clone())
            .map_err(io::Error::other)?;
        Self::attach(LivePanel::open()?, window, surface, adapter, device, queue)
    }

    /// Attach to a 4K window and its surface. Use the same instance/adapter as
    /// your engine. All resources stay on the supplied GPU and queue.
    pub fn attach(
        camera: impl Into<Viewer>,
        window: Arc<Window>,
        surface: Surface<'static>,
        adapter: &wgpu::Adapter,
        device: &Device,
        queue: &Queue,
    ) -> io::Result<Self> {
        let mut config = surface
            .get_default_config(adapter, OUTPUT[0], OUTPUT[1])
            .ok_or_else(|| io::Error::other("GPU cannot present to this display"))?;
        config.format = surface
            .get_capabilities(adapter)
            .formats
            .into_iter()
            .find(|f| matches!(f, TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm))
            .ok_or_else(|| io::Error::other("no SDR unorm surface"))?;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 1;
        let output = StereoOutput::new(device, config.format)?;
        surface.configure(device, &config);
        Ok(Self {
            camera: camera.into(),
            window,
            surface,
            config,
            device: device.clone(),
            queue: queue.clone(),
            output,
            guard: 0.,
            unseen: false,
            told: None,
        })
    }
    /// Take the window's physical size from the host, instead of asking the
    /// window before each frame. Needed to draw on another thread than the
    /// event loop's without waiting for it, which on macOS every question to
    /// a window does. Call it once with the size at hand before the first
    /// frame, then for each `Resized` event. From the first call on, frames
    /// leave out winit's `pre_present_notify` too, which only paces redraws
    /// that are requested from winit.
    pub fn resized(&mut self, size: [u32; 2]) {
        self.told = Some(size);
    }
    /// How many frames may be on their way to the panel, 1 or 2. With 1, the
    /// default, eyes are sampled as late as they can be, but a frame that
    /// takes longer than one refresh, from sampling the eyes to the end of its
    /// GPU work, costs two. With 2 the next frame starts meanwhile. That keeps
    /// the rate up while other programs use the GPU or the processor too, but
    /// can put the image one refresh further behind the viewer's eyes, and
    /// takes 33 MB more memory.
    pub fn set_queued(&mut self, frames: u32) {
        let frames = frames.clamp(1, 2);
        if frames != self.config.desired_maximum_frame_latency {
            self.config.desired_maximum_frame_latency = frames;
            self.surface.configure(&self.device, &self.config);
        }
    }
    /// Keep drawing while nobody is in front of the panel, from where the
    /// viewer was last, instead of leaving the last image in place.
    /// [`Status::Acquiring`] is then not returned. Off by default.
    pub fn draw_unseen(&mut self, on: bool) {
        self.unseen = on;
    }
    /// Set the optional optical guard in lens cycles. See [super::Optics::with_guard].
    pub fn set_guard(&mut self, width: f32) -> io::Result<()> {
        super::validate_guard(width)?;
        self.guard = width;
        Ok(())
    }
    /// Change stabilization or prediction without reopening the display.
    /// A fixed-pose viewer has no tracking worker.
    pub fn tracking_mut(&mut self) -> Option<&mut LivePanel> {
        match &mut self.camera {
            Viewer::Tracked(live) => Some(live),
            Viewer::Fixed(_) => None,
        }
    }

    /// Output window for redraw requests and event routing.
    pub fn window(&self) -> &Window {
        &self.window
    }
    /// Render using the latest tracked cameras. Depth ranges from zero (mono)
    /// to one (measured baseline). Skip drawing on tracking loss or occlusion.
    pub fn render(&self, depth: f32, draw: impl FnOnce(RenderFrame<'_>)) -> io::Result<Status> {
        self.render_with(
            StereoSettings {
                depth,
                guard_cycles: self.guard,
                ..Default::default()
            },
            draw,
        )
    }

    /// Use explicit settings for this frame, including the guard. The guard
    /// configured by [Self::set_guard] applies only to [Self::render].
    pub fn render_with(
        &self,
        settings: StereoSettings,
        draw: impl FnOnce(RenderFrame<'_>),
    ) -> io::Result<Status> {
        settings.validate()?;
        use CurrentSurfaceTexture::*;
        let size = self.told.unwrap_or_else(|| {
            let size = self.window.inner_size();
            [size.width, size.height]
        });
        if size.contains(&0) {
            return Ok(Status::Retry);
        }
        if size != OUTPUT {
            return Err(io::Error::other(
                "output changed, expected physical 3840×2160",
            ));
        }
        if self.camera.frame()?.is_none() && !self.unseen {
            return Ok(Status::Acquiring);
        }
        let (image, resize) = match self.surface.get_current_texture() {
            Success(image) => (image, false),
            Suboptimal(image) => (image, true),
            Timeout | Occluded => return Ok(Status::Retry),
            Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Ok(Status::Retry);
            }
            Lost | Validation => {
                return Err(io::Error::other(
                    "display surface lost, reattach the display",
                ));
            }
        };
        let (frame, pose_age, tracked) = match &self.camera {
            Viewer::Tracked(live) => match live.timed_frame()? {
                Some((view, age)) => (view, age, true),
                None if self.unseen => (live.resting_frame()?, std::time::Duration::ZERO, false),
                None => return Ok(Status::Acquiring),
            },
            Viewer::Fixed(view) => (*view, std::time::Duration::ZERO, true),
        };
        let view = settings.apply(frame)?;
        let [left, right] = view.cameras;
        let mono = left.eye_mm == right.eye_mm;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        draw(RenderFrame {
            view,
            pose_age,
            tracked,
            mono,
            eyes: self.output.eyes(),
            encoder: &mut encoder,
        });
        let (queue, target) = (&self.queue, &image.texture);
        if mono {
            (self.output).encode_mono(queue, &mut encoder, target, view.optics)?;
        } else {
            (self.output).encode(queue, &mut encoder, target, view.optics)?;
        }
        self.queue.submit([encoder.finish()]);
        if self.told.is_none() {
            self.window.pre_present_notify();
        }
        self.queue.present(image);
        if resize {
            self.surface.configure(&self.device, &self.config);
        }
        Ok(Status::Presented(view.sequence))
    }
    /// Close the camera and output and report USB shutdown errors.
    pub fn close(self) -> io::Result<()> {
        self.camera.stop()
    }
}

// A floating winit window can sit underneath the macOS menu bar. Align this
// window to the full NSScreen frame and raise just this display's surface.
// Do not change application-wide Dock/menu settings or create a new Space.
#[cfg(target_os = "macos")]
fn cover_screen(window: &Window, monitor: &MonitorHandle) -> io::Result<()> {
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{NSApplication, NSMainMenuWindowLevel};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("create the display on the main thread"))?;
    if window.current_monitor().as_ref() != Some(monitor) {
        return Err(io::Error::other("output window missed the selected screen"));
    }
    let RawWindowHandle::AppKit(handle) =
        window.window_handle().map_err(io::Error::other)?.as_raw()
    else {
        return Err(io::Error::other("expected an AppKit window"));
    };
    let windows = NSApplication::sharedApplication(mtm).windows();
    for native in windows.iter() {
        if native.contentView().is_some_and(|view| {
            std::ptr::eq(Retained::as_ptr(&view).cast(), handle.ns_view.as_ptr())
        }) {
            let screen = native
                .screen()
                .ok_or_else(|| io::Error::other("output screen is gone"))?;
            native.setMovable(false);
            native.setHasShadow(false);
            native.setLevel(NSMainMenuWindowLevel + 1);
            native.setFrame_display(screen.frame(), true);
            if native.frame() != screen.frame() || native.level() <= NSMainMenuWindowLevel {
                return Err(io::Error::other("AppKit could not cover the full panel"));
            }
            return Ok(());
        }
    }
    Err(io::Error::other(
        "cannot identify the output's AppKit window",
    ))
}
