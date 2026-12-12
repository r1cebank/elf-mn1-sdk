//! Run with --list, then --screen INDEX. --seconds N closes automatically.
mod scene;
use elf_mn1_sdk::{
    PanelPose,
    display::{
        StereoSettings, Viewer,
        desktop::{self, Display, Status},
    },
    serial::{Ports, discover},
};
use std::{
    error::Error,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key, NamedKey},
    window::WindowId,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[derive(Default)]
struct App {
    list: bool,
    screen: Option<usize>,
    ports: Option<Ports>,
    duration: Option<Duration>,
    settings: StereoSettings,
    lead_ms: u64,
    mono: bool,
    fixed: bool,
    raw: bool,
    running: Option<Running>,
    error: Option<Box<dyn Error>>,
}
#[derive(Default)]
struct Stats {
    intervals: [u64; 32],
    ages: [u64; 32],
}
impl Stats {
    fn report(&self) {
        for (label, bins) in [
            ("Frame interval", &self.intervals),
            ("Pose age", &self.ages),
        ] {
            let count = bins.iter().sum::<u64>();
            if count == 0 {
                continue;
            }
            let pct = |p: u64| {
                let mut n = 0;
                bins.iter()
                    .position(|v| {
                        n += v;
                        n * 100 >= count * p
                    })
                    .unwrap()
            };
            eprintln!(
                "{label} in ms, rounded (31 includes higher): p50 {} p95 {} p99 {}, >25 ms {}/{}",
                pct(50),
                pct(95),
                pct(99),
                bins[26..].iter().sum::<u64>(),
                count
            );
        }
    }
    fn add(bins: &mut [u64; 32], dt: Duration) {
        bins[((dt.as_micros() + 500) / 1000).min(31) as usize] += 1;
    }
}
struct Running {
    display: Display,
    scene: scene::Scene,
    queue: wgpu::Queue,
    start: Instant,
    next: Instant,
    visible: bool,
    count: u64,
    last: Instant,
    timing: Stats,
}
impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        if self.list {
            for (i, m) in events.available_monitors().enumerate() {
                println!(
                    "{i}  {}  {}×{}  {:.2} Hz",
                    m.name().unwrap_or_default(),
                    m.size().width,
                    m.size().height,
                    m.refresh_rate_millihertz().unwrap_or(0) as f32 / 1000.
                );
            }
            events.exit();
            return Ok(());
        }
        let monitor = desktop::select(events, self.screen)?;
        let window = desktop::window(events, &monitor)?;
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let scene = scene::Scene::new(&device);
        let ports = match self.ports.take() {
            Some(p) => p,
            None => Ports::from_ports(&discover()?)?,
        };
        let mut camera =
            Viewer::connect(ports, self.fixed.then_some(PanelPose::centered(400., 64.)))?;
        if let Viewer::Tracked(live) = &mut camera {
            live.set_stabilization(!self.raw);
            live.set_prediction(Duration::from_millis(self.lead_ms));
            eprintln!(
                "Depth {}, motion prediction {} ms",
                self.settings.depth, self.lead_ms
            );
        }
        let display = Display::attach(camera, window, surface, &adapter, &device, &queue)?;
        eprintln!("Optical guard {} cycles", self.settings.guard_cycles);
        let now = Instant::now();
        eprintln!(
            "{} on {:?}, {:?} via {:?}. Face the display. Space toggles mono, Esc closes.",
            if self.fixed {
                "Static viewer at 400 mm"
            } else {
                "Camera started"
            },
            monitor.name(),
            display.window().inner_size(),
            adapter.get_info().backend
        );
        self.running = Some(Running {
            display,
            queue,
            scene,
            start: now,
            next: now,
            visible: false,
            count: 0,
            last: now,
            timing: Stats::default(),
        });
        Ok(())
    }
    fn finish(&mut self, events: &ActiveEventLoop) {
        if let Some(r) = self.running.take() {
            eprintln!(
                "{} stereo pairs presented in {:.1} s",
                r.count,
                r.start.elapsed().as_secs_f32()
            );
            r.timing.report();
            if let Err(e) = r.display.close() {
                self.error.get_or_insert(e.into());
            }
        }
        events.exit();
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.running.is_none()
            && let Err(e) = self.open(events)
        {
            self.error = Some(e);
            events.exit();
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(r) = self.running.as_mut() else {
            return;
        };
        if self
            .duration
            .is_some_and(|limit| r.start.elapsed() >= limit)
        {
            self.finish(events);
            return;
        }
        let now = Instant::now();
        if now >= r.next {
            r.display.window().request_redraw();
            let interval = if r.visible {
                Duration::from_nanos(16_666_667)
            } else {
                Duration::from_millis(32)
            };
            // Keep absolute deadlines instead of accumulating wake-up error.
            r.next += interval;
            if r.next <= now {
                r.next = now + interval;
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(r.next));
    }
    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.finish(events),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                match event.logical_key {
                    Key::Named(NamedKey::Escape) => self.finish(events),
                    Key::Named(NamedKey::Space) => {
                        self.mono = !self.mono;
                        eprintln!("Mono: {}", self.mono);
                    }
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(r) = self.running.as_mut() else {
                    return;
                };

                let mut settings = self.settings;
                if self.mono {
                    settings.depth = 0.;
                }
                match r.display.render_with(settings, |frame| {
                    Stats::add(&mut r.timing.ages, frame.pose_age);
                    let now = Instant::now();
                    if r.visible {
                        Stats::add(&mut r.timing.intervals, now - r.last);
                    }
                    r.last = now;
                    r.scene
                        .draw(&r.queue, frame, r.start.elapsed().as_secs_f32())
                }) {
                    Ok(Status::Presented(n)) => {
                        if !r.visible {
                            eprintln!("Using viewer frame {n}, presenting cubes.");
                        }
                        r.visible = true;
                        r.count += 1;
                    }
                    Ok(Status::Acquiring) if r.visible => {
                        eprintln!("Tracking stale, holding frame.");
                        r.visible = false;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        self.error = Some(e.into());
                        self.finish(events);
                    }
                }
            }
            _ => {}
        }
    }
}
fn main() -> Result<()> {
    let mut app = App {
        settings: StereoSettings {
            depth: 0.8,
            guard_cycles: 0.045,
            ..Default::default()
        },
        lead_ms: 0,
        ..Default::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(option) = args.next() {
        let mut value = || args.next().ok_or("missing argument");
        match option.as_str() {
            "--list" => app.list = true,
            "--raw" => app.raw = true,
            "--static" => app.fixed = true,
            "--screen" => app.screen = Some(value()?.parse()?),
            "--seconds" => app.duration = Some(Duration::from_secs(value()?.parse()?)),
            "--ports" => {
                app.ports = Some(Ports {
                    command: value()?,
                    notifications: value()?,
                })
            }
            "--lead-ms" => app.lead_ms = value()?.parse()?,
            "--ipd-mm" => app.settings.ipd_mm = Some(value()?.parse()?),
            "--phase" => app.settings.phase_offset_cycles = value()?.parse()?,
            "--gain" => app.settings.leakage_gain = Some(value()?.parse()?),
            "--guard" => app.settings.guard_cycles = value()?.parse()?,
            "--depth" => app.settings.depth = value()?.parse()?,
            "--help" | "-h" => {
                println!(
                    "cubes [--list] [--static] [--raw] [--screen INDEX] [--ports COMMAND EVENTS] [--depth 0..1] [--ipd-mm 25..100] [--phase -0.5..0.5] [--gain 0..1] [--guard 0..0.1] [--lead-ms 0..60] [--seconds N]"
                );
                return Ok(());
            }
            _ => return Err(format!("unknown option {option}").into()),
        }
    }
    app.settings.validate()?;
    if app.lead_ms > 60 {
        return Err("expected lead between 0 and 60 ms".into());
    }
    EventLoop::new()?.run_app(&mut app)?;
    if let Some(e) = app.error {
        return Err(e);
    }
    Ok(())
}
