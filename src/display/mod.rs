//! Engine-independent stereo geometry for the ELF-MN1 DisplayPort Alt Mode output.
//!
//! The OS negotiates USB-C video. Supply an extended 4K surface at native scale.
//! Coordinates are millimeters from screen center, +X right, +Y up, +Z toward
//! the viewer. Both cameras look along -Z. Never toe them in.
//! See the [integration guide](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/display.md).

use crate::{Calibration, PanelPose};
use std::io;
#[cfg(feature = "serial")]
mod live;
#[cfg(feature = "serial")]
pub use live::{LivePanel, PanelEvent, PanelLevels, Viewer};
#[cfg(feature = "desktop")]
pub mod desktop;
#[cfg(feature = "gpu")]
pub mod gpu;

/// Physical pixels in the extended display framebuffer.
pub const OUTPUT: [u32; 2] = [3840, 2160];
/// Centered portrait region, in physical pixels.
pub const PORTRAIT: [u32; 2] = [1080, 2160];
/// Horizontal offset in the 4K transport raster.
pub const LEFT: u32 = (OUTPUT[0] - PORTRAIT[0]) / 2;
/// Standalone WGSL fullscreen triangle and two-texture optical pass.
pub const SHADER: &str = include_str!("interleave.wgsl");

/// One off-axis camera. Translate the view by minus the eye position.
/// The screen plane stays fixed when the viewer moves.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    /// Eye in panel-local millimeters.
    pub eye_mm: [f32; 3],
    /// Physical width and height of the visible screen.
    pub panel_mm: [f32; 2],
}

impl Camera {
    /// Left, right, bottom and top at a positive near distance, in the caller's units.
    /// The result scales with near. Use the same scale for both cameras.
    pub fn frustum(&self, near: f32) -> [f32; 4] {
        let [x, y, z] = self.eye_mm;
        let [w, h] = self.panel_mm;
        let k = near / z;
        [
            (-0.5 * w - x) * k,
            (0.5 * w - x) * k,
            (-0.5 * h - y) * k,
            (0.5 * h - y) * k,
        ]
    }

    /// Translate the camera into scene units given the height of the
    /// virtual window. For example use 2.0 for a two-meter-tall portal.
    pub fn position(&self, screen_height: f32) -> io::Result<[f32; 3]> {
        let scale = screen_height / self.panel_mm[1];
        let pos = self.eye_mm.map(|x| x * scale);
        if !screen_height.is_finite()
            || screen_height <= 0.
            || pos[2] <= 0.
            || !pos.iter().all(|v| v.is_finite())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid screen size or eye position",
            ));
        }
        Ok(pos)
    }

    /// Column-major projection times view, relative to the screen center.
    /// Multiply by the inverse world transform of the screen anchor on the right.
    pub fn view_projection(
        &self,
        screen_height: f32,
        near: f32,
        far: f32,
    ) -> io::Result<[[f32; 4]; 4]> {
        let [x, y, z] = self.position(screen_height)?;
        let mut m = self.projection(near, far)?;
        m[3] = std::array::from_fn(|i| m[3][i] - (x * m[0][i] + y * m[1][i] + z * m[2][i]));
        Ok(m)
    }

    /// Column-major right-handed projection, depth 0..1 (WebGPU, Metal, D3D).
    /// Use positive near and far distances in scene units, with far > near.
    pub fn projection(&self, near: f32, far: f32) -> io::Result<[[f32; 4]; 4]> {
        if !(near > 0. && far > near && far.is_finite()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid clipping planes",
            ));
        }
        let [l, r, b, t] = self.frustum(near);
        let depth = far / (near - far);
        let m = [
            [2. * near / (r - l), 0., 0., 0.],
            [0., 2. * near / (t - b), 0., 0.],
            [(r + l) / (r - l), (t + b) / (t - b), depth, -1.],
            [0., 0., near * depth, 0.],
        ];
        if !m.iter().flatten().all(|v| v.is_finite()) || r <= l || t <= b {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid camera geometry",
            ));
        }
        Ok(m)
    }
}

/// A matched pair of eye cameras and the optical parameters for the same instant.
/// Update game state once, render both cameras, then composite using this snapshot.
#[derive(Clone, Copy, Debug)]
pub struct StereoFrame {
    /// Left then right. Both are parallel and share the same screen plane.
    pub cameras: [Camera; 2],
    /// Camera sequence number, which may wrap.
    pub sequence: u32,
    /// Lens parameters for this viewer.
    pub optics: Optics,
}

impl StereoFrame {
    /// Build from an application's own tracking session or a recorded pose.
    pub fn new(cal: &Calibration, pose: PanelPose, temperature_c: f32) -> io::Result<Self> {
        let eyes = [pose.left_mm, pose.right_mm];
        let head = std::array::from_fn(|i| (eyes[0][i] + eyes[1][i]) * 0.5);
        if !cal.panel_size.iter().all(|&v| v.is_finite() && v > 0.)
            || eyes
                .iter()
                .any(|e| e[2] <= 0. || !e.iter().all(|v| v.is_finite()))
            || eyes[0][0] >= eyes[1][0]
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a physical panel and ordered eye pair",
            ));
        }
        let p = cal.interleave_parameters(false, head, temperature_c)?;
        // Model effective lattice expansion relative to the factory reference.
        // The expansion rate and phase origin are empirical, not firmware specifications.
        let expansion = 1. + 7.0743e-6 * (temperature_c - p.reference_temperature);
        // The offset and the ten residuals use the same phase-bin unit.
        let step = 1. / p.lens_count as f32;
        let mut rows = [0.; 12];
        for (value, correction) in rows.iter_mut().zip(p.vertical_map) {
            *value = correction * step;
        }
        let optics = Optics([
            [head[0], head[1], head[2], p.distance],
            [p.pitch[0], p.pitch[1], p.squared_index, 1. / p.slant],
            [
                1. / (p.nx * expansion),
                0.25 - p.offset_average * step,
                0.5 * step,
                (1. - p.crosstalk_alpha) / p.crosstalk_alpha,
            ],
            rows[0..4].try_into().unwrap(),
            rows[4..8].try_into().unwrap(),
            rows[8..12].try_into().unwrap(),
        ]);
        if p.distance <= 0. || expansion <= 0. || !optics.0.iter().flatten().all(|v| v.is_finite())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid lens geometry",
            ));
        }
        Ok(Self {
            cameras: eyes.map(|eye_mm| Camera {
                eye_mm,
                panel_mm: cal.panel_size,
            }),
            sequence: pose.frame,
            optics,
        })
    }

    /// Keep the viewer's midpoint and scale apparent depth around the panel plane.
    /// Zero produces identical mono views. One preserves the measured baseline.
    /// This never changes which subpixels are aimed at the physical eyes.
    pub fn with_depth(mut self, strength: f32) -> io::Result<Self> {
        if !(0.0..=1.0).contains(&strength) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "depth must be 0..=1",
            ));
        }
        for c in &mut self.cameras {
            for (v, mid) in c.eye_mm.iter_mut().zip(self.optics.0[0]) {
                *v = mid + (*v - mid) * strength;
            }
        }
        Ok(self)
    }
}

/// Per-viewer settings for a single frame. Apply to a fresh [StereoFrame]
/// each time. Defaults keep the tracked separation and calibrated optics.
///
/// ```
/// use elf_mn1_sdk::display::StereoSettings;
/// let options = StereoSettings { depth: 0.8, guard_cycles: 0.045, ..Default::default() };
/// options.validate().unwrap();
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StereoSettings {
    /// Scale the selected baseline around the midpoint, 0 (mono) to 1.
    pub depth: f32,
    /// Total interpupillary distance in mm, or None to use measured eye positions.
    pub ipd_mm: Option<f32>,
    /// Optical guard width in lens cycles from 0 to 0.1.
    pub guard_cycles: f32,
    /// Signed offset added to the phase origin in cycles, from -0.5 to 0.5.
    pub phase_offset_cycles: f32,
    /// Override symmetric color compensation (0 disables it, 1 is maximum).
    /// None keeps the calibration model's gain.
    pub leakage_gain: Option<f32>,
}

impl Default for StereoSettings {
    fn default() -> Self {
        Self {
            depth: 1.,
            ipd_mm: None,
            guard_cycles: 0.,
            phase_offset_cycles: 0.,
            leakage_gain: None,
        }
    }
}

impl StereoSettings {
    /// Check UI or configuration values before opening any devices.
    pub fn validate(&self) -> io::Result<()> {
        let check = |valid, message| {
            if valid {
                Ok(())
            } else {
                Err(io::Error::new(io::ErrorKind::InvalidInput, message))
            }
        };
        check((0.0..=1.).contains(&self.depth), "depth must be 0..=1")?;
        check(
            self.ipd_mm.is_none_or(|v| (25.0..=100.).contains(&v)),
            "IPD must be 25..=100 mm",
        )?;
        check(
            (-0.5..=0.5).contains(&self.phase_offset_cycles),
            "phase offset must be -0.5..=0.5 cycles",
        )?;
        check(
            self.leakage_gain.is_none_or(|v| (0.0..=1.).contains(&v)),
            "leakage gain must be 0..=1",
        )?;
        validate_guard(self.guard_cycles)
    }

    /// Preserve the tracked midpoint and eye axis. Apply the optional total
    /// separation before depth scaling. Optical overrides affect only this copy.
    pub fn apply(self, mut frame: StereoFrame) -> io::Result<StereoFrame> {
        self.validate()?;
        if let Some(mm) = self.ipd_mm {
            let [l, r] = frame.cameras;
            let axis: [f32; 3] = std::array::from_fn(|k| r.eye_mm[k] - l.eye_mm[k]);
            let length = axis.iter().map(|v| v * v).sum::<f32>().sqrt();
            if !length.is_finite() || axis[0] <= 0. || length <= f32::EPSILON {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "expected a valid eye axis before depth scaling",
                ));
            }
            for (camera, sign) in frame.cameras.iter_mut().zip([-1., 1.]) {
                camera.eye_mm = std::array::from_fn(|i| {
                    frame.optics.0[0][i] + sign * 0.5 * mm * self.depth * (axis[i] / length)
                });
                if camera.eye_mm[2] <= 0. {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "virtual eye behind panel",
                    ));
                }
            }
        } else if self.depth != 1. {
            frame = frame.with_depth(self.depth)?;
        }
        frame.optics.0[2][1] += self.phase_offset_cycles;
        if let Some(gain) = self.leakage_gain {
            frame.optics.0[2][3] = gain;
        }
        frame.optics = frame.optics.with_guard(self.guard_cycles)?;
        Ok(frame)
    }
}

/// Six padded vectors, shared by the CPU reference and GPU compositors.
#[derive(Clone, Copy, Debug)]
pub struct Optics([[f32; 4]; 6]);

impl Optics {
    /// Head xyz and lens separation, pitches and squared index and reciprocal slant,
    /// then spatial frequency, phase origin in cycles, edge half-width and leakage gain.
    /// Last three vectors contain ten vertical offsets in cycles followed by
    /// guard width in cycles and one reserved zero.
    pub fn uniforms(&self) -> [[f32; 4]; 6] {
        self.0
    }

    /// Attenuate eye-specific contrast near ambiguous optical boundaries.
    /// Width is measured in lens cycles (0..=0.1). Zero disables the guard.
    /// This can dim high-disparity edges. Shared content stays unchanged.
    pub fn with_guard(mut self, width: f32) -> io::Result<Self> {
        validate_guard(width)?;
        self.0[5][2] = width;
        Ok(self)
    }
    /// Reference left-eye fractions before optional guard attenuation for RGB at a physical 4K pixel, top left origin.
    /// Outside the portrait aperture the compositor emits opaque black.
    pub fn weights(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        let edge = self.0[2][2];
        self.boundaries(x, y)
            .map(|b| b.map(|d| (0.5 + d / (2. * edge)).clamp(0., 1.)))
    }

    fn boundaries(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if !(LEFT..LEFT + PORTRAIT[0]).contains(&x) || y >= OUTPUT[1] {
            return None;
        }
        let [
            [hx, hy, hz, gap],
            [px, py, n2, slope],
            [frequency, origin, _, _],
            ..,
        ] = self.0;
        let sample = (y as f32 / 216. - 0.5).clamp(0., 9.);
        let i = sample as usize;
        let rows = self.0[3..].as_flattened();
        let offset = origin + rows[i] + sample.fract() * (rows[i + 1] - rows[i]);
        let project = |v: f32| gap * v / (n2 * hz * hz + (n2 - 1.) * v * v).sqrt();
        let row = y as f32 - 1080.;
        let transverse = (row - project(row * py + hy) / py) * slope;
        Some([2., 1., 0.].map(|channel| {
            let slot = (x as f32 - 1920.) * 3. + channel;
            let axial = slot - project(slot * px - hx) / px;
            let cycle = (axial - transverse) * frequency - offset;
            let d = (cycle - cycle.round()).abs();
            0.25 - d
        }))
    }

    /// Composite two normalized SDR colors, including symmetric crosstalk
    /// compensation. Returns black outside the active portrait region.
    pub fn composite(&self, x: u32, y: u32, left: [f32; 3], right: [f32; 3]) -> [f32; 3] {
        let Some(boundaries) = self.boundaries(x, y) else {
            return [0.; 3];
        };
        std::array::from_fn(|i| {
            let leakage = (left[i] - right[i]) * self.0[2][3];
            let l = (left[i] + leakage).clamp(0., 1.);
            let r = (right[i] - leakage).clamp(0., 1.);
            let d = boundaries[i];
            let w = (0.5 + d / (2. * self.0[2][2])).clamp(0., 1.);
            let base = r + (l - r) * w;
            let width = self.0[5][2];
            if width == 0. {
                return base;
            }
            let t = ((d.abs() / width - 0.25) / 1.25).clamp(0., 1.);
            let common = l.min(r);
            common + (base - common) * t * t * (3. - 2. * t)
        })
    }
}

fn validate_guard(width: f32) -> io::Result<()> {
    if !(0.0..=0.1).contains(&width) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "guard must be 0..=0.1 lens cycles",
        ));
    }
    Ok(())
}

/// Adaptive eye stabilization for applications with a custom tracking source.
/// Call once per new calibrated pair. Time is monotonic host sample time.
/// Both eyes share one filtered center. Large motions bypass center smoothing.
#[derive(Default, Debug)]
pub struct Stabilizer {
    previous: Option<(std::time::Instant, PanelPose)>,
}
impl Stabilizer {
    /// Suppress small measurement changes and independently steady the eye
    /// baseline. A gap longer than 40 ms starts a new history.
    pub fn update(&mut self, mut pair: PanelPose, now: std::time::Instant) -> PanelPose {
        if let Some((last, old)) = self.previous
            && let Some(dt) = now.checked_duration_since(last)
            && dt.as_millis() <= 40
            && !dt.is_zero()
        {
            let elapsed = dt.as_secs_f32();
            for k in 0..3 {
                let center = (pair.left_mm[k] + pair.right_mm[k]) * 0.5;
                let delta = (old.left_mm[k] + old.right_mm[k]) * 0.5 - center;
                // The influence of the old center tends to zero rapidly once
                // displacement exceeds a fraction of a millimeter.
                let radius = if k == 2 { 1.4 } else { 0.75 };
                let retained = (-elapsed / 0.019).exp() / (1. + (delta / radius).powi(4));
                let smoothed = center + delta * retained;
                let spread = pair.right_mm[k] - pair.left_mm[k];
                let change = old.right_mm[k] - old.left_mm[k] - spread;
                let baseline =
                    spread + change * (-elapsed / 0.045).exp() / (1. + (change / 5.).powi(4));
                pair.left_mm[k] = smoothed - baseline * 0.5;
                pair.right_mm[k] = smoothed + baseline * 0.5;
            }
        }
        self.previous = Some((now, pair));
        pair
    }
}
