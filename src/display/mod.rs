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
pub use live::{LivePanel, Viewer};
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
        let expansion = 1. + 7e-6 * (temperature_c - p.reference_temperature);
        let origin = p.offset_average - 0.5 * p.lens_count as f32;
        let optics = Optics([
            [head[0], head[1], head[2], p.distance],
            [p.pitch[0], p.pitch[1], p.squared_index, 1. / p.slant],
            [1. / (p.nx * expansion), origin / p.nx, 0.12 / p.nx, 0.],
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

/// Three padded vectors, shared by the CPU reference and GPU compositors.
#[derive(Clone, Copy, Debug)]
pub struct Optics([[f32; 4]; 3]);

impl Optics {
    /// Head xyz and lens separation, pitches and squared index and reciprocal slant,
    /// then spatial frequency, phase origin in cycles, edge half-width and padding.
    pub fn uniforms(&self) -> [[f32; 4]; 3] {
        self.0
    }

    /// Reference left-eye fractions for RGB at a physical 4K pixel, top left origin.
    /// Outside the portrait aperture the compositor emits opaque black.
    pub fn weights(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        if !(LEFT..LEFT + PORTRAIT[0]).contains(&x) || y >= OUTPUT[1] {
            return None;
        }
        let [
            [hx, hy, hz, gap],
            [px, py, n2, slope],
            [frequency, origin, edge, _],
        ] = self.0;
        let row = y as f32 + 0.5 - OUTPUT[1] as f32 * 0.5;
        let dy = row * py + hy;
        Some([1., 0., -1.].map(|channel| {
            let slot = (x as f32 + 0.5 - OUTPUT[0] as f32 * 0.5) * 3. + channel;
            let dx = slot * px - hx;
            let bend = gap / (n2 * hz * hz + (n2 - 1.) * (dx * dx + dy * dy)).sqrt();
            let lattice = slot - row * slope - bend * (dx / px - dy * slope / py);
            let cycle = lattice * frequency - origin;
            let d = (cycle - cycle.round()).abs();
            (0.5 + (0.25 - d) / (2. * edge)).clamp(0., 1.)
        }))
    }
}
