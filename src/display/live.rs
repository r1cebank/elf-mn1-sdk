use super::StereoFrame;
use crate::{
    Calibration, Link, Notification, PanelPose, TrackingSession,
    serial::{Ports, Serial, discover},
};
use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Events kept for a host that does not read them. The oldest go first.
const EVENTS_KEPT: usize = 32;

/// Something that happened on the panel itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanelEvent {
    /// A volume button was pressed. Also sent at either end of the range,
    /// where the level stays as it was.
    VolumeButton {
        /// The volume after the press, 0 to 30.
        level: u8,
    },
}

/// The panel's own settings, each 0 to 30.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelLevels {
    /// Volume of the built-in speaker.
    pub volume: u8,
    /// Brightness of the screen.
    pub brightness: u8,
}

/// A setting for the worker to change between samples.
enum Order {
    Volume(u8),
    Brightness(u8),
}

#[derive(Default)]
struct State {
    frame: Option<(Instant, StereoFrame)>,
    resting: Option<StereoFrame>,
    error: Option<(io::ErrorKind, String)>,
    motion: Motion,
    filtered: Option<StereoFrame>,
    events: VecDeque<PanelEvent>,
    levels: Option<PanelLevels>,
}
impl State {
    fn notice(&mut self, notification: Notification) {
        if let Notification::AudioVolume { level, .. } = notification {
            if let Some(levels) = &mut self.levels {
                levels.volume = level;
            }
            if self.events.len() == EVENTS_KEPT {
                self.events.pop_front();
            }
            self.events.push_back(PanelEvent::VolumeButton { level });
        }
    }
}

/// Carry out the newest order of each kind and report the resulting levels.
/// A level the panel did not take is read back, not treated as a failure.
fn obey<T: crate::Transport>(
    session: &mut TrackingSession<'_, T>,
    orders: &mpsc::Receiver<Order>,
    state: &Mutex<State>,
) -> io::Result<()> {
    let (mut volume, mut brightness) = (None, None);
    for order in orders.try_iter() {
        match order {
            Order::Volume(level) => volume = Some(level),
            Order::Brightness(level) => brightness = Some(level),
        }
    }
    if volume.is_none() && brightness.is_none() {
        return Ok(());
    }
    if let Some(level) = volume {
        let _ = session.set_audio_volume(level);
    }
    if let Some(level) = brightness {
        let _ = session.set_brightness(level);
    }
    let levels = PanelLevels {
        volume: session.audio_volume()?,
        brightness: session.brightness()?,
    };
    state.lock().unwrap().levels = Some(levels);
    Ok(())
}

/// Tell an unplugged panel from any other failure: its port is gone.
fn name_failure(error: &io::Error, port_present: bool) -> (io::ErrorKind, String) {
    if port_present {
        (error.kind(), error.to_string())
    } else {
        (
            io::ErrorKind::NotConnected,
            format!("display disconnected ({error})"),
        )
    }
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
    orders: mpsc::Sender<Order>,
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
        let levels = PanelLevels {
            volume: control.audio_volume()?,
            brightness: control.brightness()?,
        };
        let mut events = Link::new(Serial::open(&ports.notifications)?);
        let state = Arc::new(Mutex::new(State {
            levels: Some(levels),
            resting: Some(StereoFrame::new(
                &cal,
                PanelPose::centered(450., 63.),
                temp,
            )?),
            ..State::default()
        }));
        let (orders, inbox) = mpsc::channel();
        let quit = Arc::new(AtomicBool::new(false));
        let output = state.clone();
        let stop = quit.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("elf-mn1-camera".into())
            .spawn(move || {
                // Both serial ports are held exclusively.
                let mut session = match TrackingSession::take_over(&mut control) {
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
                        let notice = |event| output.lock().unwrap().notice(event);
                        match session.next_pose_with(&mut events, &cal, deadline, notice) {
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
                                    state.resting = Some(stabilized);
                                    state.frame = Some((now, frame));
                                }
                            }
                            Ok(_) => {}
                            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                                lock = 0;
                            }
                            Err(e) => return Err(e),
                        }
                        obey(&mut session, &inbox, &output)?;
                        if Instant::now() >= refresh {
                            temp = session.temperature()?;
                            refresh = Instant::now() + Duration::from_secs(15);
                        }
                    }
                    session.stop()
                })();
                if let Err(e) = &result {
                    // Enumeration that fails says nothing about the cable.
                    let present = discover().map_or(true, |found| {
                        found.iter().any(|port| port.name == ports.command)
                    });
                    output.lock().unwrap().error = Some(name_failure(e, present));
                }
                result
            })?;
        rx.recv()
            .map_err(|_| io::Error::other("camera thread exited during setup"))??;
        Ok(Self {
            worker: Some(worker),
            orders,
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

    /// Take the events since the last call, oldest first. At most the newest
    /// 32 are kept. They stay readable after a device failure.
    pub fn take_events(&self) -> Vec<PanelEvent> {
        let state = self.state.lock();
        state.map_or_else(|_| Vec::new(), |mut s| s.events.drain(..).collect())
    }

    /// Volume and brightness as last read from the panel. Follows the volume
    /// buttons and, once the panel has taken them, [`Self::set_volume`] and
    /// [`Self::set_brightness`].
    pub fn levels(&self) -> Option<PanelLevels> {
        self.state.lock().ok().and_then(|state| state.levels)
    }

    /// Ask for a volume from 0 to 30 without waiting for the panel. When
    /// several are asked for in a row only the newest is sent.
    pub fn set_volume(&self, level: u8) -> io::Result<()> {
        self.order(level, Order::Volume)
    }

    /// Ask for a brightness from 0 to 30 without waiting for the panel.
    pub fn set_brightness(&self, level: u8) -> io::Result<()> {
        self.order(level, Order::Brightness)
    }

    fn order(&self, level: u8, order: impl Fn(u8) -> Order) -> io::Result<()> {
        if level > 30 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "brightness and volume levels must be in 0..=30",
            ));
        }
        self.orders
            .send(order(level))
            .map_err(|_| io::Error::new(io::ErrorKind::NotConnected, "camera worker exited"))
    }

    /// Latest stable pair, or None during acquisition or after 250 ms without
    /// a fresh pose. Age is measured from host receipt. Device failures return
    /// Err, with [`io::ErrorKind::NotConnected`] when the panel was unplugged.
    pub fn frame(&self) -> io::Result<Option<StereoFrame>> {
        Ok(self.timed_frame()?.map(|(view, _)| view))
    }
    /// Snapshot and its age since the host received the pair.
    pub fn timed_frame(&self) -> io::Result<Option<(StereoFrame, Duration)>> {
        let state = self.working()?;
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
    /// The view to draw while nobody is seen: where the viewer was last, or
    /// 450 mm in front of the center before anyone was. Fails as
    /// [`Self::frame`] does.
    pub fn resting_frame(&self) -> io::Result<StereoFrame> {
        self.working()?
            .resting
            .ok_or_else(|| io::Error::other("no view of the panel"))
    }
    /// The worker's state, or why it no longer works.
    fn working(&self) -> io::Result<MutexGuard<'_, State>> {
        let state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("camera worker failed"))?;
        if let Some((kind, message)) = &state.error {
            return Err(io::Error::new(*kind, message.clone()));
        }
        if self.worker.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(io::Error::other("camera worker exited"));
        }
        Ok(state)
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
fn volume_presses_are_kept_in_order_and_bounded() {
    let mut state = State {
        levels: Some(PanelLevels {
            volume: 3,
            brightness: 20,
        }),
        ..State::default()
    };
    state.notice(Notification::CameraStartup([0; 32]));
    assert!(state.events.is_empty());
    for level in 0..40 {
        state.notice(Notification::AudioVolume {
            raw_first: 0,
            level,
        });
    }
    assert_eq!(state.events.len(), EVENTS_KEPT);
    assert_eq!(
        state.events.front(),
        Some(&PanelEvent::VolumeButton { level: 8 })
    );
    let levels = state.levels.unwrap();
    assert_eq!((levels.volume, levels.brightness), (39, 20));
}

#[test]
fn presses_on_a_real_panel_reach_the_host() {
    // What an ELF-MN1 sent for a press of each button: 26, 27, then 27 again.
    let received = [
        [0x59, 0x08, 0x01, 0x02, 0x3f, 0x01, 0x02, 0x01, 0x1a, 0x68],
        [0x59, 0x08, 0x01, 0x02, 0x3f, 0x01, 0x02, 0x00, 0x1b, 0x68],
        [0x59, 0x08, 0x01, 0x02, 0x3f, 0x01, 0x02, 0x01, 0x1b, 0x69],
    ]
    .concat();
    let mut decoder = crate::protocol::Decoder::default();
    let mut state = State::default();
    // Serial reads end anywhere, also inside a packet.
    for part in received.chunks(7) {
        decoder.push(part);
        while let Some(frame) = decoder.next_frame() {
            state.notice(Notification::from_frame(&frame).unwrap());
        }
    }
    let events: Vec<_> = state.events.into();
    assert_eq!(
        events,
        [26, 27, 27].map(|level| PanelEvent::VolumeButton { level })
    );
}

#[test]
fn a_missing_port_reads_as_disconnected() {
    let error = io::Error::new(io::ErrorKind::BrokenPipe, "gone");
    assert_eq!(name_failure(&error, true).0, io::ErrorKind::BrokenPipe);
    assert_eq!(name_failure(&error, false).0, io::ErrorKind::NotConnected);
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
