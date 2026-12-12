use super::StereoFrame;
use crate::{
    Calibration, Link, TrackingSession,
    serial::{Ports, Serial, discover},
};
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Default)]
struct State {
    frame: Option<(Instant, StereoFrame)>,
    error: Option<String>,
    motion: Motion,
    filtered: Option<StereoFrame>,
}
// Measure lateral motion over about one 60 Hz display frame. Last three
// sensor intervals on the tested panel. Reject timing gaps and jumps.
#[derive(Default)]
struct Motion {
    history: [Option<(Instant, f32)>; 3],
    speed: f32,
}
impl Motion {
    fn push(&mut self, now: Instant, x: f32) {
        self.speed = 0.;
        if let Some((then, old)) = self.history[0] {
            let dt = now.saturating_duration_since(then).as_secs_f32();
            if (0.008..=0.028).contains(&dt) {
                let v = (x - old) / dt;
                if v.abs() <= 1100. {
                    self.speed = v.signum() * (v.abs() - 12.).max(0.);
                }
            }
        }
        self.history.rotate_left(1);
        self.history[2] = Some((now, x));
    }
    fn shift(&self, lead: Duration, age: Duration) -> f32 {
        if age > Duration::from_millis(20) {
            return 0.;
        }
        (self.speed * lead.as_secs_f32()).clamp(-12., 12.)
    }
}

/// Owns one camera, with continuous event draining and keepalives independent
/// of animation playback. No per-frame USB waits or unbounded sample queue.
/// Drop it or call [Self::stop] on exit. Opening and closing can block on USB.
pub struct LivePanel {
    state: Arc<Mutex<State>>,
    quit: Arc<AtomicBool>,
    worker: Option<JoinHandle<io::Result<()>>>,
    lead: Duration,
    stabilize: bool,
}

impl LivePanel {
    /// Discover a single panel and start tracking. Fails if already in use.
    pub fn open() -> io::Result<Self> {
        Self::connect(Ports::from_ports(&discover()?)?)
    }

    /// Use a known command/event pair. Verifies the product and application video
    /// mode, and reads calibration from this device. Does not switch inputs.
    pub fn connect(ports: Ports) -> io::Result<Self> {
        if ports.command == ports.notifications {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "two distinct ports required",
            ));
        }
        let mut control = ports.connect()?;
        if control.panel_mode()? != 0 {
            return Err(io::Error::other(
                "select application video before opening the display",
            ));
        }
        let cal = Calibration::parse(&control.calibration()?)?;
        let mut temp = control.temperature()?;
        let mut events = Link::new(Serial::open(&ports.notifications)?);
        let state = Arc::new(Mutex::new(State::default()));
        let quit = Arc::new(AtomicBool::new(false));
        let output = state.clone();
        let stop = quit.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("elf-mn1-camera".into())
            .spawn(move || {
                let mut session = match TrackingSession::start(&mut control) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return Ok(());
                    }
                };
                if tx.send(Ok(())).is_err() {
                    return session.stop();
                }
                let mut refresh = Instant::now() + Duration::from_secs(15);
                let mut lock = 0u8;
                let mut previous = None;
                let mut filter = super::Stabilizer::default();
                let result = (|| {
                    while !stop.load(Ordering::Acquire) {
                        let deadline = Instant::now() + Duration::from_millis(50);
                        match session.next_pose(&mut events, &cal, deadline) {
                            Ok(p) if previous != Some(p.frame) => {
                                previous = Some(p.frame);
                                lock = lock.saturating_add(1);
                                if lock >= 5 {
                                    let now = Instant::now();
                                    let frame = StereoFrame::new(&cal, p, temp)?;
                                    let stabilized =
                                        StereoFrame::new(&cal, filter.update(p, now), temp)?;
                                    let mut state = output.lock().unwrap();
                                    state.motion.push(now, frame.optics.0[0][0]);
                                    state.filtered = Some(stabilized);
                                    state.frame = Some((now, frame));
                                }
                            }
                            Ok(_) => {}
                            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                                lock = 0;
                            }
                            Err(e) => return Err(e),
                        }
                        if Instant::now() >= refresh {
                            temp = session.temperature()?;
                            refresh = Instant::now() + Duration::from_secs(15);
                        }
                    }
                    session.stop()
                })();
                if let Err(e) = &result {
                    output.lock().unwrap().error = Some(e.to_string());
                }
                result
            })?;
        rx.recv()
            .map_err(|_| io::Error::other("camera thread exited during setup"))??;
        Ok(Self {
            worker: Some(worker),
            lead: Duration::ZERO,
            stabilize: true,
            state,
            quit,
        })
    }

    /// Toggle adaptive pose stabilization (enabled by default).
    pub fn set_stabilization(&mut self, enable: bool) {
        self.stabilize = enable;
    }

    /// Set bounded horizontal motion prediction. Zero disables prediction.
    /// Prediction is off by default. This does not alter raw USB samples.
    pub fn set_prediction(&mut self, lead: Duration) {
        self.lead = lead.min(Duration::from_millis(60));
    }

    /// Latest stable pair, or None during acquisition or after 250 ms without
    /// a fresh pose. Age is measured from host receipt. Device failures return Err.
    pub fn frame(&self) -> io::Result<Option<StereoFrame>> {
        Ok(self.timed_frame()?.map(|(view, _)| view))
    }
    /// Snapshot and its age since the host received the pair.
    pub fn timed_frame(&self) -> io::Result<Option<(StereoFrame, Duration)>> {
        let state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("camera worker failed"))?;
        if let Some(error) = &state.error {
            return Err(io::Error::other(error.clone()));
        }
        if self.worker.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(io::Error::other("camera worker exited"));
        }
        let Some((t, mut frame)) = state.frame else {
            return Ok(None);
        };
        let age = t.elapsed();
        if age > Duration::from_millis(250) {
            return Ok(None);
        }
        if self.stabilize {
            frame = state.filtered.unwrap_or(frame);
        }
        let shift = state.motion.shift(self.lead, age);
        frame.optics.0[0][0] += shift;
        for camera in &mut frame.cameras {
            camera.eye_mm[0] += shift;
        }
        Ok(Some((frame, age)))
    }
    /// Stop the camera and join the worker, reporting any shutdown error.
    pub fn stop(mut self) -> io::Result<()> {
        self.shutdown()
    }
    fn shutdown(&mut self) -> io::Result<()> {
        self.quit.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker
                .join()
                .map_err(|_| io::Error::other("camera worker panicked"))??;
        }
        Ok(())
    }
}
impl Drop for LivePanel {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Source of coherent frame snapshots. Fixed views are useful for diagnostics.
pub enum Viewer {
    /// Camera managed by the SDK.
    Tracked(LivePanel),
    /// Use an explicit eye pair and optics without starting the camera.
    Fixed(StereoFrame),
}
impl From<LivePanel> for Viewer {
    fn from(value: LivePanel) -> Self {
        Self::Tracked(value)
    }
}
impl Viewer {
    /// Open a live viewer unless an explicit static pose is requested.
    /// Static mode reads the attached panel's calibration and temperature once.
    pub fn connect(ports: Ports, fixed: Option<crate::PanelPose>) -> io::Result<Self> {
        let Some(pose) = fixed else {
            return LivePanel::connect(ports).map(Self::Tracked);
        };
        let mut link = ports.connect()?;
        if link.panel_mode()? != 0 {
            return Err(io::Error::other(
                "select application video before opening the display",
            ));
        }
        let cal = Calibration::parse(&link.calibration()?)?;
        Ok(Self::Fixed(StereoFrame::new(
            &cal,
            pose,
            link.temperature()?,
        )?))
    }

    /// Stop tracking when owned by this viewer.
    pub fn stop(self) -> io::Result<()> {
        if let Self::Tracked(c) = self {
            c.stop()?;
        }
        Ok(())
    }

    /// Get a matched stereo pair, or None while waiting for tracking.
    pub fn frame(&self) -> io::Result<Option<StereoFrame>> {
        match self {
            Self::Tracked(camera) => camera.frame(),
            Self::Fixed(frame) => Ok(Some(*frame)),
        }
    }
}

#[test]
fn bound_motion_and_reject_gaps() {
    let mut m = Motion::default();
    let t = Instant::now();
    let lead = Duration::from_millis(22);
    for i in 0..4 {
        m.push(t + Duration::from_millis(i * 6), i as f32 * 1.2);
    }
    assert!((m.shift(lead, Duration::ZERO) - 4.136).abs() < 0.01);
    assert_eq!(m.shift(lead, Duration::from_millis(21)), 0.);
    assert_eq!(m.shift(Duration::ZERO, Duration::ZERO), 0.);
    m.push(t + Duration::from_millis(75), 150.);
    assert_eq!(m.shift(lead, Duration::ZERO), 0.);
    for i in 0..4 {
        m.push(t + Duration::from_millis(100 + i * 6), 150. - i as f32 * 5.);
    }
    assert_eq!(m.shift(lead, Duration::ZERO), -12.);
}
