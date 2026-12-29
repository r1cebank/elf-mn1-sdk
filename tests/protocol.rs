use elf_mn1_sdk::{
    calibration::{CALIBRATION_SIZE, Calibration, CalibrationLabels, InterleaveParameters},
    device::{Link, PanelDimensions, ReceiveCapture, Transport},
    protocol::{Decoder, EyePose, Frame, Notification},
};
use std::{
    collections::VecDeque,
    io,
    time::{Duration, Instant},
};

struct ScriptedTransport {
    exchanges: VecDeque<(Vec<u8>, Vec<u8>)>,
    incoming: VecDeque<u8>,
}

impl ScriptedTransport {
    fn new(exchanges: impl IntoIterator<Item = (Vec<u8>, Vec<u8>)>) -> Self {
        Self {
            exchanges: exchanges.into_iter().collect(),
            incoming: VecDeque::new(),
        }
    }
}

impl Transport for ScriptedTransport {
    fn read(&mut self, buf: &mut [u8], _: Instant) -> io::Result<usize> {
        let count = buf.len().min(self.incoming.len()).min(5);
        if count == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        for (slot, byte) in buf.iter_mut().zip(self.incoming.drain(..count)) {
            *slot = byte;
        }
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8], _: Instant) -> io::Result<()> {
        let (expected, reply) = self.exchanges.pop_front().expect("unexpected write");
        assert_eq!(bytes, expected);
        self.incoming.extend(reply);
        Ok(())
    }
}

fn wire(hex: &str) -> Vec<u8> {
    hex.split_whitespace()
        .map(|word| u8::from_str_radix(word, 16).unwrap())
        .collect()
}

fn reply(item: u8, payload: &[u8]) -> Vec<u8> {
    Frame {
        group: 1,
        item,
        action: 0x41,
        payload: payload.to_vec(),
    }
    .encode()
    .unwrap()
}

#[test]
fn requests_match_disassembly_and_ignore_other_items() {
    let mut name = b"ELF-MN1".to_vec();
    name.resize(13, 0);
    let mut mixed_reply = reply(0x3d, &[255; 128]);
    mixed_reply.extend(reply(4, &name));
    let mut dimensions = 1080u32.to_le_bytes().to_vec();
    dimensions.extend(2160u32.to_le_bytes());
    dimensions.extend([0xaa, 0x55]);

    let backend = ScriptedTransport::new([
        (wire("59 07 01 00 04 00 01 ff 0c"), mixed_reply),
        (wire("59 07 01 00 2d 00 01 ff 35"), reply(0x2d, &dimensions)),
        (
            wire("59 07 01 00 09 00 01 ff 11"),
            reply(9, &[0, 0x19, 0xff]),
        ),
        (wire("59 07 01 00 40 00 01 ff 48"), reply(0x40, &[0])),
    ]);
    let mut link = Link::new(backend);
    assert_eq!(link.product_name().unwrap(), "ELF-MN1");
    assert_eq!(
        link.dimensions().unwrap(),
        PanelDimensions {
            width: 1080,
            height: 2160,
            tail: [0xaa, 0x55]
        }
    );
    assert_eq!(link.temperature().unwrap(), 25.5);
    assert_eq!(link.panel_mode().unwrap(), 0);
    assert!(link.into_transport().exchanges.is_empty());
}

#[test]
fn reads_verified_identity_and_device_status_commands() {
    let mut wrong_group = Frame {
        group: 2,
        item: 0x3b,
        action: 0x41,
        payload: vec![1],
    }
    .encode()
    .unwrap();
    wrong_group.extend(reply(0x3b, &[0]));
    let requests = [
        (
            wire("59 07 01 00 01 00 01 ff 09"),
            reply(1, &[0x87, 0xd6, 0x12]),
        ),
        (wire("59 07 01 00 02 00 01 ff 0a"), reply(2, &[0])),
        (wire("59 07 01 00 03 00 01 ff 0b"), reply(3, b"01.02.00\0")),
        (wire("59 07 01 00 0a 00 01 ff 12"), reply(0x0a, b"1234567")),
        (wire("59 07 01 00 0f 00 01 ff 17"), reply(0x0f, &[30])),
        (wire("59 07 01 00 1b 00 01 ff 23"), reply(0x1b, &[26])),
        (wire("59 07 01 00 30 00 01 ff 38"), reply(0x30, &[1])),
        (wire("59 07 01 00 3b 00 01 ff 43"), wrong_group),
    ];
    let mut link = Link::new(ScriptedTransport::new(requests));
    assert_eq!(link.serial_number().unwrap(), 1_234_567);
    assert_eq!(link.region_code().unwrap(), 0);
    assert_eq!(link.firmware_version().unwrap(), "01.02.00");
    assert_eq!(link.board_id().unwrap(), *b"1234567");
    assert_eq!(link.brightness().unwrap(), 30);
    assert_eq!(link.audio_volume().unwrap(), 26);
    assert_eq!(link.tracking_status().unwrap(), 1);
    assert_eq!(link.boot_mode_raw().unwrap(), 0);
    assert!(link.into_transport().exchanges.is_empty());
}

#[test]
fn reads_alternate_logging_reply_with_exact_header_and_checksum() {
    let mut payload = [0; 28];
    payload[..3].copy_from_slice(&[3, 0, 0x23]);
    let mut unrelated = reply(0x18, &payload);
    unrelated[0] = 0x5a;
    let mut good = wire("5a 22 01 01 17 41 1c");
    good.extend(payload);
    good.push(0xbe);
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;

    let mut decoder = Decoder::default();
    decoder.push(&unrelated);
    assert!(decoder.next_frame().is_none());
    let input = [unrelated, bad, good].concat();
    let transport = ScriptedTransport::new([(wire("5a 07 01 00 17 00 01 ff 1f"), input)]);
    let mut link = Link::new(transport);
    assert_eq!(link.logging_data().unwrap(), payload);
    assert!(link.into_transport().exchanges.is_empty());
}

#[test]
fn panel_levels_wait_for_readback_without_repeating_writes() {
    let mut panel = Link::new(ScriptedTransport::new([
        (wire("59 07 01 00 0f 01 01 1d 36"), reply(0x0f, &[0xff])),
        (wire("59 07 01 00 0f 00 01 ff 17"), reply(0x0f, &[30])),
        (wire("59 07 01 00 0f 00 01 ff 17"), reply(0x0f, &[29])),
        (wire("59 07 01 00 1b 01 01 1a 3f"), reply(0x1b, &[0xff])),
        (wire("59 07 01 00 1b 00 01 ff 23"), reply(0x1b, &[25])),
        (wire("59 07 01 00 1b 00 01 ff 23"), reply(0x1b, &[26])),
    ]));
    assert_eq!(
        panel.set_brightness(31).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        panel.set_audio_volume(255).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    panel.set_brightness(29).unwrap();
    panel.set_audio_volume(26).unwrap();
    assert!(panel.into_transport().exchanges.is_empty());
}

#[test]
fn distinguishes_startup_text_volume_and_eye_frames() {
    let mut startup_bytes = vec![0; 32];
    startup_bytes[9..19].copy_from_slice(b"Long range");
    let startup = Frame {
        group: 2,
        item: 0x3a,
        action: 1,
        payload: startup_bytes,
    }
    .encode()
    .unwrap();
    let volume = Frame {
        group: 2,
        item: 0x3f,
        action: 1,
        payload: vec![0x42, 19],
    };
    let eyes = Frame {
        group: 2,
        item: 0x3a,
        action: 1,
        payload: vec![0; 32],
    };
    let mut transport = ScriptedTransport::new([]);
    transport.incoming.extend(&startup);
    transport.incoming.extend(volume.encode().unwrap());
    transport.incoming.extend(startup);
    transport.incoming.extend(eyes.encode().unwrap());
    let mut link = Link::new(transport);
    let deadline = Instant::now() + Duration::from_secs(1);
    assert!(matches!(
        link.notification(deadline).unwrap(),
        Notification::CameraStartup(_)
    ));
    assert_eq!(
        link.notification(deadline).unwrap(),
        Notification::AudioVolume {
            raw_first: 0x42,
            level: 19
        }
    );
    assert_eq!(link.eye_pose(deadline).unwrap().frame, 0);
}

#[test]
fn application_video_command_matches_the_recovered_wire_bytes() {
    let backend = ScriptedTransport::new([(wire("59 07 01 00 40 01 01 00 4a"), reply(0x40, &[0]))]);
    let mut link = Link::new(backend);
    link.show_application_video().unwrap();
    assert!(link.into_transport().exchanges.is_empty());
}

#[test]
fn reassembles_calibration_pages_in_request_order() {
    let requests = [
        "59 08 01 00 3d 00 02 00 00 48",
        "59 08 01 00 3d 00 02 00 80 c8",
        "59 08 01 00 3d 00 02 01 00 49",
        "59 08 01 00 3d 00 02 01 80 c9",
        "59 08 01 00 3d 00 02 02 00 4a",
    ];
    let backend = ScriptedTransport::new(
        requests
            .into_iter()
            .enumerate()
            .map(|(i, tx)| (wire(tx), reply(0x3d, &[i as u8; 128]))),
    );
    let raw = Link::new(backend).calibration().unwrap();
    for (i, page) in raw.as_chunks::<128>().0.iter().enumerate() {
        assert_eq!(page, &[i as u8; 128]);
    }
}

#[test]
fn decoder_recovers_from_corruption_across_reads() {
    let frame = Frame {
        group: 0,
        item: 4,
        action: 0x41,
        payload: vec![0, 1, 2],
    };
    let good = frame.encode().unwrap();
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;
    let mut decoder = Decoder::default();
    decoder.push(&[0x11, 0x59, 0x20, 0x99]);
    decoder.push(&bad);
    decoder.push(&good[..6]);
    assert!(decoder.next_frame().is_none());
    decoder.push(&good[6..]);
    assert_eq!(decoder.next_frame(), Some(frame));
    assert!(decoder.next_frame().is_none());
}

#[test]
fn receive_capture_keeps_bytes_the_decoder_discarded() {
    let mut name = [0; 13];
    name[..7].copy_from_slice(b"ELF-MN1");
    let valid = reply(4, &name);
    let mut invalid = valid.clone();
    *invalid.last_mut().unwrap() ^= 1;
    let received = [
        &[0x00, 0x23][..],
        &invalid,
        &reply(0x40, &[0]),
        &valid,
        // The last read ends mid-frame.
        &valid[..2],
    ]
    .concat();
    let backend = ScriptedTransport::new([(wire("59 07 01 00 04 00 01 ff 0c"), received.clone())]);
    let mut capture = Vec::new();
    let port = ReceiveCapture::new(backend, Some(&mut capture));
    assert_eq!(Link::new(port).product_name().unwrap(), "ELF-MN1");
    assert_eq!(capture, received);
}

#[test]
fn parses_pose_and_tracking_commands() {
    let mut control = Link::new(ScriptedTransport::new([
        (wire("59 07 01 00 20 01 01 ff 29"), reply(0x20, &[0xff])),
        (wire("59 07 01 00 2f 01 01 ff 38"), reply(0x2f, &[0xff])),
    ]));
    control.start_tracking().unwrap();
    // Synthetic signed sensor coordinates in sixteenths of a millimeter.
    let payload = [160i32, -512, 8000, -164, 512, 7999, 42, 1000]
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect();
    let notification = Frame {
        group: 2,
        item: 0x3a,
        action: 1,
        payload,
    }
    .encode()
    .unwrap();
    let mut backend = ScriptedTransport::new([]);
    backend.incoming.extend(&notification);
    let mut capture = Vec::new();
    let port = ReceiveCapture::new(backend, Some(&mut capture));
    let pose = Link::new(port)
        .eye_pose(Instant::now() + Duration::from_secs(1))
        .unwrap();
    assert_eq!(
        pose,
        EyePose {
            left: [-10.25, 32., 499.9375],
            right: [10., -32., 500.],
            frame: 42,
            device_time_raw: 1000
        }
    );
    assert_eq!(capture, notification);
    control.stop_tracking().unwrap();
}

#[test]
fn calibration_labels_handle_padding_and_missing_fields() {
    let mut bytes = [0xff; CALIBRATION_SIZE];
    assert_eq!(CalibrationLabels::from_bytes(&bytes).board_id, None);
    bytes[..11].copy_from_slice(b"2026/11/24\0");
    bytes[0x11..0x1a].copy_from_slice(b"13:07:30\0");
    bytes[0x188..0x190].copy_from_slice(b"1234567\0");
    let labels = CalibrationLabels::from_bytes(&bytes);
    assert_eq!(labels.date, Some("2026/11/24"));
    assert_eq!(labels.time, Some("13:07:30"));
    assert_eq!(labels.board_id, Some("1234567"));
}

#[test]
fn converts_unaligned_calibration_fields_to_the_shader_layout() {
    let mut bytes = [0; CALIBRATION_SIZE];
    assert!(Calibration::parse(&bytes).is_err());
    for (offset, value) in [
        (0x80, 1.5f32),
        (0x84, 0.2),
        (0x88, 4.0),
        (0x8c, 25.0),
        (0x91, 1.6),
        (0x95, 0.3),
        (0x99, 5.0),
        (0x9d, 29.0),
        (0x199, 75.0),
        (0x19d, 78.0),
    ] {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[0x180..0x184].copy_from_slice(&24i32.to_le_bytes());
    bytes[0x1b1..0x1b9].copy_from_slice(&0.35f64.to_le_bytes());
    bytes[0x1c1..0x1c9].copy_from_slice(&1.5f64.to_le_bytes());
    bytes[0x200..0x204].fill(255);
    let calibration = Calibration::parse(&bytes).unwrap();
    let uniforms = calibration
        .interleave_parameters(true, [0.0, 0.0, 500.0], 26.0)
        .unwrap();
    assert_eq!(uniforms.pitch, [0.075, 0.078]);
    assert_eq!(uniforms.nx, 1.6);
    assert_eq!(uniforms.reference_temperature, 25.0);
    assert_eq!(uniforms.squared_index, 2.25);
    assert_eq!(uniforms.vertical_map, [0.0; 10]);
    assert!(
        calibration
            .interleave_parameters(false, [f32::NAN, 0.0, 500.0], 26.0)
            .is_err()
    );
    assert_eq!(std::mem::offset_of!(InterleaveParameters, vertical_map), 80);
}

fn synthetic_calibration() -> Calibration {
    let mut bytes = [0u8; CALIBRATION_SIZE];
    bytes[0x80..0x84].copy_from_slice(&1.0f32.to_le_bytes());
    let matrix = [
        -1f32, 0., 0., 2., 0., -1., 0., 7., 0., 0., 1., 3., 0., 0., 0., 1.,
    ];
    for (chunk, v) in bytes[0x100..0x140]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(matrix)
    {
        chunk.copy_from_slice(&v.to_le_bytes());
    }
    Calibration::parse(&bytes).unwrap()
}

#[test]
fn maps_eyes_with_windows_sensor_axes() {
    let calibration = synthetic_calibration();
    assert_eq!(
        calibration.map_sensor_eye_mm([10., -32., 500.]),
        Some([34., 17., 503.])
    );
    assert_eq!(calibration.map_sensor_eye_mm([0.0; 3]), None);
    assert_eq!(calibration.map_sensor_eye_mm([f32::NAN, 1., 2.]), None);
}

fn camera_startup(status: u8) -> Vec<(Vec<u8>, Vec<u8>)> {
    vec![
        (
            Frame::request(4, 0, &[0xff]).unwrap(),
            reply(4, b"ELF-MN1\0\0\0\0\0\0"),
        ),
        (
            Frame::request(0x30, 0, &[0xff]).unwrap(),
            reply(0x30, &[status]),
        ),
    ]
}

#[test]
fn session_leaves_an_existing_camera_alone() {
    let mut link = Link::new(ScriptedTransport::new(camera_startup(1)));
    let error = elf_mn1_sdk::TrackingSession::start(&mut link)
        .err()
        .unwrap();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(link.into_transport().exchanges.is_empty());
}

#[test]
fn session_takes_over_a_camera_left_running() {
    let command = |item| {
        (
            Frame::request(item, 1, &[0xff]).unwrap(),
            reply(item, &[0xff]),
        )
    };
    for stops in [true, false] {
        let mut requests = camera_startup(1);
        requests.push(command(0x2f));
        requests.extend(camera_startup(u8::from(!stops)));
        if stops {
            requests.extend([command(0x20), command(0x2f)]);
        }
        let mut control = Link::new(ScriptedTransport::new(requests));
        match elf_mn1_sdk::TrackingSession::take_over(&mut control) {
            Ok(session) => {
                assert!(stops);
                session.stop().unwrap();
            }
            Err(error) => {
                assert!(!stops);
                assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            }
        }
        assert!(control.into_transport().exchanges.is_empty());
    }
}

#[test]
fn session_rejects_bad_ack_and_attempts_cleanup() {
    let mut requests = camera_startup(0);
    requests.push((Frame::request(0x20, 1, &[0xff]).unwrap(), reply(0x20, &[])));
    requests.push((
        Frame::request(0x2f, 1, &[0xff]).unwrap(),
        reply(0x2f, &[0xff]),
    ));
    let mut control = Link::new(ScriptedTransport::new(requests));
    assert_eq!(
        elf_mn1_sdk::TrackingSession::start(&mut control)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::InvalidData
    );
    assert!(control.into_transport().exchanges.is_empty());
}

#[test]
fn session_maps_valid_poses_and_stops_exactly_once() {
    for explicit in [true, false] {
        let mut requests = camera_startup(0);
        for item in [0x20, 0x2f] {
            requests.push((
                Frame::request(item, 1, &[0xff]).unwrap(),
                reply(item, &[0xff]),
            ));
        }
        let mut control = Link::new(ScriptedTransport::new(requests));
        let mut events = ScriptedTransport::new([]);
        for values in [[0i32; 8], [160, -512, 8000, -160, 512, 8000, 42, 1000]] {
            events.incoming.extend(
                Frame {
                    group: 2,
                    item: 0x3a,
                    action: 1,
                    payload: values.into_iter().flat_map(i32::to_le_bytes).collect(),
                }
                .encode()
                .unwrap(),
            );
        }
        let mut session = elf_mn1_sdk::TrackingSession::start(&mut control).unwrap();
        let pose = session
            .next_pose(
                &mut Link::new(events),
                &synthetic_calibration(),
                Instant::now() + Duration::from_secs(1),
            )
            .unwrap();
        assert_eq!(pose.left_mm, [-30., -3., 503.]);
        assert_eq!(pose.right_mm, [34., 17., 503.]);
        assert_eq!(session.samples_received(), 2);
        if explicit {
            session.stop().unwrap();
        } else {
            drop(session);
        }
        assert!(control.into_transport().exchanges.is_empty());
    }
}

#[test]
fn rejects_bad_lengths_and_excess_payloads() {
    let bad =
        ScriptedTransport::new([(Frame::request(0x0f, 0, &[0xff]).unwrap(), reply(0x0f, &[]))]);
    assert_eq!(
        Link::new(bad).brightness().unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(
        Frame::request(1, 0, &[0; 250]).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}
