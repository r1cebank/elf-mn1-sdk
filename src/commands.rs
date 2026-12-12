//! Offline inventory of all recovered group-zero requests.
//!
//! `COMMANDS` includes related-model and unconfirmed forms. Reading the table
//! never sends USB traffic. A known host encoder does not guarantee that a
//! particular firmware implements the command. Use [`crate::Link`] for I/O.
//!
//! ```
//! use elf_mn1_sdk::commands::{lookup, Evidence};
//! let logo = lookup(0x29, 0x00).unwrap();
//! assert_eq!(logo.evidence, Evidence::Silent);
//! assert_eq!(lookup(0x17, 0).unwrap().reply_len, Some(28));
//! assert!(lookup(0x3a, 1).is_none()); // An event, not a request.
//! ```

/// Observation on one ELF-MN1 with firmware 01.02.00.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// A successful reply to a read or acknowledgement of a write.
    Replied,
    /// No reply to the tested selectors. Other firmware may behave differently.
    Silent,
    /// A host implementation was found. No confirmed device response in the survey.
    HostOnly,
}

/// Host binaries containing a request builder for this item and action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Windows runtime and OpenXR server.
    Windows,
    /// iOS SDK.
    Ios,
    /// Both Windows and iOS.
    Both,
}

/// Descriptive metadata for one item/action pair, including untested writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// USB item byte, independent of action.
    pub item: u8,
    /// 0 for read, 1 for write.
    pub action: u8,
    /// Operation or an explicit unknown label. Co denotes a related model path.
    pub name: &'static str,
    /// Request payload size in bytes.
    pub request_len: usize,
    /// Wire arguments. Hex byte literals and decimal ranges follow the guide.
    pub arguments: &'static str,
    /// Successful payload length observed on the test firmware, if available.
    pub reply_len: Option<usize>,
    /// Where the request encoder was found.
    pub source: Source,
    /// What the physical unit did during the command survey.
    pub evidence: Evidence,
}

/// Look up a request. The two event types are described in [`crate::Notification`].
pub fn lookup(item: u8, action: u8) -> Option<&'static Command> {
    COMMANDS
        .iter()
        .find(|c| (c.item, c.action) == (item, action))
}

// One definition feeds both the Rust API and the rustdoc command table.
macro_rules! catalog {
    ($(($item:literal, $action:literal, $name:literal, $len:literal, $args:literal, $reply:literal, $source:ident, $evidence:ident)),+ $(,)?) => {
        #[doc = "All request forms, sorted by item and action. Action 0 reads and 1 writes. Argument ranges are decimal. A zero in the reply column means no measured reply length.\n\n"]
        #[doc = "| Item | Action | Operation | Request bytes | Arguments | Reply bytes | Source | Evidence |\n|---|---|---|---|---|---|---|---|"]
        $(#[doc = concat!("| ",stringify!($item)," | ",stringify!($action)," | ",$name," | ",stringify!($len)," | ",$args," | ",stringify!($reply)," | ",stringify!($source)," | ",stringify!($evidence)," |")])+
        pub const COMMANDS: &[Command] = &[
            $(Command {
                item: $item, action: $action, name: $name, request_len: $len, arguments:$args,
                reply_len: if $reply == 0 { None } else { Some($reply) },
                source: Source::$source, evidence: Evidence::$evidence,
            }),+
        ];
    };
}

catalog! {
    (0x01, 0, "Serial number", 1, "0xff", 3, Both, Replied),
    (0x02, 0, "Region", 1, "0xff", 1, Both, Replied),
    (0x03, 0, "Firmware version", 1, "0xff", 9, Both, Replied),
    (0x04, 0, "Product name", 1, "0xff", 13, Both, Replied),
    (0x09, 0, "Panel temperature", 1, "0x00 or 0xff", 3, Both, Replied),
    (0x0a, 0, "Board ID", 1, "0xff", 7, Both, Replied),
    (0x0b, 0, "Co video range", 1, "0xff", 0, Windows, Silent),
    (0x0b, 1, "Co video range", 1, "Mode 0–2", 0, Windows, HostOnly),
    (0x0c, 0, "Co RGB gain", 1, "RGB channel 0–2", 0, Windows, Silent),
    (0x0c, 1, "Co RGB gain", 2, "RGB channel 0–2, gain 0–40", 0, Windows, HostOnly),
    (0x0d, 0, "Co RGB bias", 1, "RGB channel 0–2", 0, Windows, Silent),
    (0x0d, 1, "Co RGB bias", 2, "RGB channel 0–2, bias −20…20 plus 20", 0, Windows, HostOnly),
    (0x0e, 0, "Co black level", 1, "0xff", 0, Windows, Silent),
    (0x0e, 1, "Co black level", 1, "Level −15…15 plus 15", 0, Windows, HostOnly),
    (0x0f, 0, "Brightness", 1, "0xff", 1, Both, Replied),
    (0x0f, 1, "Brightness", 1, "Level 0–30", 1, Both, Replied),
    (0x10, 0, "Unknown binary control", 1, "0xff", 0, Windows, Silent),
    (0x10, 1, "Unknown binary control", 1, "0 or 1", 0, Windows, HostOnly),
    (0x11, 0, "Unknown level", 1, "0xff", 0, Windows, Silent),
    (0x11, 1, "Unknown level", 1, "Level 0–30", 0, Windows, HostOnly),
    (0x12, 0, "Co user gamma", 1, "0xff", 0, Windows, Silent),
    (0x12, 1, "Co user gamma", 1, "Step −3…3 plus 3", 0, Windows, HostOnly),
    (0x13, 0, "Co color level", 1, "0xff", 0, Windows, Silent),
    (0x13, 1, "Co color level", 1, "Level 0–30", 0, Windows, HostOnly),
    (0x14, 0, "Co sharpness", 1, "0xff", 0, Windows, Silent),
    (0x14, 1, "Co sharpness", 1, "Mode 0–3", 0, Windows, HostOnly),
    (0x15, 0, "Co Reality Creation", 1, "0xff", 0, Windows, Silent),
    (0x15, 1, "Co Reality Creation", 1, "Level 0–3", 0, Windows, HostOnly),
    (0x16, 0, "Unknown binary control", 1, "0xff", 0, Windows, Silent),
    (0x16, 1, "Unknown binary control", 1, "0 or 1", 0, Windows, HostOnly),
    (0x17, 0, "Logging data", 1, "0xff, sync 0x59 or 0x5a", 28, Both, Replied),
    (0x17, 1, "Co color space", 1, "Mode 0–4", 0, Windows, HostOnly),
    (0x18, 0, "Co colorimetry", 1, "0xff", 0, Windows, Silent),
    (0x18, 1, "Co colorimetry", 1, "Mode 0–3", 0, Windows, HostOnly),
    (0x19, 0, "Co HDR", 1, "0xff", 0, Windows, Silent),
    (0x19, 1, "Co HDR", 1, "Mode 0–2", 0, Windows, HostOnly),
    (0x1b, 0, "Audio volume", 1, "0xff", 1, Both, Replied),
    (0x1b, 1, "Audio volume", 1, "Level 0–30", 1, Both, Replied),
    (0x1d, 0, "Co stereo mode", 1, "0xff", 0, Windows, Silent),
    (0x1d, 1, "Co stereo mode", 1, "Mode 0–2", 0, Windows, HostOnly),
    (0x1e, 0, "Unknown binary control", 1, "0xff", 0, Windows, Silent),
    (0x1e, 1, "Unknown binary control", 1, "0 or 1", 0, Windows, HostOnly),
    (0x20, 1, "Start tracking", 1, "0xff", 1, Both, Replied),
    (0x21, 0, "Co auto-exposure", 1, "0xff", 0, Windows, Silent),
    (0x21, 1, "Co auto-exposure", 1, "Mode 0–2", 0, Windows, HostOnly),
    (0x22, 0, "Co camera gain", 1, "0xff", 0, Windows, Silent),
    (0x22, 1, "Co camera gain", 1, "Level 0–31", 0, Windows, HostOnly),
    (0x23, 0, "Co crosstalk enable", 1, "0xff", 0, Windows, Silent),
    (0x23, 1, "Co crosstalk enable", 1, "0 or 1", 0, Windows, HostOnly),
    (0x24, 0, "Co crosstalk subtype", 1, "0xff", 0, Windows, Silent),
    (0x24, 1, "Co crosstalk subtype", 1, "Subtype 0–2 when 0x23 enabled", 0, Windows, HostOnly),
    (0x25, 0, "Co face detection", 1, "0xff", 0, Windows, Silent),
    (0x25, 1, "Co face detection", 1, "Mode 0–1", 0, Windows, HostOnly),
    (0x29, 0, "Display logo", 1, "0xff", 0, Windows, Silent),
    (0x29, 1, "Display logo", 1, "0 or 1", 0, Windows, HostOnly),
    (0x2a, 1, "Picture quality reset", 1, "0xff, resets picture settings", 0, Both, HostOnly),
    (0x2b, 1, "Factory reset", 1, "0xff, destructive reset", 0, Both, HostOnly),
    (0x2c, 0, "Unknown seven-byte text field", 1, "0xff", 0, Windows, Silent),
    (0x2d, 0, "Display dimensions", 1, "0xff", 10, Ios, Replied),
    (0x2f, 1, "Stop tracking", 1, "0xff", 1, Both, Replied),
    (0x30, 0, "Tracking status and keepalive", 1, "0xff", 1, Both, Replied),
    (0x31, 0, "Co function-key assignment", 1, "0xff", 0, Windows, Silent),
    (0x31, 1, "Co function-key assignment", 1, "Assignment 0–3", 0, Windows, HostOnly),
    (0x32, 1, "Co tracking restart", 1, "0xff", 0, Windows, HostOnly),
    (0x35, 0, "Co user IPD adjustment", 1, "Selector 0x00 in Co caller", 0, Windows, Silent),
    (0x35, 1, "Co user IPD adjustment", 2, "Selector, adjustment −10…10 plus 10", 0, Windows, HostOnly),
    (0x36, 0, "Co sensor range", 1, "0xff", 0, Windows, Silent),
    (0x36, 1, "Co sensor range", 1, "Mode 0–2", 0, Windows, HostOnly),
    (0x38, 0, "Co transfer function (EOTF)", 1, "0xff", 0, Windows, Silent),
    (0x38, 1, "Co transfer function (EOTF)", 1, "Mode 1–7", 0, Windows, HostOnly),
    (0x3b, 0, "Boot mode", 1, "0xff", 1, Ios, Replied),
    (0x3b, 1, "Boot mode", 1, "Boolean 0 or 1, changes boot state", 0, Ios, HostOnly),
    (0x3d, 0, "Calibration page", 2, "Offset u16 LE in Windows. See page aliases", 128, Both, Replied),
    (0x3e, 1, "iOS launch app name", 246, "Up to 246 UTF-8 bytes, padded with zeros", 0, Ios, HostOnly),
    (0x40, 0, "Panel source selection", 1, "0xff", 1, Both, Replied),
    (0x40, 1, "Panel source selection", 1, "Windows 0–1. SDK selects 0 only", 0, Both, HostOnly),
}
