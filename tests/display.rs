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
        vertical_map: [0.; 10],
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
    let opt = fixture().optics;
    stereo.encode(&queue, &mut enc, &target, opt).unwrap();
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
            for (i, f) in opt.weights(x, y).unwrap_or_default().iter().enumerate() {
                assert!(
                    (pixels[at + i] as f32 - f * 255.).abs() < 2.,
                    "pixel {x},{y}, channel {i}"
                );
            }
        }
    }
}
