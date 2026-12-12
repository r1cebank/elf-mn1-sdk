//! Panel-space poses and scoped camera sessions.
use crate::{
    calibration::Calibration,
    device::{CAMERA_KEEPALIVE_INTERVAL, Link, Transport},
    protocol::EyePose,
};
use std::{io, time::Instant};

/// Eye positions relative to the display, in millimeters.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct PanelPose {
    /// Viewer’s left eye.
    pub left_mm: [f32; 3],
    /// Viewer’s right eye.
    pub right_mm: [f32; 3],
    /// Wrapping frame counter, reset by a new stream.
    pub frame: u32,
}

impl PanelPose {
    /// Synthetic centered viewer in millimeters, for static diagnostics.
    /// Use a positive viewing distance and positive interpupillary distance.
    pub fn centered(distance: f32, ipd: f32) -> Self {
        Self {
            left_mm: [-ipd * 0.5, 0., distance],
            right_mm: [ipd * 0.5, 0., distance],
            frame: 0,
        }
    }
}

/// Map a raw eye pair to panel coordinates and apply the live renderer's
/// geometric validity checks. This checks one sample, not its freshness.
pub fn calibrated_pose(calibration: &Calibration, pose: EyePose) -> Option<PanelPose> {
    let left_mm = calibration.map_sensor_eye_mm(pose.left)?;
    let right_mm = calibration.map_sensor_eye_mm(pose.right)?;
    let [x, y, z] = std::array::from_fn(|axis| right_mm[axis] - left_mm[axis]);
    // A valid pair has distinct eyes and a mostly horizontal baseline.
    ((25.0..=100.0).contains(&x) && y.abs() <= 40.0 && z.abs() <= 70.0).then_some(PanelPose {
        left_mm,
        right_mm,
        frame: pose.frame,
    })
}

/// A borrowed control link for one camera session. Call [`Self::stop`]
/// to observe shutdown errors. Dropping the guard also attempts a stop.
///
/// No background thread is created. Poll [`Self::next_pose`] continuously
/// or call [`Self::keep_alive`] regularly while rendering is paused.
pub struct TrackingSession<'a, T: Transport> {
    control: &'a mut Link<T>,
    refresh: Instant,
    running: bool,
    samples: u64,
}

impl<'a, T: Transport> TrackingSession<'a, T> {
    /// Verify the product and idle state before taking ownership of the stream.
    pub fn start(control: &'a mut Link<T>) -> io::Result<Self> {
        if control.product_name()? != "ELF-MN1" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected ELF-MN1",
            ));
        }
        if control.tracking_status()? != 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "camera is not idle",
            ));
        }
        let session = Self {
            control,
            refresh: Instant::now() + CAMERA_KEEPALIVE_INTERVAL,
            running: true,
            samples: 0,
        };
        // A lost acknowledgement can still mean a running camera. The guard
        // attempts cleanup even if this call fails.
        session.control.start_tracking()?;
        Ok(session)
    }

    /// Refresh the stream if 60 seconds have elapsed. No automatic restart.
    pub fn keep_alive(&mut self) -> io::Result<()> {
        if Instant::now() >= self.refresh {
            if self.control.tracking_status()? != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "camera stopped",
                ));
            }
            self.refresh = Instant::now() + CAMERA_KEEPALIVE_INTERVAL;
        }
        Ok(())
    }

    /// Read the next geometrically valid pose from the **notification** link.
    /// Keeps tracking alive during long waits. A due status transaction can
    /// take up to the command timeout in addition to the pose deadline.
    pub fn next_pose<N: Transport>(
        &mut self,
        notifications: &mut Link<N>,
        calibration: &Calibration,
        deadline: Instant,
    ) -> io::Result<PanelPose> {
        while Instant::now() < deadline {
            self.keep_alive()?;
            match notifications.eye_pose(deadline.min(self.refresh)) {
                Ok(raw) => {
                    self.samples += 1;
                    if let Some(pose) = calibrated_pose(calibration, raw) {
                        return Ok(pose);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::TimedOut && Instant::now() >= self.refresh => {
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    /// Read the panel temperature between samples while keeping ownership of the camera.
    pub fn temperature(&mut self) -> io::Result<f32> {
        self.control.temperature()
    }

    /// Eye records consumed by this session, including invalid eye pairs.
    pub fn samples_received(&self) -> u64 {
        self.samples
    }

    /// Stop this session once and return the device result to the caller.
    pub fn stop(mut self) -> io::Result<()> {
        self.running = false;
        self.control.stop_tracking()
    }
}

impl<T: Transport> Drop for TrackingSession<'_, T> {
    fn drop(&mut self) {
        if self.running {
            let _ = self.control.stop_tracking();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Frame;

    struct StatusPort {
        polls: usize,
        status: u8,
    }

    impl Transport for StatusPort {
        fn write(&mut self, request: &[u8], _: Instant) -> io::Result<()> {
            assert_eq!(request, Frame::request(0x30, 0, &[0xff])?);
            self.polls += 1;
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8], _: Instant) -> io::Result<usize> {
            let frame = Frame {
                group: 1,
                item: 0x30,
                action: 0x41,
                payload: vec![self.status],
            }
            .encode()?;
            buf[..frame.len()].copy_from_slice(&frame);
            Ok(frame.len())
        }
    }

    #[test]
    fn refresh_only_when_due_and_report_stopped_camera() {
        for status in [0, 1] {
            let mut control = Link::new(StatusPort { polls: 0, status });
            let mut session = TrackingSession {
                control: &mut control,
                refresh: Instant::now(),
                running: false,
                samples: 0,
            };
            let result = session.keep_alive();
            if status == 1 {
                result.unwrap();
                session.keep_alive().unwrap();
            } else {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotConnected);
            }
            drop(session);
            assert_eq!(control.into_transport().polls, 1);
        }
    }
}
