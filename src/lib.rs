#![deny(missing_docs)]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

/// Decode calibration, transform sensor coordinates and prepare optics parameters.
pub mod calibration;
pub mod commands;
/// Blocking request and response API over a custom byte transport.
pub mod device;
pub mod display;
/// Frame encoding, stream decoding and notification layouts.
pub mod protocol;
#[cfg(feature = "serial")]
pub mod serial;
pub mod tracking;

pub use calibration::Calibration;
pub use device::{Link, Transport};
pub use protocol::{EyePose, Notification};
pub use tracking::{PanelPose, TrackingSession, calibrated_pose};

/// Sony USB vendor ID.
pub const USB_VID: u16 = 0x054c;
/// ELF-MN1 USB product ID.
pub const USB_PID: u16 = 0x1023;

/// Device behavior and wire reference.
#[doc = include_str!("../docs/protocol.md")]
pub mod guide {}

/// Rendering, game integration and viewer settings.
#[doc = include_str!("../docs/display.md")]
pub mod display_guide {}
