use std::io;

/// Size of the five concatenated calibration pages, in bytes.
pub const CALIBRATION_SIZE: usize = 640;

/// Optional ASCII labels in the captured calibration layout.
/// The date and time have no verified time zone or event assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalibrationLabels<'a> {
    /// Date text when present.
    pub date: Option<&'a str>,
    /// Time text when present.
    pub time: Option<&'a str>,
    /// Board label when present. Treat it as a device identifier.
    pub board_id: Option<&'a str>,
}

impl<'a> CalibrationLabels<'a> {
    /// Read labels without requiring a usable optical calibration.
    pub fn from_bytes(bytes: &'a [u8; CALIBRATION_SIZE]) -> Self {
        let text = |offset: usize| {
            let field = &bytes[offset..offset + 16];
            let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
            let value = &field[..end];
            if value.is_empty() || !value.iter().all(u8::is_ascii_graphic) {
                return None;
            }
            std::str::from_utf8(value).ok()
        };
        Self {
            date: text(0),
            time: text(0x11),
            board_id: text(0x188),
        }
    }
}

#[derive(Clone, Copy, Debug)]
/// Optical coefficients for one resolution profile.
pub struct DisplayCalibration {
    /// Horizontal optical period coefficient.
    pub nx: f32,
    /// Lenticular slant coefficient.
    pub slant: f32,
    /// Mean phase offset.
    pub offset_average: f32,
    /// Temperature at the calibration reference point.
    pub reference_temperature: f32,
}

#[derive(Clone, Debug)]
/// Factory optics and sensor calibration for one physical display.
pub struct Calibration {
    /// Full-resolution coefficients.
    pub full: DisplayCalibration,
    /// Half-resolution coefficients.
    pub half: DisplayCalibration,
    /// Lens count field used by the compositor.
    pub lens_count: i32,
    /// Raw display tilt setting.
    pub display_tilt: f32,
    /// Pitch pair in millimeters after conversion from the stored values.
    pub pitch: [f32; 2],
    /// Portrait panel width and height in millimeters.
    pub panel_size: [f32; 2],
    /// Five raw lens coefficients. Indices 1 and 3 provide distance and refractive index.
    pub lenticular: [f64; 5],
    /// Vertical correction table, zeroed when the page starts with the erased marker.
    pub vertical_map: [f32; 10],
    /// Little-endian row-major 4×4 affine transform, stored as 16 floats.
    pub pose_mapping: [u8; 64],
}

impl Calibration {
    /// Parse a complete block. Reject missing pages or the fallback marker. Optical checks run when preparing parameters.
    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != CALIBRATION_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected five 128-byte calibration pages",
            ));
        }
        if bytes[0x80..0x84] == [0; 4] || bytes[0x80..0x84] == [255; 4] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "device calibration contains a fallback sentinel",
            ));
        }
        let word = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        let float = |offset| f32::from_bits(word(offset));
        let display = |offset| DisplayCalibration {
            nx: float(offset),
            slant: float(offset + 4),
            offset_average: float(offset + 8),
            reference_temperature: float(offset + 12),
        };
        let double = |offset| f64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
        let vertical_map = if word(0x200) == u32::MAX {
            [0.0; 10]
        } else {
            std::array::from_fn(|i| float(0x200 + i * 4))
        };
        Ok(Self {
            full: display(0x80),
            half: display(0x91),
            lens_count: word(0x180) as i32,
            display_tilt: float(0x184),
            pitch: [float(0x199) / 1000.0, float(0x19d) / 1000.0],
            panel_size: [float(0x1a1), float(0x1a5)],
            lenticular: std::array::from_fn(|i| double(0x1a9 + i * 8)),
            vertical_map,
            pose_mapping: bytes[0x100..0x140].try_into().unwrap(),
        })
    }

    /// Apply the sensor-to-display calibration used by the Windows ELF-MN1 device node.
    pub fn map_sensor_eye_mm(&self, [x, y, z]: [f32; 3]) -> Option<[f32; 3]> {
        if [x, y, z] == [0.0; 3]
            || !(-1000.0..=1000.0).contains(&x)
            || !(-1000.0..=1000.0).contains(&y)
            || !(0.0..=2000.0).contains(&z)
        {
            return None;
        }
        let scalar = |i: usize| {
            let start = i * 4;
            f32::from_le_bytes(self.pose_mapping[start..start + 4].try_into().unwrap())
        };
        let input = [y, -x, z, 1.0];
        let output: [f32; 4] = std::array::from_fn(|row| {
            input
                .iter()
                .enumerate()
                .map(|(column, value)| scalar(row * 4 + column) * value)
                .sum()
        });
        let [x, y, z, w] = output;
        // This helper supports the affine calibration captured from the ELF-MN1.
        (w == 1.0 && z > 0.0 && [x, y, z].into_iter().all(f32::is_finite)).then_some([x, y, z])
    }

    /// Prepare the interleaving parameters for a head position expressed
    /// in the panel's coordinate system. Native code sets width and height from the drawable.
    pub fn interleave_parameters(
        &self,
        half: bool,
        head_mm: [f32; 3],
        temperature: f32,
    ) -> io::Result<InterleaveParameters> {
        let display = if half { self.half } else { self.full };
        let distance = self.lenticular[1] as f32;
        let refractive_index = self.lenticular[3] as f32;
        let required = [
            display.nx,
            display.slant,
            display.offset_average,
            self.full.reference_temperature,
            self.pitch[0],
            self.pitch[1],
            distance,
            refractive_index,
            temperature,
        ];
        if self.lens_count <= 0
            || display.nx <= 0.0
            || display.slant == 0.0
            || self.pitch[0] <= 0.0
            || self.pitch[1] <= 0.0
            || distance == 0.0
            || refractive_index <= 1.0
            || head_mm[2] <= 0.0
            || !required
                .into_iter()
                .chain(head_mm)
                .chain(self.vertical_map)
                .all(f32::is_finite)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "calibration or panel-space pose has unusable shader inputs",
            ));
        }
        Ok(InterleaveParameters {
            head_mm,
            slant: display.slant,
            offset_average: display.offset_average,
            nx: display.nx,
            lens_count: self.lens_count,
            distance,
            pitch: self.pitch,
            height: 0.0,
            subpixel_width: 0.0,
            squared_index: refractive_index * refractive_index,
            mode: 1,
            crosstalk_gamma: 1.0,
            crosstalk_alpha: 0.992,
            crosstalk_low: -1.0,
            crosstalk_high: 2.0,
            convert_srgb: 0,
            passthrough: 0,
            vertical_map: self.vertical_map,
            reference_temperature: self.full.reference_temperature,
            temperature,
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
/// 128-byte C layout for a host compositor. Set height and subpixel width for the actual drawable.
pub struct InterleaveParameters {
    /// Head position in panel millimeters.
    pub head_mm: [f32; 3],
    /// Lenticular slant coefficient.
    pub slant: f32,
    /// Mean phase offset.
    pub offset_average: f32,
    /// Horizontal optical period coefficient.
    pub nx: f32,
    /// Lens count parameter.
    pub lens_count: i32,
    /// Lens distance coefficient.
    pub distance: f32,
    /// Pitch pair in millimeters.
    pub pitch: [f32; 2],
    /// Drawable height in physical pixels. Initially zero.
    pub height: f32,
    /// Three times the drawable width in physical pixels. Initially zero.
    pub subpixel_width: f32,
    /// Square of the refractive index.
    pub squared_index: f32,
    /// Compositor mode, initially 1.
    pub mode: i32,
    /// Gamma parameter for crosstalk correction.
    pub crosstalk_gamma: f32,
    /// Strength parameter for crosstalk correction.
    pub crosstalk_alpha: f32,
    /// Lower correction bound.
    pub crosstalk_low: f32,
    /// Upper correction bound.
    pub crosstalk_high: f32,
    /// Nonzero requests sRGB conversion.
    pub convert_srgb: i32,
    /// Nonzero requests passthrough.
    pub passthrough: i32,
    /// Vertical correction coefficients.
    pub vertical_map: [f32; 10],
    /// Full-resolution calibration reference temperature.
    pub reference_temperature: f32,
    /// Panel temperature supplied by the caller.
    pub temperature: f32,
}

const _: () = assert!(std::mem::size_of::<InterleaveParameters>() == 128);
