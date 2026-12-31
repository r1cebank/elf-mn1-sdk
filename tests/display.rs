use elf_mn1_sdk::{Calibration, PanelPose, calibration::DisplayCalibration, display::*};

fn fixture() -> StereoFrame {
    let profile = DisplayCalibration {
        nx: 4.8,
        slant: 2.7,
        offset_average: 12.,
        reference_temperature: 25.,
    };
    let cal = Calibration {
        full: profile,
        half: profile,
        lens_count: 24,
        display_tilt: 0.,
        pitch: [0.02, 0.06],
        panel_size: [64.8, 129.6],
        lenticular: [400., 0.45, 0.5, 1.6, 0.06],
        vertical_map: std::array::from_fn(|i| i as f32 * 0.06),
        pose_mapping: [0; 64],
    };
    StereoFrame::new(
        &cal,
        PanelPose {
            left_mm: [-25., 20., 390.],
            right_mm: [35., 21., 410.],
            frame: 8,
        },
        45.,
    )
    .unwrap()
}

#[test]
fn window_on_the_world() {
    let [l, r] = fixture().cameras;
    let ndc = |eye: Camera, p: [f32; 3]| {
        let [x, y, z] = std::array::from_fn(|i| p[i] - eye.eye_mm[i]);
        let m = eye.projection(1., 2000.).unwrap();
        [
            (x * m[0][0] + z * m[2][0]) / -z,
            (y * m[1][1] + z * m[2][1]) / -z,
            (z * m[2][2] + m[3][2]) / -z,
        ]
    };
    for c in [l, r] {
        let [x, y, _] = ndc(c, [32.4, -64.8, 0.]);
        assert!((x - 1.).abs() < 1e-5 && (y + 1.).abs() < 1e-5);
        assert!(ndc(c, [0., 0., c.eye_mm[2] - 1.])[2].abs() < 1e-6);
        assert!((ndc(c, [0., 0., c.eye_mm[2] - 2000.])[2] - 1.).abs() < 1e-6);
        assert!(c.projection(0., 100.).is_err());
    }
    let disparity = |z| ndc(l, [0., 0., z])[0] - ndc(r, [0., 0., z])[0];
    assert!(disparity(0.).abs() < 1e-6 && disparity(25.) > 0. && disparity(-25.) < 0.);
}
#[test]
fn anchor_has_no_disparity_in_scene_units() {
    for eye in fixture().cameras {
        for height in [0.5, 2.0, 120.] {
            let m = eye.view_projection(height, 0.01, 1000.).unwrap();
            assert!(m[3][0].abs() < 0.0001 && m[3][1].abs() < 0.0001);
            assert!((height * 0.5 * m[1][1] / m[3][3] - 1.).abs() < 1e-5);
        }
        assert!(eye.position(0.).is_err());
    }
    assert_eq!(PanelPose::centered(400., 64.).left_mm, [-32., 0., 400.]);
}
#[test]
fn mono_preserves_optics_and_only_changes_the_virtual_baseline() {
    let f = fixture();
    let mono = f.with_depth(0.).unwrap();
    assert_eq!(mono.cameras[0].eye_mm, [5., 20.5, 400.]);
    assert_eq!(mono.cameras[0].eye_mm, mono.cameras[1].eye_mm);
    assert_eq!(mono.optics.uniforms(), f.optics.uniforms());
    assert!(f.with_depth(f32::NAN).is_err());
    assert!(f.with_depth(1.1).is_err());
}
#[test]
fn aperture_and_color_channels() {
    let opt = fixture().optics;
    assert!(opt.weights(LEFT - 1, 0).is_none());
    assert!(opt.weights(LEFT + 1080, 0).is_none());
    assert!(opt.weights(LEFT, 2160).is_none());
    let mut counts = [0; 3];
    for x in LEFT..LEFT + 1080 {
        let w = opt.weights(x, 1080).unwrap();
        for (k, v) in w.into_iter().enumerate() {
            assert!((0.0..=1.).contains(&v));
            counts[k] += i32::from(v > 0.5);
        }
    }
    assert!(counts.into_iter().all(|n| (480..600).contains(&n)));
    assert_ne!(opt.weights(1920, 0), opt.weights(1920, 2159));
}

#[cfg(feature = "gpu")]
#[test]
fn validate_wgsl_without_a_display() {
    use wgpu::naga::{front::wgsl, valid::*};
    for source in [SHADER, include_str!("../examples/cubes/scene.wgsl")] {
        let module = wgsl::parse_str(source).unwrap();
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap();
    }
}

#[cfg(feature = "desktop")]
#[test]
#[ignore = "requires a real GPU adapter"]
fn compare_gpu_to_cpu() {
    use wgpu::*;
    let adapter =
        pollster::block_on(Instance::default().request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let format = TextureFormat::Rgba8Unorm;
    let stereo = gpu::StereoOutput::new(&device, format).unwrap();
    let [w, h] = OUTPUT;
    let target = device.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        dimension: TextureDimension::D2,
        format,
        sample_count: 1,
        mip_level_count: 1,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let read = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(w * h * 4),
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    for (guard, mono) in [(0., false), (0.045, false), (0.045, true)] {
        let mut enc = device.create_command_encoder(&Default::default());
        for (view, color) in stereo.eyes().iter().zip([Color::WHITE, Color::BLACK]) {
            let _pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(color),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        let opt = fixture().optics.with_guard(guard).unwrap();
        // Mono shows the left picture to both eyes, whatever the right one is.
        let right = if mono {
            stereo.encode_mono(&queue, &mut enc, &target, opt).unwrap();
            [1.; 3]
        } else {
            stereo.encode(&queue, &mut enc, &target, opt).unwrap();
            [0.; 3]
        };
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &read,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: None,
                },
            },
            target.size(),
        );
        queue.submit([enc.finish()]);
        read.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        let pixels = read.slice(..).get_mapped_range().unwrap();
        for y in (0..h).step_by(17) {
            for x in (0..w).step_by(7) {
                let at = ((y * w + x) * 4) as usize;
                assert_eq!(pixels[at + 3], 255);
                for (i, f) in opt.composite(x, y, [1.; 3], right).iter().enumerate() {
                    assert!(
                        (pixels[at + i] as f32 - f * 255.).abs() < 2.,
                        "pixel {x},{y}, channel {i}"
                    );
                }
            }
        }
        drop(pixels);
        read.unmap();
    }
}

#[test]
fn steady_small_noise_bypass_fast_motion_and_reset_after_loss() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let pose = PanelPose::centered(400., 64.);
    let mut f = Stabilizer::default();
    f.update(pose, now);
    let shifted = |delta: f32| {
        let mut p = pose;
        p.left_mm[0] += delta;
        p.right_mm[0] += delta;
        p
    };
    let small = f.update(shifted(0.2), now + Duration::from_millis(6));
    assert!((small.right_mm[0] - 32.).abs() < 0.09);
    let large = f.update(shifted(5.), now + Duration::from_millis(12));
    assert!((large.right_mm[0] - 37.).abs() < 0.01);
    assert_eq!(f.update(pose, now + Duration::from_millis(120)), pose);
}

#[test]
fn compensation_preserves_shared_content() {
    let o = fixture().optics;
    let rgb = [0.3, 0.5, 0.7];
    for x in LEFT..LEFT + 1080 {
        assert_eq!(o.composite(x, 500, rgb, rgb), rgb);
    }
    assert_eq!(o.composite(0, 0, rgb, rgb), [0.; 3]);
    let contrasted = o.composite(1920, 500, [0.8; 3], [0.2; 3]);
    assert!(contrasted.iter().any(|v| *v > 0.8 || *v < 0.2));
}

#[test]
fn guard_only_attenuates_differences_near_boundaries() {
    let original = fixture().optics;
    for bad in [f32::NAN, -0.01, 0.101, f32::INFINITY] {
        assert!(original.with_guard(bad).is_err());
    }
    let guarded = original.with_guard(0.045).unwrap();
    let mut attenuated = 0;
    let mut unchanged = 0;
    for x in LEFT..LEFT + 1080 {
        let equal = [0.15, 0.45, 0.75];
        assert_eq!(guarded.composite(x, 100, equal, equal), equal);
        assert_eq!(original.weights(x, 100), guarded.weights(x, 100));
        for (l, r) in [(0., 1.), (1., 0.)] {
            let before = original.composite(x, 100, [l; 3], [r; 3]);
            let after = guarded.composite(x, 100, [l; 3], [r; 3]);
            for (a, b) in before.into_iter().zip(after) {
                assert!(b >= 0. && b <= a + 1e-6);
                if a - b > 0.1 {
                    attenuated += 1;
                }
                if a == 1. && b == 1. {
                    unchanged += 1;
                }
            }
        }
    }
    assert!(attenuated > 100 && unchanged > 1500);
}

#[test]
fn viewer_profile_preserves_axis_midpoint_and_calibration() {
    let f = fixture();
    let original = f.optics.uniforms();
    let automatic = StereoSettings::default().apply(f).unwrap();
    assert_eq!(
        automatic.cameras.map(|c| c.eye_mm),
        f.cameras.map(|c| c.eye_mm)
    );
    assert_eq!(automatic.optics.uniforms(), original);
    let custom = StereoSettings {
        ipd_mm: Some(62.5),
        depth: 0.8,
        ..Default::default()
    };
    let fixed = custom.apply(f).unwrap();
    assert_eq!(fixed.optics.uniforms(), original);
    let [a, b] = fixed.cameras.map(|c| c.eye_mm);
    let expected = [60.0_f32, 1., 20.];
    let len = expected.iter().map(|x| x * x).sum::<f32>().sqrt();
    for i in 0..3 {
        assert!(((a[i] + b[i]) * 0.5 - original[0][i]).abs() < 0.001);
        assert!((b[i] - a[i] - 50. * expected[i] / len).abs() < 0.001);
    }
    let mono = StereoSettings {
        depth: 0.,
        ..custom
    }
    .apply(f)
    .unwrap();
    assert_eq!(mono.cameras[0].eye_mm, mono.cameras[1].eye_mm);
    assert!(custom.apply(mono).is_err());
}

#[test]
fn software_overrides_are_bounded_and_do_not_accumulate() {
    let f = fixture();
    let settings = StereoSettings {
        phase_offset_cycles: -0.1,
        guard_cycles: 0.05,
        leakage_gain: Some(0.),
        ..Default::default()
    };
    let mut want = f.optics.uniforms();
    want[2][1] -= 0.1;
    want[2][3] = 0.;
    want[5][2] = 0.05;
    for _ in 0..2 {
        assert_eq!(settings.apply(f).unwrap().optics.uniforms(), want);
    }
    for invalid in [
        StereoSettings {
            depth: f32::NAN,
            ..settings
        },
        StereoSettings {
            ipd_mm: Some(0.),
            ..settings
        },
        StereoSettings {
            ipd_mm: Some(101.),
            ..settings
        },
        StereoSettings {
            phase_offset_cycles: f32::INFINITY,
            ..settings
        },
        StereoSettings {
            guard_cycles: 0.11,
            ..settings
        },
        StereoSettings {
            leakage_gain: Some(-0.01),
            ..settings
        },
    ] {
        assert!(invalid.apply(f).is_err());
    }
}
