use super::*;
use crate::continuum::render::Camera;

#[test]
fn ingredients_and_shape_do_not_depend_on_rendering() {
    let c = Config::default();
    let (a, n) = seed(c);
    assert_eq!(seed(c).0, a);
    assert_ne!(seed(Config { seed: 2, ..c }).0, a);
    for spacing in [0.0035, 0.003, 0.0025, 0.002] {
        let (p, m) = seed(Config {
            spacing,
            kernels: 400,
            ..c
        });
        assert_eq!(p.len() - m as usize, 800);
        assert!((m as f32 * spacing.powi(3) - 0.00015).abs() <= spacing.powi(3) * 0.51);
        for pair in p[m as usize..].as_chunks::<2>().0 {
            assert!((pair[0].pos().distance(pair[1].pos()) - 0.0031).abs() < 1e-7);
        }
    }
    assert_eq!(n, 5556);
}
#[test]
fn spacing_changes_preserve_the_clock_and_restore_the_original_solver() {
    for hz in [60, 400, 1000] {
        let base = Config::for_hz(hz).unwrap();
        let fine = base.with_spacing(0.002);
        assert!(fine.valid());
        assert_eq!(fine.hz, hz);
        assert_eq!(seed(fine).1, 18750);
        if hz == 60 {
            assert!(fine.substeps > base.substeps);
        } else {
            assert_eq!(fine.substeps, base.substeps);
            assert_eq!(fine.iterations, base.iterations);
        }
        let restored = fine.with_spacing(0.003);
        assert_eq!(restored.substeps, base.substeps);
        assert_eq!(restored.iterations, base.iterations);
    }
}

#[test]
fn tilted_spoon_payload_and_camera_pick() {
    let pose = Pose {
        pitch: -1.85,
        yaw: 0.8,
        ..Pose::default()
    };
    assert!(pose.inside(pose.center + pose.rotation() * Vec3::Z * 0.005));
    assert!(!pose.inside(pose.center - pose.rotation() * Vec3::Z * 0.005));
    for tilt in [0., 0.9, 1.5] {
        for yaw in [0., std::f32::consts::FRAC_PI_4, 1.57, 3.15] {
            let camera = Camera {
                tilt,
                yaw,
                zoom: 1.5,
            };
            let ndc = camera.matrix(1.5).project_point3(pose.center);
            let p = camera
                .pick([ndc.x, ndc.y], 1.5, pose.center.z as f64)
                .unwrap();
            assert!(p.as_vec3().distance(pose.center) < 0.00001);
        }
    }
}
#[test]
fn replay_is_fixed_clock_and_rejects_corruption() {
    let name = std::env::temp_dir().join(format!("corncheese-trace-{}.csv", std::process::id()));
    let poses: Vec<_> = (0..600).map(|t| trace("scoop", t as f32 / 60.)).collect();
    assert!((poses[300].center.z - 0.11).abs() < 1e-6);
    assert!(poses[458].pitch < -1.57);
    save_trace(&name, &poses).unwrap();
    assert!(save_trace(&name, &poses).is_err());
    assert_eq!(load_trace(&name).unwrap(), poses);
    assert!(load_trace_at(&name, 400).is_err());
    std::fs::remove_file(&name).unwrap();
    for hz in [400, 1000] {
        save_trace_at(&name, &poses, hz).unwrap();
        assert_eq!(load_trace_at(&name, hz).unwrap(), poses);
        assert!(load_trace(&name).is_err());
        std::fs::remove_file(&name).unwrap();
    }
    let samples = [false, true, false].map(|direct_xy| TraceSample {
        grip: None,
        pose: Pose::default(),
        direct_xy,
    });
    save_input_trace_at(&name, &samples, 400).unwrap();
    assert_eq!(load_input_trace_at(&name, 400).unwrap(), samples);
    assert_eq!(load_trace_at(&name, 400).unwrap(), [Pose::default(); 3]);
    let csv = std::fs::read_to_string(&name).unwrap();
    assert!(csv.lines().next().unwrap().ends_with(",direct_xy"));
    std::fs::write(&name, csv.replace(",direct_xy", ",direct_hover")).unwrap();
    assert_eq!(load_input_trace_at(&name, 400).unwrap(), samples);
    std::fs::remove_file(&name).unwrap();
    for bad in ["1,0,0,0,0,0", "0,0,NaN,0,0,0"] {
        std::fs::write(
            &name,
            format!("tick60,x_m,y_m,z_m,pitch_rad,yaw_rad\n{bad}"),
        )
        .unwrap();
        assert!(load_trace(&name).is_err());
    }
    std::fs::remove_file(name).unwrap();
}
#[test]
fn frame_trace_preserves_timing_independent_of_the_bench_preset() {
    let path = std::env::temp_dir().join(format!("corncheese-frames-{}.csv", std::process::id()));
    let samples = [675_358, 8_300_000, 16_665_322, 30_000_000].map(|ns| {
        (
            TraceSample {
                grip: (ns > 1_000_000).then_some(GripRay {
                    origin: glam::Vec2::new(0.02, -0.01),
                    slope: glam::Vec2::Y,
                }),
                pose: Pose::default(),
                direct_xy: true,
            },
            Duration::from_nanos(ns),
        )
    });
    save_frame_trace(&path, &samples).unwrap();
    for hz in [60, 1000] {
        assert_eq!(
            load_replay(&path, hz).unwrap(),
            samples.map(|(s, dt)| (s, Some(dt)))
        );
    }
    let csv = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, csv.replace(",675358", ",0")).unwrap();
    assert!(load_replay(&path, 60).is_err());
    std::fs::remove_file(path).unwrap();
}

#[test]
#[ignore = "native GPU"]
fn frame_steps_keep_the_motor_clock_and_motion_history_in_sync() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    for (hz, spacing) in [(60, 0.003), (1000, 0.002)] {
        let mut sim = Bowl::new(&d, Config::for_hz(hz).unwrap().with_spacing(spacing));
        let mut expected = Duration::ZERO;
        let mut steps = 0;
        for (i, us) in [16_667, 8_100, 645, 33_000, 1_200, 16_670, 3_100, 520]
            .into_iter()
            .enumerate()
        {
            if i == 4 {
                sim.set_screen_fluid(&d, &q, true);
            }
            let dt = Duration::from_micros(us);
            let mut e = d.create_command_encoder(&Default::default());
            let u = Controls {
                direct_xy: true,
                ..Default::default()
            };
            steps += sim.advance_frame(&q, &mut e, u, dt);
            sim.reconstruct(&mut e);
            q.submit(Some(e.finish()));
            let (_, m) = sim.read(&d, &q).unwrap();
            expected += dt;
            assert_eq!(m[27].to_bits(), 0);
            assert_eq!(m[21], steps as f32);
            assert!((m[20] - expected.as_secs_f32()).abs() < 1e-6);
            assert_eq!(sim.frame.get().tick, i as u64 + 1);
            assert_eq!(sim.frame.get().elapsed, expected);
        }
        sim.reset(&q);
        assert_eq!(sim.frame.get().elapsed, Duration::ZERO);
    }
}

#[test]
fn fast_ticks_advance_the_requested_interval_with_the_same_ingredients() {
    for (hz, seconds) in [(400, 0.0025), (1000, 0.001)] {
        let fast = Config::for_hz(hz).unwrap();
        assert_eq!(seed(fast), seed(Config::default()));
        assert!(fast.valid());
        assert!(
            !Config {
                substeps: 2,
                ..fast
            }
            .valid()
        );
        assert!(Config::for_hz(120).is_err());
        let params = Params::new(fast, 0, 0, Controls::default());
        assert_eq!(params.settings[2] * fast.substeps as f32, seconds);
    }
}

fn advance(sim: &Bowl, d: &Device, q: &Queue, start: u32, end: u32, scene: &str) {
    for i in start..end {
        sim.controls(
            q,
            Controls {
                pose: trace(scene, i as f32 / sim.config.hz as f32),
                ..Default::default()
            },
        );
        let mut e = d.create_command_encoder(&Default::default());
        sim.tick(&mut e);
        q.submit(Some(e.finish()));
    }
    d.poll(wgpu::Maintain::Wait);
}
#[test]
#[ignore = "native GPU"]
fn direct_xy_reaches_the_cursor_in_one_tick_without_lateral_momentum() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let sim = Bowl::new(&d, Config::for_hz(400).unwrap());
    for (x, direct_xy) in [(0.05, true), (-0.05, true), (-0.05, false), (0.05, false)] {
        let mut input = Controls {
            direct_xy,
            ..Default::default()
        };
        input.pose.center.x = x;
        sim.controls(&q, input);
        let mut e = d.create_command_encoder(&Default::default());
        sim.tick(&mut e);
        q.submit(Some(e.finish()));
        let (_, motor) = sim.read(&d, &q).unwrap();
        if direct_xy || x < 0. {
            assert!((motor[0] - x).abs() < 1e-6);
            assert!(motor[8].abs() < 0.001);
        } else {
            // The regular spring still limits manual motion.
            assert!(motor[0] < -0.049);
        }
    }

    // Drive through food and reverse direction below the surface. Even
    // contact relief must leave XY prescribed, while Z yields to the load.
    let mut input = Controls {
        direct_xy: true,
        ..Default::default()
    };
    input.pose.center = Vec3::new(0., 0., 0.004);
    let step = |controls| {
        sim.controls(&q, controls);
        let mut e = d.create_command_encoder(&Default::default());
        sim.tick(&mut e);
        q.submit(Some(e.finish()));
    };
    for _ in 0..200 {
        step(input);
    }
    for x in [0.022, -0.025, 0.031, -0.018] {
        input.pose.center.x = x;
        step(input);
        let (_, motor) = sim.read(&d, &q).unwrap();
        assert!(motor[2] < 0.03);
        assert_eq!(&motor[..2], &[x, 0.]);
        assert_eq!(&motor[8..10], &[0., 0.]);
        assert_eq!(motor[27].to_bits(), 0);
    }
}

#[test]
#[ignore = "native GPU"]
fn strand_extraction_thinning_and_rupture() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Config::default()
        },
    );
    advance(&s, &d, &q, 0, 45, "tensile");
    let (p, m) = s.read(&d, &q).unwrap();
    assert_eq!(m[24].to_bits(), 1);
    assert_eq!(p.iter().filter(|f| f.previous[3] < 0.99).count(), 2);
    let radii = || {
        let b = crate::read_buffer(&d, &q, &s.threads, s.threads.size()).unwrap();
        bytemuck::cast_slice::<u8, f32>(&b)
            .as_chunks::<40>()
            .0
            .iter()
            .map(|thread| thread[3])
            .fold(0f32, f32::max)
    };
    let early = radii();
    advance(&s, &d, &q, 45, 68, "tensile");
    let late = radii();
    assert!(early > late && late > 0.);
    advance(&s, &d, &q, 68, 180, "tensile");
    let (p, m) = s.read(&d, &q).unwrap();
    assert_eq!([m[24], m[25], m[26], m[27]].map(f32::to_bits), [1, 1, 1, 0]);
    assert!(p.iter().all(|f| f.previous[3] == 1.));
}
#[test]
#[ignore = "native GPU"]
fn crossing_the_fillet_center_does_not_hit_an_interior_wall() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::default());
    // Above the fillet, the actual wall is at 70 mm. Sweep the floats
    // immediately around the 53 mm center of curvature in open space.
    let parcels = (0..32)
        .map(|i| {
            let r = f32::from_bits(0.053f32.to_bits() - 4 + i);
            Particle::new(Vec3::new(r, 0., 0.020), 0.00135)
        })
        .collect::<Vec<_>>();
    q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&parcels));
    let mut e = d.create_command_encoder(&Default::default());
    {
        let mut pass = e.begin_compute_pass(&Default::default());
        pass.set_bind_group(0, &s.physics.group, &[]);
        // No neighbor solve or gravity, only the boundary projection.
        s.physics.dispatch(&mut pass, "polish", 64);
    }
    q.submit(Some(e.finish()));
    let (p, _) = s.read(&d, &q).unwrap();
    for (before, after) in parcels.iter().zip(p.iter()) {
        assert_eq!(before.pos(), after.pos());
    }
}

#[test]
#[ignore = "native GPU"]
fn skillet_stops_large_corrections_but_allows_a_spill_over_the_lip() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::default());
    let step = |from: Vec3, to: Vec3| {
        let mut f = Particle::new(to, 0.00135);
        f.previous = from.extend(1.).to_array();
        f
    };
    let inner = Vec3::new(0.068, 0., 0.018);
    let outer = Vec3::new(0.076, 0., 0.018);
    let base = Vec3::new(0.061, 0., 0.004);
    let cork = Vec3::new(0.068, 0., -0.002);
    let rise = Vec3::Z * 0.008;
    let spout = Vec3::new(0., -0.076, 0.022);
    let cases = [
        step(inner, outer),
        step(outer, inner),
        step(base, cork),
        step(inner + rise, outer + rise),
        step(cork, cork),
        step(spout + rise, spout),
    ];
    q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&cases));
    let mut e = d.create_command_encoder(&Default::default());
    {
        let mut pass = e.begin_compute_pass(&Default::default());
        pass.set_bind_group(0, &s.physics.group, &[]);
        s.physics.dispatch(&mut pass, "polish", 64);
    }
    q.submit(Some(e.finish()));
    let (p, _) = s.read(&d, &q).unwrap();
    assert!(p[0].pos().x <= 0.06866);
    assert!(p[1].pos().x >= 0.07534);
    let foot = p[2].pos() - Vec3::new(0.053, 0., 0.017);
    assert!(foot.length() <= 0.01566);
    assert_eq!(p[3].pos(), outer + rise);
    assert_eq!(p[4].pos(), cork);
    assert!((p[5].pos().z - SKILLET_RIM - 0.00135).abs() < 1e-7);
}

#[test]
#[ignore = "native GPU"]
fn skillet_retires_a_piercing_pull_but_keeps_a_drape_and_a_torn_gap() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::default());
    s.controls(
        &q,
        Controls {
            elasticity: 0.,
            ..Default::default()
        },
    );
    let pair = [
        Particle::new(Vec3::new(0.064, 0., 0.014), 0.00135),
        Particle::new(Vec3::new(0.078, 0., -0.002), 0.00135),
    ];
    let run = |path: [(f32, f32); 5], broken: bool| {
        let mut link = [0f32; 12];
        link[0] = f32::from_bits(2);
        link[2] = 0.003;
        link[3] = 0.3;
        link[6] = if broken { -0.09 } else { 0.2 };
        link[7] = 0.003;
        let mut thread = [[0., 0., 0., 60.]; 10];
        for (knot, (x, z)) in thread.iter_mut().zip(path) {
            *knot = [x * 0.001, 0., z * 0.001, 0.0004];
        }
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&pair));
        q.write_buffer(&s.links, 0, bytemuck::cast_slice(&link));
        q.write_buffer(&s.threads, 0, bytemuck::cast_slice(&thread));
        let mut e = d.create_command_encoder(&Default::default());
        e.clear_buffer(&s.args, 0, Some(256));
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            // Draw first to catch a one-frame spike before material is returned.
            pass.set_bind_group(0, &s.surface.group, &[]);
            s.surface.dispatch(&mut pass, "selectPulls", 64);
            s.surface.dispatch(&mut pass, "filaments", 64);
            pass.set_bind_group(0, &s.physics.group, &[]);
            for stage in ["predict", "history", "debit"] {
                s.physics.dispatch(&mut pass, stage, 64);
            }
        }
        q.submit(Some(e.finish()));
        let (p, m) = s.read(&d, &q).unwrap();
        assert_eq!(p[0].previous[3], p[1].previous[3]);
        (
            read_pull_mesh(&s, &d, &q).is_empty(),
            m[26].to_bits(),
            p[0].previous[3],
        )
    };
    let drape = [(66., 21.), (68., 25.), (72., 26.), (77., 25.), (78., 12.)];
    assert_eq!(run(drape, false), (false, 0, 0.70));
    // The spill and the pool are separated by the curved wall below the rim.
    let low = [(64., 11.), (64., 9.), (75., 5.), (76., 2.), (77., 0.)];
    assert_eq!(run(low, true), (false, 0, 0.70));
    assert_eq!(run(low, false), (true, 1, 1.));
}

#[test]
#[ignore = "native GPU"]
fn only_free_spans_extract_and_a_submerged_strand_returns_its_material() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::default());
    // Exercise just one mature link without forming any new neighbors.
    s.controls(
        &q,
        Controls {
            elasticity: 0.,
            ..Default::default()
        },
    );
    let mut link = [0f32; 12];
    link[0] = f32::from_bits(2);
    link[2] = 0.003;
    link[3] = 0.2;
    link[7] = 0.003;
    q.write_buffer(&s.links, 0, bytemuck::cast_slice(&link));
    let project = |height, width: f32| {
        let pair = [-1., 1.].map(|sign| {
            let mut p = Particle::new(Vec3::new(sign * width * 0.5, 0., height), 0.00135);
            p.velocity[0] = sign * 0.01;
            p
        });
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&pair));
        let mut e = d.create_command_encoder(&Default::default());
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.physics.group, &[]);
            for stage in ["predict", "history", "extract", "debit"] {
                s.physics.dispatch(&mut pass, stage, 64);
            }
        }
        q.submit(Some(e.finish()));
        let (p, m) = s.read(&d, &q).unwrap();
        assert_eq!(p[0].previous[3], p[1].previous[3]);
        ([m[24].to_bits(), m[26].to_bits()], p[0])
    };
    // The same opening speed and sparse endpoint densities can occur in
    // the wake of the spoon or on an exposed pull.
    let (counts, p) = project(0.010, 0.008);
    assert_eq!(counts, [0, 0]);
    assert_eq!(p.previous[3], 1.);
    let (counts, p) = project(0.045, 0.008);
    assert_eq!(counts, [1, 0]);
    assert_eq!(p.previous[3], 0.70);

    // Drop the ends first, leaving the center knot hanging over the lip.
    let mut thread = [[0., 0., 0.010, 0.]; 10];
    thread[2][2] = 0.040;
    thread[5..].fill([0.02, 0., 0., 60.]);
    let lower = |thread: &[[f32; 4]; 10]| {
        q.write_buffer(&s.threads, 0, bytemuck::cast_slice(thread));
        q.write_buffer(&s.links, 6 * 4, bytemuck::bytes_of(&0.2f32));
        project(0.010, 0.022)
    };
    assert_eq!(lower(&thread).0, [1, 0]);
    thread[2][2] = 0.010;
    let (counts, p) = lower(&thread);
    assert_eq!(counts, [1, 1]);
    assert_eq!(p.previous[3], 1.);
    assert!((p.velocity[3] - 67.).abs() < 1e-4);
    assert!((p.velocity[0] - (-0.01 * 0.70 + 0.02 * 0.30)).abs() < 1e-6);
    assert_eq!(project(0.010, 0.022).0, [1, 1]);
}

#[test]
#[ignore = "native GPU"]
fn clockwise_stir_settles_with_the_spoon_still_in_the_cheese() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::for_hz(1000).unwrap().with_spacing(0.002));
    // Drop the spoon, sweep once clockwise with a fixed handle direction,
    // then hold the submerged target for two seconds. No render passes.
    advance(&s, &d, &q, 0, 600, "rest");
    let step = || {
        let mut e = d.create_command_encoder(&Default::default());
        s.tick(&mut e);
        q.submit(Some(e.finish()));
    };
    for tick in 600..6000 {
        let turn = ((tick as f32 / 1000. - 1.) / 3.).clamp(0., 1.);
        let angle = -std::f32::consts::TAU * turn;
        let mut u = Controls::default();
        u.pose.center = Vec3::new(0.031 * angle.sin(), -0.031 * angle.cos(), 0.005);
        s.controls(&q, u);
        step();
    }
    let mut motion = 0.;
    let samples = 48;
    for _ in 0..samples {
        step();
        let (p, m) = s.read(&d, &q).unwrap();
        assert_eq!(m[27].to_bits(), 0);
        let live = m[24].to_bits() - m[26].to_bits();
        // A few pulls may clear the pool on a mound beside the spoon.
        assert!(live < 16, "{live} strands after one stir");
        let cheese = &p[..s.cheese as usize];
        assert_eq!(
            cheese.iter().filter(|f| f.previous[3] < 0.99).count(),
            2 * live as usize
        );
        // At 1 kHz the previous position is exactly one tick old. A pressure
        // wave can be slow enough to pass the alternating-tick check.
        for f in cheese {
            motion += (f.position[2] - f.previous[2]).powi(2);
        }
    }
    let rms = (motion / (s.cheese * samples) as f32).sqrt();
    assert!(rms < 0.000005, "vertical RMS step {rms} m after stirring");
}

#[test]
#[ignore = "native GPU"]
fn a_deep_stir_and_lift_does_not_leave_a_standing_wave_at_400_hz() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    for spacing in [0.002, 0.003] {
        let s = Bowl::new(&d, Config::for_hz(400).unwrap().with_spacing(spacing));
        // Sweep a wide circle with the target pressed to the floor,
        // pull back towards the center, then lift clear of the pool.
        let mut motion = 0.;
        let samples = 80;
        for tick in 0..3200 + samples {
            let t = tick as f32 / 400.;
            let angle = std::f32::consts::TAU * ((t - 1.) / 2.5).clamp(0., 1.);
            let radius = if t < 1. {
                0.031
            } else {
                0.055 * (1. - 0.8 * ((t - 3.5) / 0.5).clamp(0., 1.))
            };
            let mut u = Controls::default();
            u.pose.center = Vec3::new(
                radius * angle.sin(),
                -radius * angle.cos(),
                if t < 0.5 {
                    0.052
                } else {
                    ((t - 4.) * 0.095).clamp(0., 0.12)
                },
            );
            s.controls(&q, u);
            let mut e = d.create_command_encoder(&Default::default());
            s.tick(&mut e);
            q.submit(Some(e.finish()));
            if tick < 3200 {
                continue;
            }

            let (p, m) = s.read(&d, &q).unwrap();
            assert_eq!(m[27].to_bits(), 0);
            // The mode lasts 10–14 ticks per cycle, so a test for
            // alternating displacements misses it. Average the signed
            // vertical step across the bed before taking RMS over time.
            let mut step = 0.;
            let mut count = 0;
            for f in &p[..s.cheese as usize] {
                if f.position[2] < 0.030 {
                    step += f.position[2] - f.previous[2];
                    count += 1;
                }
            }
            assert!(count > s.cheese / 2);
            motion += (step / count as f32).powi(2);
        }
        let rms = (motion / samples as f32).sqrt();
        assert!(rms < 0.000003, "spacing {spacing}, RMS bed step {rms} m");
    }
}

#[test]
#[ignore = "native GPU"]
fn resting_bowl_does_not_chatter_between_projections() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    // An even number of substeps can hide a two-cycle in rendered frames.
    // Check both parities, and measure the last substep before velocity smoothing.
    let base = Config::default();
    let presets = [60, 400, 1000].map(|hz| Config::for_hz(hz).unwrap());
    let alternate = [2, 3].map(|substeps| Config {
        substeps,
        iterations: Config::iterations_for_substeps(substeps),
        ..base
    });
    for config in alternate
        .into_iter()
        .chain(presets)
        // This arrangement can trap a floor parcel between two kernels.
        .chain([Config {
            seed: 2,
            ..Config::for_hz(400).unwrap()
        }])
        .chain(presets.map(|c| c.with_spacing(0.002)))
    {
        let Config {
            substeps,
            hz,
            spacing,
            ..
        } = config;
        let s = Bowl::new(&d, config);
        let settled = config.hz * 3;
        advance(&s, &d, &q, 0, settled, "rest");
        let (mut older, _) = s.read(&d, &q).unwrap();
        advance(&s, &d, &q, settled, settled + 1, "rest");
        let (mut last, _) = s.read(&d, &q).unwrap();
        let mut motion = [[0.; 2]; 2];
        let mut reversals = vec![0u32; s.len as usize];
        let mut vertical_jumps = vec![0u32; s.len as usize];
        let samples = 30;
        for tick in settled + 1..settled + 1 + samples {
            advance(&s, &d, &q, tick, tick + 1, "rest");
            let (now, m) = s.read(&d, &q).unwrap();
            assert_eq!(m[27].to_bits(), 0);
            for (i, p) in now.iter().enumerate() {
                let totals = &mut motion[usize::from(i >= s.cheese as usize)];
                let step = p.pos() - Vec3::from_slice(&p.previous);
                let frame = p.pos() - last[i].pos();
                let prior = last[i].pos() - older[i].pos();
                totals[0] += step.length_squared();
                totals[1] += (frame - prior).length_squared();
                // A two-cycle with amplitude d between heights changes
                // vertical displacement by 2d. Ignore sub-micron noise.
                let bounce = (frame.z - prior.z).abs() * 0.5;
                // A parcel sliding back and forth along the floor can
                // alternate by a tenth of a spacing with no Z motion.
                let sliding = frame.dot(prior) < 0.
                    && (frame - prior).length_squared() > (0.08 * spacing).powi(2);
                if sliding || (frame.z * prior.z < 0. && bounce > 0.000004) {
                    reversals[i] += 1;
                }
                if bounce > 0.000008 {
                    vertical_jumps[i] += 1;
                }
            }
            older = last;
            last = now;
        }
        // Whole-bowl RMS can hide even a continuously bouncing kernel.
        // Also catch slower pressure waves affecting pockets of cheese,
        // while allowing individual parcels to settle into new gaps.
        let worst = reversals.into_iter().max().unwrap();
        assert!(
            worst < samples * 4 / 5,
            "{config:?}, one particle reversed {worst} times in {samples} ticks"
        );
        let unsettled = vertical_jumps[..s.cheese as usize]
            .iter()
            .filter(|&&count| count > samples / 2)
            .count();
        assert!(
            unsettled * 100 < s.cheese as usize,
            "{config:?}, repeated vertical jumps in {unsettled} cheese parcels"
        );
        for (particle_count, totals) in [s.cheese, s.len - s.cheese].into_iter().zip(motion) {
            let [step, jitter] = totals.map(|sum| (sum / (particle_count * samples) as f32).sqrt());
            // Allow gradual settling. A changing frame displacement catches
            // reversals without treating steady drift as vibration.
            assert!(
                step < 0.000025,
                "{hz} Hz, {spacing} m, {substeps} substeps, RMS step {step} m"
            );
            assert!(
                jitter < 0.000030,
                "{hz} Hz, {spacing} m, {substeps} substeps, RMS jitter {jitter} m"
            );
        }
    }
}

#[test]
#[ignore = "native GPU"]
fn repeated_scoops_keep_corn_mixed_and_release_the_load() {
    repeated_scoops(Config::default());
}

#[test]
#[ignore = "native GPU"]
fn repeated_scoops_at_400_hz_keep_corn_mixed_and_release_the_load() {
    repeated_scoops(Config::for_hz(400).unwrap());
}

#[test]
#[ignore = "native GPU"]
fn repeated_scoops_at_1000_hz_keep_corn_mixed_and_release_the_load() {
    repeated_scoops(Config::for_hz(1000).unwrap());
}

fn repeated_scoops(config: Config) {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, config);
    // Compare the same points in the gesture on each clock.
    let tick = |frame: u32| (frame * config.hz).div_ceil(60);
    let read = || {
        let (p, m) = s.read(&d, &q).unwrap();
        assert_eq!(m[27].to_bits(), 0);
        let pose = Pose {
            center: Vec3::from_slice(&m),
            pitch: m[3],
            yaw: m[12],
        };
        (p, pose)
    };
    // Follow the actual parcels in the spoon at the beginning of the tip.
    // They should resist the initial tilt, then release as the spoon turns.
    advance(&s, &d, &q, tick(0), tick(60), "rest");
    advance(&s, &d, &q, tick(0), tick(360), "scoop");
    let (p, pose) = read();
    let held: Vec<_> = (0..s.cheese as usize)
        .filter(|&j| pose.inside(p[j].pos()))
        .collect();
    assert!(held.len() > 50);
    let retained = || {
        let (p, pose) = read();
        held.iter().filter(|&&j| pose.inside(p[j].pos())).count()
    };
    advance(&s, &d, &q, tick(360), tick(389), "scoop");
    assert!(retained() * 3 > held.len() * 2);
    advance(&s, &d, &q, tick(389), tick(469), "scoop");
    assert!(retained() * 3 < held.len());

    // Three continuous cycles, with no reseeding. Test physical mixing
    // independently of surface reconstruction or a persistent coating.
    advance(&s, &d, &q, tick(469), tick(1800), "scoop");
    let (p, _) = read();
    let (cheese, corn) = p.split_at(s.cheese as usize);
    let mean_z = |p: &[Particle]| p.iter().map(|f| f.pos().z).sum::<f32>() / p.len() as f32;
    let separation = (mean_z(corn) - mean_z(cheese)).abs();
    assert!(separation < 0.0018, "mean height difference {separation} m");
    let exposed = corn
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|pair| {
            let a = pair[0].pos();
            let b = pair[1].pos();
            let z = (a.z + b.z) * 0.5;
            !cheese.iter().any(|f| {
                let x = f.pos();
                x.z >= z && x.distance_squared(a).min(x.distance_squared(b)) < 0.0066f32.powi(2)
            })
        })
        .count();
    assert!(
        exposed < 30,
        "{exposed} kernels lack an upper cheese neighbor"
    );
}

#[test]
#[ignore = "native GPU"]
fn a_mature_link_resists_drawing_but_not_rigid_motion_or_closing() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Default::default()
        },
    );
    let correction = |draw: f32, viscosity: f32| {
        s.controls(
            &q,
            Controls {
                viscosity,
                ..Default::default()
            },
        );
        // Current length equals rest length. Both ends translate, so only
        // the relative opening during this substep can generate tension.
        let length = 0.003;
        let pair = [0., 1.].map(|t| {
            let mut p = Particle::new(Vec3::new(t * length, 0., 0.06), 0.00135);
            p.previous = Vec3::new(t * (length - draw), -0.001, 0.06)
                .extend(1.)
                .to_array();
            p
        });
        let mut link = [0f32; 12];
        link[0] = f32::from_bits(2);
        link[2] = length;
        link[3] = 1.;
        link[7] = length;
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&pair));
        q.write_buffer(&s.links, 0, bytemuck::cast_slice(&link));
        let mut e = d.create_command_encoder(&Default::default());
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.physics.group, &[]);
            s.physics.dispatch(&mut pass, "tension", 1);
        }
        q.submit(Some(e.finish()));
        let bytes = crate::read_buffer(&d, &q, &s.links, 48).unwrap();
        bytemuck::cast_slice::<u8, f32>(&bytes)[8]
    };
    let draw = 0.0004;
    let drag = correction(draw, 0.68);
    assert!(drag > 0. && drag < draw);
    assert_eq!(correction(draw, 0.), 0.);
    assert_eq!(correction(0., 0.68), 0.);
    assert_eq!(correction(-draw, 0.68), 0.);
}

#[test]
#[ignore = "native GPU"]
fn dry_scoop_reset_and_release() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            dry: true,
            ..Config::default()
        },
    );
    let count = || {
        let (p, m) = s.read(&d, &q).unwrap();
        assert_eq!(m[27].to_bits(), 0);
        let pose = Pose {
            center: Vec3::from_slice(&m),
            pitch: m[3],
            yaw: m[12],
        };
        p.as_chunks::<2>()
            .0
            .iter()
            .filter(|k| pose.inside((k[0].pos() + k[1].pos()) * 0.5))
            .count()
    };
    advance(&s, &d, &q, 0, 350, "dry");
    let loaded = count();
    assert!(loaded >= 3);
    advance(&s, &d, &q, 350, 469, "dry");
    assert!(count() * 2 <= loaded);
    s.reset(&q);
    let (p, m) = s.read(&d, &q).unwrap();
    assert_eq!(p, seed(s.config).0);
    assert_eq!(m, motor_start());
}
#[test]
#[ignore = "native GPU"]
fn rollback_and_telemetry() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            dry: true,
            kernels: 1,
            ..Config::default()
        },
    );
    let (initial, _) = s.read(&d, &q).unwrap();
    // Emulate the validation flag set by commit.
    q.write_buffer(&s.motor, 27 * 4, bytemuck::bytes_of(&1u32));
    advance(&s, &d, &q, 0, 1, "dry");
    let rx = s.telemetry(&d, &q);
    d.poll(wgpu::Maintain::Wait);
    let m = rx.recv().unwrap();
    assert_eq!(m[27].to_bits(), 1);
    assert_eq!(m[20], 0.);
    assert_eq!(s.read(&d, &q).unwrap().0, initial);
}

#[test]
#[ignore = "native GPU"]
fn warm_start_restores_material_history_and_rejects_truncation() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Config::default()
        },
    );
    advance(&s, &d, &q, 0, 60, "tensile");
    let path = std::env::temp_dir().join(format!("corncheese-{}.bowl", std::process::id()));
    s.save_start(&d, &q, &path).unwrap();
    let original = s.read(&d, &q).unwrap();
    s.reset(&q);
    s.load_start(&q, &path).unwrap();
    assert_eq!(s.read(&d, &q).unwrap(), original);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(256)
        .unwrap();
    assert!(s.load_start(&q, &path).is_err());
    assert_eq!(s.read(&d, &q).unwrap(), original);
    std::fs::remove_file(path).unwrap();
    advance(&s, &d, &q, 60, 180, "tensile");
    let (_, m) = s.read(&d, &q).unwrap();
    assert_eq!(m[26].to_bits(), 1);
}

#[test]
#[ignore = "long GPU regression"]
fn hundred_pull_cycles_return_all_material() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            substeps: 2,
            iterations: 2,
            ..Config::default()
        },
    );
    // Each full 6.5 s displacement cycle opens, holds, and closes the two grips.
    for cycle in 1..=100 {
        for _ in 0..13 {
            let mut e = d.create_command_encoder(&Default::default());
            for _ in 0..30 {
                s.tick(&mut e);
            }
            q.submit(Some(e.finish()));
        }
        let (state, m) = s.read(&d, &q).unwrap();
        assert_eq!(m[27].to_bits(), 0);
        assert_eq!([m[24], m[25], m[26]].map(f32::to_bits), [cycle; 3]);
        assert!(state.iter().all(|p| p.previous[3] == 1.));
    }
}

#[test]
#[ignore = "native GPU"]
fn fine_bowl_caches_both_neighbor_lists_without_truncating_contacts() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::default().with_spacing(0.002));
    advance(&s, &d, &q, 0, 45, "scoop");
    let bytes = crate::read_buffer(&d, &q, &s.candidates, s.candidates.size()).unwrap();
    let data: &[u32] = bytemuck::cast_slice(&bytes[16 * (1 + GRID) as usize..]);
    let n = s.cheese as usize;
    let total = s.len as usize;
    let position = |i: usize| {
        Vec3::from_array(std::array::from_fn(|axis| {
            f32::from_bits(data[4 * i + axis])
        }))
    };
    let counts = |i: usize| {
        let packed = data[4 * i + 3];
        assert_ne!(packed, u32::MAX, "unexpected exhaustive scan for {i}");
        let front = (packed & 1023) as usize;
        let back = ((packed >> 10) & 1023) as usize;
        let contacts = (packed >> 20) as usize;
        assert!(contacts <= front);
        if i >= n {
            assert_eq!(contacts, front);
        }
        (front, back, contacts)
    };
    // Compare the two longest lists against a brute-force search at the
    // positions that built the grid, before any subsequent projections.
    let corn_start = 4 * total + n * CANDIDATE_CAPACITY as usize;
    for (range, base, cap) in [
        (0..n, 4 * total, CANDIDATE_CAPACITY as usize),
        (n..total, corn_start, PROXY_CAPACITY as usize),
    ] {
        let i = range
            .clone()
            .max_by_key(|&i| {
                let (a, b, _) = counts(i);
                a + b
            })
            .unwrap();
        let (front, back, contacts) = counts(i);
        assert!(front + back <= cap, "unexpected exhaustive scan for {i}");
        if i >= n {
            assert!(front + back > CANDIDATE_CAPACITY as usize);
        }
        let slot = |k: usize| data[base + k * range.len() + i - range.start] as usize;
        if i < n {
            assert!((0..front).all(|k| slot(k) >= n));
            assert!((cap - back..cap).all(|k| slot(k) < n));
        }
        let mut found: Vec<_> = (0..front)
            .map(|k| (slot(k), k < contacts))
            .chain((cap - back..cap).map(|k| (slot(k), false)))
            .collect();
        found.sort_unstable();
        let mut expected = Vec::new();
        for j in 0..total {
            if i == j || (i >= n && j >= n && (i - n) / 2 == (j - n) / 2) {
                continue;
            }
            let (reach, contact) = match (i < n, j < n) {
                (true, true) => (0.004, 0.),
                (false, false) => (0.0091, 0.0071),
                _ => (0.00655, 0.00445),
            };
            let d = position(i).distance(position(j));
            if d < reach + 0.00165 {
                expected.push((j, contact > 0. && d < contact + 0.00165));
            }
        }
        assert_eq!(found, expected);
    }
}

#[test]
#[ignore = "native GPU"]
fn dense_neighbor_list_overflow_preserves_density() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            kernels: 0,
            ..Config::default()
        },
    );
    // Far above the bed, coincident samples fall together. Each contributes
    // unit weight to every other sample, even beyond the cached ID capacity.
    let count = CANDIDATE_CAPACITY as usize + 8;
    let cluster = vec![Particle::new(Vec3::Z * 0.16, 0.45 * s.config.spacing); count];
    q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&cluster));
    advance(&s, &d, &q, 0, 1, "rest");
    let (p, m) = s.read(&d, &q).unwrap();
    assert_eq!(m[27].to_bits(), 0);
    for f in &p[..count] {
        assert_eq!(f.wet[2], count as f32);
    }
}

#[test]
#[ignore = "native GPU"]
fn kernel_frame_and_coating_survive_checkpoint_reset() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::default());
    advance(&s, &d, &q, 0, 42, "stir");
    let original = s.read(&d, &q).unwrap();
    let corn = &original.0[s.cheese as usize..];
    let mut rolling = false;
    for pair in corn.as_chunks::<2>().0 {
        let side = Vec3::from_slice(&pair[0].wet);
        let axle = (pair[1].pos() - pair[0].pos()).normalize();
        assert!(side.dot(axle).abs() < 0.0001);
        assert!((side.length_squared() - 1.).abs() < 0.0001);
        assert!(pair[1].wet[0].is_finite());
        rolling |= pair[1].wet[0].abs() > 0.1;
    }
    assert!(rolling);
    let coating = read_coating(&s, &d, &q);
    assert!(coating.iter().all(|v| (0.0..=1.0).contains(v)));
    // Hybrid updates the six directional samples, leaving the reference
    // mesh untouched until a comparison is requested.
    assert!(
        coating
            .as_chunks::<{ FILM_STRIDE as usize }>()
            .0
            .iter()
            .all(|f| f[6..].iter().all(|&x| x == 0.))
    );
    assert!(
        coating
            .as_chunks::<{ FILM_STRIDE as usize }>()
            .0
            .iter()
            .any(|m| {
                let m = &m[..6];
                let low = m.iter().copied().fold(1., f32::min);
                let high = m.iter().copied().fold(0., f32::max);
                high - low > 0.65
            })
    );
    let path = std::env::temp_dir().join(format!("corn-frame-{}.bowl", std::process::id()));
    s.save_start(&d, &q, &path).unwrap();
    s.reset(&q);
    assert!(s.read(&d, &q).unwrap().0.iter().all(|p| p.wet == [0.; 4]));
    assert!(read_coating(&s, &d, &q).iter().all(|&v| v == 0.));
    s.load_start(&q, &path).unwrap();
    assert_eq!(s.read(&d, &q).unwrap(), original);
    assert_eq!(read_coating(&s, &d, &q), coating);
    let mut bytes = std::fs::read(&path).unwrap();
    let end = bytes.len();
    bytes[end - 4..].copy_from_slice(&1.01f32.to_ne_bytes());
    std::fs::write(&path, bytes).unwrap();
    assert!(s.load_start(&q, &path).is_err());
    assert_eq!(read_coating(&s, &d, &q), coating);
    std::fs::remove_file(path).unwrap();
}

fn read_coating(s: &Bowl, d: &Device, q: &Queue) -> Vec<f32> {
    let bytes = crate::read_buffer(d, q, &s.coating, s.coating.size()).unwrap();
    bytemuck::cast_slice(&bytes).to_vec()
}

#[test]
#[ignore = "native GPU"]
fn one_sided_wetting_rolls_with_the_kernel_and_drains_after_release() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    for coating in [Coating::Mesh, Coating::Hybrid, Coating::Compare] {
        let s = Bowl::new(
            &d,
            Config {
                kernels: 1,
                ..Config::default()
            },
        );
        let center = Vec3::Z * 0.155;
        // A single parcel touches the +Y flank of a horizontal kernel in free fall.
        let place = |side: f32, gap: f32| {
            let mut pair =
                [-1., 1.].map(|sign| Particle::new(center + Vec3::X * (sign * 0.00155), 0.00355));
            pair[0].wet[1] = side;
            let parcel = Particle::new(center + Vec3::Y * gap, 0.45 * s.config.spacing);
            q.write_buffer(&s.particles, 0, bytemuck::bytes_of(&parcel));
            q.write_buffer(
                &s.particles,
                s.cheese as u64 * size_of::<Particle>() as u64,
                bytemuck::cast_slice(&pair),
            );
        };
        let tick = |wetting| {
            s.controls(
                &q,
                Controls {
                    wetting,
                    coating,
                    ..Default::default()
                },
            );
            let mut e = d.create_command_encoder(&Default::default());
            s.tick(&mut e);
            q.submit(Some(e.finish()));
            read_coating(&s, &d, &q)
        };
        let equator = 6 + (1 + (RINGS / 2 - 1) * SECTORS) as usize;
        let (front, back) = match coating {
            Coating::Mesh => (equator, equator + SECTORS as usize / 2),
            _ => (2, 3),
        };
        place(1., 0.00475);
        let first = tick(1.);
        assert!(first[front] > 0.1 && first[back] == 0.);
        if coating == Coating::Compare {
            assert_eq!(first.last(), Some(&1.));
            assert!(first[equator] > 0.1 && first[equator + SECTORS as usize / 2] == 0.);
        }
        place(1., 0.00475);
        let loaded = tick(1.);
        assert!(loaded[front] > first[front]);

        // Turn the wet side towards -Y and move the parcel out of reach.
        // Confirm that the rendered geometry carries the material there.
        place(-1., 0.04);
        let rolled = tick(1.);
        assert!(rolled[front] > 0.1 && rolled[front] < loaded[front] && rolled[back] == 0.);
        // Switch renderers on a paused tick, including mesh initialization
        // from the six directions when only Hybrid ran during the scoop.
        let rendered_film = |coating, show_coating| {
            s.controls(
                &q,
                Controls {
                    show_coating,
                    coating,
                    ..Default::default()
                },
            );
            let mut e = d.create_command_encoder(&Default::default());
            s.reconstruct(&mut e);
            q.submit(Some(e.finish()));
            let args = crate::read_buffer(&d, &q, &s.args, 20).unwrap();
            let args: &[u32] = bytemuck::cast_slice(&args);
            assert_eq!(args[4], 0);
            let bytes =
                crate::read_buffer(&d, &q, &s.kernels.vertices, FILM_SITES * BOWL_VERTEX_BYTES)
                    .unwrap();
            let vertices = shading_vertices(&bytes);
            assert!(vertices.iter().flatten().all(|v| v.is_finite()));
            assert_eq!(read_coating(&s, &d, &q), rolled);
            vertices
                .iter()
                .filter(|v| v[10] < -0.00005)
                .map(|v| v[1])
                .collect::<Vec<_>>()
        };
        for view in [Coating::Hybrid, Coating::Mesh] {
            let film_y = rendered_film(view, true);
            assert!(!film_y.is_empty() && film_y.iter().all(|&y| y < 0.));
        }
        assert!(rendered_film(coating, false).is_empty());

        // A rejected tick cannot apply even a change to zero wetting.
        q.write_buffer(&s.motor, 27 * 4, bytemuck::bytes_of(&1u32));
        assert_eq!(tick(0.), rolled);
        s.reset(&q);
        place(1., 0.00475);
        assert!(tick(0.).iter().all(|&v| v == 0.));
    }
}

#[test]
#[ignore = "native GPU"]
fn empty_bowl_draws_without_food_or_coating() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            dry: true,
            kernels: 0,
            ..Config::default()
        },
    );
    let mut e = d.create_command_encoder(&Default::default());
    s.tick(&mut e);
    s.reconstruct(&mut e);
    q.submit(Some(e.finish()));
    let (food, motor) = s.read(&d, &q).unwrap();
    assert!(food.is_empty());
    assert_eq!(motor[27].to_bits(), 0);
    assert!(read_coating(&s, &d, &q).iter().all(|&v| v == 0.));
    let count = crate::read_buffer(&d, &q, &s.args, 4).unwrap();
    assert!(u32::from_ne_bytes(count.try_into().unwrap()) > 0);
}

#[test]
#[ignore = "native GPU"]
fn paused_diagnostics_isolate_layers_without_moving_the_bowl() {
    use crate::continuum::render::{BowlQuality, BowlSampling};
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let mut s = Bowl::new(&d, Config::for_hz(1000).unwrap().with_spacing(0.002));
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let sampling = BowlSampling {
        contact_msaa: false,
        ..BowlQuality::Fast.into()
    };
    let mut r = Renderer::bowl_with_quality(&d, 256, 256, format, sampling);
    let target = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 256,
            height: 256,
            depth_or_array_layers: 1,
        },
        dimension: wgpu::TextureDimension::D2,
        mip_level_count: 1,
        sample_count: 1,
        format,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let pixels = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256 * 256 * 4,
        usage: Usage::COPY_SRC | Usage::COPY_DST,
        mapped_at_creation: false,
    });
    let mut previous = None;
    let mut draw = |s: &Bowl, u: Controls, r: &Renderer| {
        s.controls(&q, u);
        let mut e = d.create_command_encoder(&Default::default());
        let key = (u.mesh_settings(), s.screen.is_some());
        if previous != Some(key) {
            s.reconstruct(&mut e);
            previous = Some(key);
        }
        s.draw(
            &q,
            &mut e,
            r,
            &target.create_view(&Default::default()),
            RenderSettings {
                camera: Camera {
                    tilt: 0.6,
                    yaw: 0.5,
                    zoom: 1.55,
                },
                aspect: 1.,
                temperature: false,
            },
        );
        e.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::ImageCopyBuffer {
                buffer: &pixels,
                layout: wgpu::ImageDataLayout {
                    bytes_per_row: Some(1024),
                    ..Default::default()
                },
            },
            target.size(),
        );
        q.submit(Some(e.finish()));
        let args = crate::read_buffer(&d, &q, &s.args, 20).unwrap();
        let args: &[u32] = bytemuck::cast_slice(&args);
        assert_eq!(args[4], 0, "vertex overflow");
        (
            args[0]
                + s.kernel_draw().map_or(0, |mesh| mesh.index_count())
                + s.skillet.range(s.controls.get().visuals).len() as u32
                + if s.controls.get().visuals.enabled(Effect::Spoon) {
                    s.spoon.index_count
                } else {
                    0
                },
            crate::read_buffer(&d, &q, &pixels, pixels.size()).unwrap(),
        )
    };

    let mut e = d.create_command_encoder(&Default::default());
    s.tick(&mut e);
    q.submit(Some(e.finish()));
    let before = s.read(&d, &q).unwrap();
    let film = read_coating(&s, &d, &q);
    let u = Controls::default();
    let mut render = |u| draw(&s, u, &r);
    let (count, original) = render(u);
    let mut culled = u;
    culled.visuals.set(Effect::KernelCulling, true);
    let mut unculled = u;
    unculled.visuals.set(Effect::KernelCulling, false);
    assert_eq!(culled.mesh_settings(), unculled.mesh_settings());
    assert!(render(culled).1 == render(unculled).1);
    for effect in [
        Effect::Shadows,
        Effect::SoftShadows,
        Effect::Specular,
        Effect::Reflections,
        Effect::Lighting,
        Effect::ContactFilm,
        Effect::Transmission,
        Effect::TableTexture,
        Effect::CastIron,
    ] {
        let mut edited = u;
        edited.visuals.set(effect, false);
        assert_eq!(edited.mesh_settings(), u.mesh_settings());
        let (new_count, image) = render(edited);
        assert_eq!(count, new_count);
        assert!(image != original, "{effect:?} had no effect");
    }
    assert!(render(u).1 == original);
    let mut empty = u;
    for layer in [
        Effect::Kernels,
        Effect::Fluid,
        Effect::LooseDrops,
        Effect::Spoon,
        Effect::Bowl,
        Effect::Table,
        Effect::Webs,
        Effect::Strands,
    ] {
        empty.visuals.set(layer, false);
    }
    let (zero, clear) = render(empty);
    assert_eq!(zero, 0);
    assert!(
        clear
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel == &clear[..4])
    );
    for layer in [
        Effect::Kernels,
        Effect::Fluid,
        Effect::Spoon,
        Effect::Bowl,
        Effect::Table,
    ] {
        let mut solo = empty;
        solo.visuals.set(layer, true);
        let (n, image) = render(solo);
        assert!(n > 0 && n < count && image != clear, "{layer:?} missing");
        if matches!(layer, Effect::Bowl | Effect::Table) {
            let (own, other) = if layer == Effect::Bowl {
                (Effect::CastIron, Effect::TableTexture)
            } else {
                (Effect::TableTexture, Effect::CastIron)
            };
            solo.visuals.set(other, false);
            assert!(render(solo).1 == image, "{other:?} leaked onto {layer:?}");
            solo.visuals.set(own, false);
            assert!(render(solo).1 != image, "{own:?} did not affect {layer:?}");
        }
    }
    let mut food = empty;
    food.visuals.set(Effect::Kernels, true);
    food.visuals.set(Effect::KernelCulling, true);
    let mut hidden = |mut controls: Controls| {
        let image = render(controls).1;
        let rx = s.render_telemetry(&d, &q);
        d.poll(wgpu::Maintain::Wait);
        let hidden = rx.recv().unwrap().culled.unwrap();
        controls.visuals.set(Effect::KernelCulling, false);
        assert!(image == render(controls).1);
        hidden
    };
    let behind_corn = hidden(food);
    food.visuals.set(Effect::Fluid, true);
    let under_cheese = hidden(food);
    assert!(
        under_cheese > behind_corn && under_cheese < s.config.kernels,
        "{under_cheese} vs {behind_corn}"
    );
    let mut full = u;
    full.visuals.set(Effect::Refit, false);
    full.visuals.set(Effect::CoarseKernels, false);
    assert!(render(full).0 > count);
    assert!(s.mesh_tick.get().is_none());
    assert_eq!(render(u).0, count);
    assert!(s.mesh_tick.get().is_some());
    assert!(s.set_screen_fluid(&d, &q, true));
    assert!(s.mesh_tick.get().is_none());
    let projected = draw(&s, u, &r).1;
    assert!(projected != original && projected != clear);
    assert!(draw(&s, u, &r).1 == projected);
    assert!(draw(&s, empty, &r).1 == clear);
    assert!(draw(&s, u, &r).1 == projected);
    // A paused view can advance the opening without rebuilding the scene.
    let still = Controls {
        temporal: false,
        ..u
    };
    let full_color = draw(&s, still, &r).1;
    r.set_intro_time(0.);
    let wire = draw(&s, still, &r).1;
    assert!(
        wire.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] == p[1] && p[1] == p[2])
    );
    assert!(wire.as_chunks::<4>().0.iter().any(|p| p[0] > 220));
    assert_eq!(&wire[..4], &[0, 0, 0, 255]);
    r.set_intro_time(2.5);
    let midway = draw(&s, still, &r).1;
    assert!(midway.as_chunks::<4>().0.iter().any(|p| p[0] > p[2]));
    assert_eq!(&midway[..4], &[0, 0, 0, 255]);
    r.set_intro_time(5.);
    assert!(draw(&s, still, &r).1 == full_color);
    assert!(s.set_screen_fluid(&d, &q, false));
    assert!(draw(&s, u, &r).1 == original);
    assert_eq!(s.read(&d, &q).unwrap(), before);
    assert_eq!(read_coating(&s, &d, &q), film);
}

#[test]
#[ignore = "native GPU"]
fn corn_occlusion_uses_current_camera_and_all_samples() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            kernels: 10,
            dry: true,
            ..Config::default()
        },
    );
    // Nine overlapping foreground kernels cover the tenth from above.
    // Without touching physics or reconstructing, turn to see it edge-on.
    let mut food = Vec::new();
    for i in 0..10 {
        let p = if i == 9 {
            Vec3::Z * 0.025
        } else {
            Vec3::new((i % 3) as f32 - 1., (i / 3) as f32 - 1., 0.) * 0.0056 + Vec3::Z * 0.058
        };
        for side in [-1., 1.] {
            let mut proxy = Particle::new(p + Vec3::X * (side * 0.00155), 0.00355);
            proxy.wet[1] = 1.;
            food.push(proxy);
        }
    }
    q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&food));
    let mut u = Controls::default();
    for id in [Effect::Spoon, Effect::Table, Effect::Bowl] {
        u.visuals.set(id, false);
    }
    u.visuals.set(Effect::KernelCulling, true);
    s.controls(&q, u);
    let mut e = d.create_command_encoder(&Default::default());
    s.reconstruct(&mut e);
    q.submit(Some(e.finish()));

    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let r = Renderer::bowl(&d, 513, 511, format);
    let target = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 513,
            height: 511,
            depth_or_array_layers: 1,
        },
        dimension: wgpu::TextureDimension::D2,
        mip_level_count: 1,
        sample_count: 1,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let hidden = |tilt| {
        let mut e = d.create_command_encoder(&Default::default());
        s.draw(
            &q,
            &mut e,
            &r,
            &view,
            RenderSettings {
                camera: Camera {
                    tilt,
                    zoom: 4.,
                    yaw: 0.,
                },
                aspect: 513. / 511.,
                temperature: false,
            },
        );
        q.submit(Some(e.finish()));
        let rx = s.render_telemetry(&d, &q);
        d.poll(wgpu::Maintain::Wait);
        rx.recv().unwrap().culled.unwrap()
    };
    assert_eq!(hidden(0.), 1);
    assert_eq!(hidden(1.5), 0);
    assert_eq!(hidden(0.), 1);
}

fn shading_vertices(bytes: &[u8]) -> Vec<[f32; 11]> {
    bytes
        .as_chunks::<{ BOWL_VERTEX_BYTES as usize }>()
        .0
        .iter()
        .map(|v| bytemuck::pod_read_unaligned(&v[..44]))
        .collect()
}

fn read_pull_mesh(s: &Bowl, d: &Device, q: &Queue) -> Vec<[f32; 11]> {
    let args = crate::read_buffer(d, q, &s.args, 20).unwrap();
    let args: &[u32] = bytemuck::cast_slice(&args);
    assert_eq!(args[4], 0);
    assert!(args[0].is_multiple_of(3));
    if args[0] == 0 {
        return Vec::new();
    }
    let bytes = crate::read_buffer(d, q, &s.vertices, args[0] as u64 * BOWL_VERTEX_BYTES).unwrap();
    let mesh = shading_vertices(&bytes);
    for v in &mesh {
        assert!(v.iter().all(|c| c.is_finite()));
        assert!(v[10] > 0.);
        assert!((Vec3::from_slice(&v[3..]).length() - 1.).abs() < 0.001);
    }
    mesh
}

fn draw_fluid_patch(s: &Bowl, d: &Device, q: &Queue, patch: &[Particle]) {
    q.write_buffer(&s.particles, 0, bytemuck::cast_slice(patch));
    let n = patch.len() as u32;
    assert!(n <= s.cheese);
    let params = Params::new(s.config, n, n, s.controls.get());
    q.write_buffer(&s.params, 0, bytemuck::bytes_of(&params));
    let mut e = d.create_command_encoder(&Default::default());
    e.clear_buffer(&s.args, 0, None);
    e.clear_buffer(&s.field, 0, None);
    {
        let mut pass = e.begin_compute_pass(&Default::default());
        pass.set_bind_group(0, &s.surface.group, &[]);
        s.surface.dispatch(&mut pass, "splat", n);
        for stage in ["filterSurface", "cells", "faces"] {
            s.surface.dispatch(&mut pass, stage, s.config.field_size());
        }
    }
    q.submit(Some(e.finish()));
}

#[test]
#[ignore = "native GPU"]
fn spilled_cheese_has_the_same_surface_across_and_beyond_the_grid_edge() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::for_hz(400).unwrap().with_spacing(0.002));
    let patch = |x: f32, y: f32| {
        let center = Vec3::new(x, y, COUNTER_Z + 0.0009);
        let drops = (0..80)
            .map(|i| {
                let offset = Vec3::new(
                    (i % 8) as f32 - 3.5,
                    (i / 8 % 5) as f32 - 2.,
                    (i / 40) as f32,
                );
                Particle::new(center + 0.002 * offset, 0.0009)
            })
            .collect::<Vec<_>>();
        draw_fluid_patch(&s, &d, &q, &drops);
        read_pull_mesh(&s, &d, &q)
            .into_iter()
            .map(|v| (Vec3::from_slice(&v) - center, Vec3::from_slice(&v[3..])))
            .collect::<Vec<_>>()
    };
    let reference = patch(0., 0.);
    assert!(!reference.is_empty());
    for (x, y) in [(0.108, 0.), (-0.112, 0.112), (0.154, -0.222)] {
        let mesh = patch(x, y);
        assert_eq!(mesh.len(), reference.len(), "spill at {x}, {y}");
        for (p, n) in &reference {
            assert!(
                mesh.iter()
                    .any(|(q, m)| p.distance(*q) < 0.000002 && n.distance(*m) < 0.003),
                "missing or reshaped vertex {p:?} at {x}, {y}"
            );
        }
    }
    let mut controls = Controls::default();
    controls.visuals.set(Effect::LooseDrops, false);
    s.controls(&q, controls);
    assert!(patch(0.154, -0.222).is_empty());
}

#[test]
#[ignore = "native GPU"]
fn fluid_normals_follow_a_drop_across_a_voxel_without_smoothing() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    for spacing in [0.002, 0.003] {
        let s = Bowl::new(
            &d,
            Config {
                tensile: true,
                spacing,
                ..Default::default()
            },
        );
        // A grid-aligned lone parcel must still clear the filtered isovalue.
        let drop = Particle::new(Vec3::new(0.020, 0.022, 0.014), 0.45 * spacing);
        draw_fluid_patch(&s, &d, &q, &[drop]);
        assert!(!read_pull_mesh(&s, &d, &q).is_empty());

        let mut controls = Controls::default();
        for effect in [
            Effect::DensityFilter,
            Effect::SmoothNormals,
            Effect::Relaxation,
        ] {
            controls.visuals.set(effect, false);
        }
        s.controls(&q, controls);
        // Coincident parcels make a radial field strong enough to survive
        // every sub-voxel phase. Lighting should follow each vertex's radius
        // even when an edge crossing appears or disappears near a corner.
        for step in 0..=16 {
            let center = Vec3::new(0.020 + 0.002 * step as f32 / 16., 0.0225, 0.014);
            let parcel = Particle::new(center, 0.45 * spacing);
            draw_fluid_patch(&s, &d, &q, &[parcel; 4]);
            let mesh = read_pull_mesh(&s, &d, &q);
            assert!(!mesh.is_empty());
            for v in mesh {
                let radial = (Vec3::from_slice(&v) - center).normalize();
                let normal = Vec3::from_slice(&v[3..]);
                assert!(
                    normal.dot(radial) > 0.94,
                    "spacing {spacing}, step {step}, expected {radial:?}, got {normal:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "native GPU"]
fn refit_follows_current_parcels_and_only_reuses_compatible_meshes() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    for (hz, spacing, interval) in [(1000, 0.003, 8u64), (400, 0.002, 3)] {
        let config = Config {
            tensile: true,
            spacing,
            ..Config::for_hz(hz).unwrap()
        };
        check_refit(&d, &q, config, interval);
    }
}

fn check_refit(d: &Device, q: &Queue, config: Config, interval: u64) {
    let s = Bowl::new(d, config);
    let (mut particles, _) = seed(config);
    // Pack the fixture into a clump. A single row at 2 mm spacing can
    // fall below the surface isovalue everywhere.
    for (i, p) in particles.iter_mut().enumerate() {
        let site = Vec3::new((i % 3) as f32, (i / 3 % 3) as f32, (i / 9) as f32);
        *p = Particle::new(
            Vec3::Z * 0.075 + site * config.spacing,
            0.45 * config.spacing,
        );
    }
    q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&particles));
    let render = || {
        let mut e = d.create_command_encoder(&Default::default());
        s.reconstruct(&mut e);
        q.submit(Some(e.finish()));
        let args = crate::read_buffer(d, q, &s.args, 32).unwrap();
        let args: &[u32] = bytemuck::cast_slice(&args);
        assert_eq!(args[4], 0);
        assert!(args[0] > args[5] && args[5] > 0);
        crate::read_buffer(d, q, &s.vertices, u64::from(args[5]) * BOWL_VERTEX_BYTES).unwrap()
    };
    let first = shading_vertices(&render());
    for tick in 1..interval {
        for p in &mut particles {
            p.position[0] += 0.0003;
        }
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&particles));
        q.write_buffer(&s.motor, 21 * 4, bytemuck::bytes_of(&(tick as f32)));
        s.frame.set(s.frame.get().next());
        let bytes = render();
        let mesh = shading_vertices(&bytes);
        assert_eq!(first.len(), mesh.len());
        for (i, (base, v)) in first.iter().zip(&mesh).enumerate() {
            assert!((v[0] - base[0] - 0.0003 * tick as f32).abs() < 1e-7);
            assert_eq!(base[1..], v[1..]);
            let offset = i * BOWL_VERTEX_BYTES as usize + 44;
            let back: u16 = bytemuck::pod_read_unaligned(&bytes[offset..offset + 2]);
            assert_eq!(back, 16384 - 150);
        }
        assert_eq!(s.mesh_tick.get().unwrap().built, 0);
        assert_eq!(render(), bytes, "paused rebuild");
    }
    s.frame.set(s.frame.get().next());
    q.write_buffer(&s.motor, 21 * 4, bytemuck::bytes_of(&(interval as f32)));
    // Hold still on the remesh tick. Motion still spans just one tick.
    let rebuilt = render();
    for v in rebuilt.as_chunks::<{ BOWL_VERTEX_BYTES as usize }>().0 {
        let back: [u16; 4] = bytemuck::pod_read_unaligned(&v[44..]);
        assert_eq!(back[..3], [16384; 3]);
    }
    assert_eq!(s.mesh_tick.get().unwrap().built, interval);
    // At a slower draw cadence, holding the old shading for a second
    // draw would overshoot the rebuild interval.
    let stride = interval / 2 + 1;
    for _ in 0..stride {
        s.frame.set(s.frame.get().next());
    }
    let tick = interval + stride;
    q.write_buffer(&s.motor, 21 * 4, bytemuck::bytes_of(&(tick as f32)));
    let refreshed = render();
    assert_eq!(s.mesh_tick.get().unwrap().built, tick);
    assert_eq!(render(), refreshed, "paused after a batched frame");
    s.controls(
        q,
        Controls {
            points: true,
            ..Default::default()
        },
    );
    // Diagnostic draws bypass the surface cache.
    let mut e = d.create_command_encoder(&Default::default());
    s.reconstruct(&mut e);
    q.submit(Some(e.finish()));
    assert!(s.mesh_tick.get().is_none());
    s.controls(q, Controls::default());
    render();
    s.reset(q);
    assert!(s.mesh_tick.get().is_none());
}

#[test]
#[ignore = "native GPU"]
fn fluid_motion_tracks_slip_and_rejects_mixing_or_stale_samples() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Default::default()
        },
    );
    // The tool stays fixed. Velocities are zero and previous substep
    // positions equal current positions, so only render history can match.
    let render = |tick: u32, center: Vec3, split: f32| {
        let clock = (tick * s.config.substeps) as f32;
        q.write_buffer(&s.motor, 21 * 4, bytemuck::bytes_of(&clock));
        let mut patch = Vec::new();
        for side in [-1., 1.] {
            for i in 0..8 {
                let v = Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, (i >> 2) as f32);
                patch.push(Particle::new(
                    center + (v - 0.5) * 0.003 + side * split * Vec3::X,
                    0.00135,
                ));
            }
        }
        draw_fluid_patch(&s, &d, &q, &patch);
        let args = crate::read_buffer(&d, &q, &s.args, 20).unwrap();
        let args: &[u32] = bytemuck::cast_slice(&args);
        assert_eq!(args[4], 0);
        assert!(args[0] > 0);
        let bytes =
            crate::read_buffer(&d, &q, &s.vertices, args[0] as u64 * BOWL_VERTEX_BYTES).unwrap();
        let mut motion: Vec<[u16; 4]> = bytes
            .as_chunks::<{ BOWL_VERTEX_BYTES as usize }>()
            .0
            .iter()
            .map(|v| bytemuck::pod_read_unaligned(&v[44..]))
            .collect();
        motion.sort_unstable();
        motion
    };
    let start = Vec3::new(-0.01, 0.02, 0.110);
    let sliding = start + Vec3::new(0.003, -0.002, -0.004);
    let falling = sliding - Vec3::Z * 0.044;
    assert!(render(0, start, 0.).iter().all(|v| v[0] == 0));
    let moved = render(1, sliding, 0.);
    // The vector points from the new position back to the old one.
    for v in &moved {
        assert!(
            v[0].abs_diff(14884) <= 1
                && v[1].abs_diff(17384) <= 1
                && v[2].abs_diff(18384) <= 1
                && v[3] == 0xffff,
            "{v:?}"
        );
    }
    assert_eq!(render(1, sliding, 0.), moved);
    // 44 mm exceeds the single-tick range. Two-tick frames encode half.
    for v in render(3, falling, 0.) {
        assert!(
            v[0] == 49152 && v[2].abs_diff(27384) <= 1 && v[3] == 0xffff,
            "{v:?}"
        );
    }
    assert!(render(6, falling, 0.002).iter().all(|v| v[0] == 0));
    // Two clumps arrive from opposite sides. A zero mean displacement
    // alone would incorrectly tell the filter that the fluid stood still.
    let mixed = render(7, falling, 0.);
    assert!(mixed.iter().all(|v| v[0] == 16384 && v[3] == 0xff00));
}

#[test]
#[ignore = "native GPU"]
fn spoon_translation_preserves_the_lifted_surface_and_stationary_bed() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Default::default()
        },
    );
    // Identical clumps, one above the spoon and one resting in the bowl.
    // A subcell displacement crossing a cell boundary used to reshape
    // the lifted clump and change its highlights despite rigid translation.
    let draw = |shift: Vec3| {
        let tool = Vec3::new(0., 0., 0.060) + shift;
        q.write_buffer(
            &s.motor,
            0,
            bytemuck::cast_slice(&tool.extend(0.).to_array()),
        );
        let mut patch = Vec::new();
        for center in [tool + Vec3::Z * 0.008, Vec3::new(0., 0., 0.014)] {
            for k in 0..8 {
                let offset = Vec3::new((k & 1) as f32, ((k >> 1) & 1) as f32, (k >> 2) as f32);
                patch.push(Particle::new(center + (offset - 0.5) * 0.003, 0.00135));
            }
        }
        draw_fluid_patch(&s, &d, &q, &patch);
        let mut mesh = read_pull_mesh(&s, &d, &q);
        assert!(mesh.iter().any(|v| v[2] > 0.05));
        assert!(mesh.iter().any(|v| v[2] < 0.02));
        for vertex in &mut mesh {
            if vertex[2] > 0.05 {
                let local = Vec3::from_slice(vertex) - shift;
                vertex[..3].copy_from_slice(&local.to_array());
            }
        }
        mesh
    };
    let before = draw(Vec3::ZERO);
    let after = draw(Vec3::new(0.0014, -0.0007, 0.0032));
    assert_eq!(before.len(), after.len());
    for v in before {
        assert!(
            after.iter().any(
                |w| Vec3::from_slice(&v).distance(Vec3::from_slice(w)) < 0.000002
                    && Vec3::from_slice(&v[3..]).distance(Vec3::from_slice(&w[3..])) < 0.002
            ),
            "moved or reshaped surface {v:?}"
        );
    }
}

// Render one straight strand in air. Isolate the mesh pass so no other
// particle can cover an open end or contribute triangles across a tear.
struct TestPull {
    span: f32,
    damage: f32,
    broken: bool,
    slot: usize,
}
impl TestPull {
    fn write(&self, s: &Bowl, q: &Queue, owner: u32, tick: u32, offset: Vec3) {
        let Self {
            span,
            damage,
            broken,
            slot,
        } = *self;
        let at = |t: f32| Vec3::new((t - 0.5) * span, 0.04, 0.10) + offset;
        let pair = [0., 1.].map(|t| Particle::new(at(t), 0.00135));
        q.write_buffer(
            &s.particles,
            owner as u64 * size_of::<Particle>() as u64,
            bytemuck::cast_slice(&pair),
        );
        let mut link = [0f32; 12];
        link[0] = f32::from_bits(owner + 2); // one-based destination
        link[5] = damage;
        link[6] = if broken {
            -0.11
        } else {
            0.5 + tick as f32 / 60.
        };
        let mut slots = [[0f32; 12]; 3];
        slots[slot] = link;
        q.write_buffer(
            &s.links,
            owner as u64 * 3 * 48,
            bytemuck::cast_slice(&slots),
        );
        let knots: [[f32; 4]; 5] =
            std::array::from_fn(|i| at((i + 1) as f32 / 6.).extend(0.).to_array());
        q.write_buffer(
            &s.threads,
            (3 * owner as u64 + slot as u64) * 160,
            bytemuck::cast_slice(&knots),
        );
    }

    fn draw(&self, s: &Bowl, d: &Device, q: &Queue, tick: u32, offset: Vec3) {
        let clock = (tick * s.config.substeps) as f32;
        q.write_buffer(&s.motor, 21 * 4, bytemuck::bytes_of(&clock));
        self.write(s, q, 0, tick, offset);
        let mut encoder = d.create_command_encoder(&Default::default());
        encoder.clear_buffer(&s.args, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.surface.group, &[]);
            s.surface.dispatch(&mut pass, "selectPulls", s.cheese * 3);
            s.surface.dispatch(&mut pass, "filaments", 64);
        }
        q.submit(Some(encoder.finish()));
    }
}

#[test]
#[ignore = "native GPU"]
fn strand_motion_follows_both_lobes_and_rejects_unrelated_history() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Default::default()
        },
    );
    let mut pull = TestPull {
        span: 0.060,
        damage: 0.,
        broken: false,
        slot: 1,
    };
    let draw = |pull: &TestPull, tick, offset| {
        pull.draw(&s, &d, &q, tick, offset);
        let n = read_pull_mesh(&s, &d, &q).len();
        assert!(n > 0);
        let bytes = crate::read_buffer(&d, &q, &s.vertices, n as u64 * BOWL_VERTEX_BYTES).unwrap();
        let mut result: Vec<[u16; 4]> = bytes
            .as_chunks::<{ BOWL_VERTEX_BYTES as usize }>()
            .0
            .iter()
            .map(|v| bytemuck::pod_read_unaligned(&v[44..]))
            .collect();
        result.sort_unstable(); // Atomic allocation order varies.
        result
    };
    let shift = Vec3::new(0., 0.001, 0.002);
    let fresh = draw(&pull, 0, Vec3::ZERO);
    assert!(fresh.iter().all(|v| v[0] == 0));
    let step = draw(&pull, 1, shift);
    for branch in [1, 2] {
        assert!(step.iter().any(|v| v[3] == branch));
    }
    // The old surface is 1 mm back and 2 mm below, in two-micron units.
    for v in &step {
        assert!(
            v[0].abs_diff(16384) <= 2 && v[1].abs_diff(15884) <= 2 && v[2].abs_diff(15384) <= 2,
            "{v:?}"
        );
    }
    assert_eq!(draw(&pull, 1, shift), step);
    let double = draw(&pull, 3, 3. * shift);
    assert!(
        double
            .iter()
            .all(|v| v[0] & 32768 != 0 && v[2].abs_diff(14384) <= 2)
    );
    // The adaptive ring count changes, but matched points still move back.
    pull.span = 0.032;
    let shorter = draw(&pull, 4, 4. * shift);
    assert_ne!(shorter.len(), step.len());
    assert!(shorter.iter().any(|v| v[0] > 16384 && v[2] < 16384));
    pull.slot = 0;
    assert!(draw(&pull, 5, 4. * shift).iter().all(|v| v[0] == 0));
    assert!(draw(&pull, 8, 4. * shift).iter().all(|v| v[0] == 0));
    pull.broken = true;
    assert!(draw(&pull, 9, 4. * shift).iter().all(|v| v[0] == 0));

    // One worker now drains two pulls. Replacing the second link must
    // reject its old motion even when the first one kept its history.
    pull.broken = false;
    let mut other = TestPull { slot: 1, ..pull };
    let gap = Vec3::Y * 0.01;
    other.write(&s, &q, 2, 10, gap);
    draw(&pull, 10, Vec3::ZERO);
    other.slot = 0;
    other.write(&s, &q, 2, 11, gap + shift);
    let pair = draw(&pull, 11, shift);
    assert!(pair.iter().any(|v| v[3] == 1 && v[0] != 0));
    assert!(pair.iter().any(|v| v[3] == 5));
    assert!(pair.iter().filter(|v| v[3] >= 5).all(|v| v[0] == 0));
}

#[test]
#[ignore = "native GPU"]
fn strand_mesh_necks_caps_both_ends_and_leaves_a_gap_on_rupture() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Config::default()
        },
    );
    let render = |span: f32, damage: f32, broken: bool, slot: usize| {
        TestPull {
            span,
            damage,
            broken,
            slot,
        }
        .draw(&s, &d, &q, 0, Vec3::ZERO);
        let mesh = read_pull_mesh(&s, &d, &q);
        for sign in [-1., 1.] {
            assert!(
                mesh.iter()
                    .any(|v| v[0] * sign > 0.5 * span && v[3] * sign > 0.9)
            );
        }
        mesh
    };
    let neck = |mesh: &[[f32; 11]], span: f32| {
        mesh.iter()
            .filter(|v| (v[0] / span + 1. / 12.).abs() < 0.05)
            .map(|v| v[10])
            .reduce(f32::min)
            .unwrap()
    };
    let short = render(0.030, 0., false, 0);
    let stretched = render(0.060, 0., false, 0);
    let damaged = render(0.060, 0.95, false, 0);
    assert!(neck(&stretched, 0.060) < neck(&short, 0.030));
    assert!(neck(&damaged, 0.060) < 0.65 * neck(&stretched, 0.060));
    // The second material orientation makes a broad ribbon. At full
    // extension its fine branch separates tangibly from the main pull.
    let ribbon = render(0.060, 0., false, 1);
    let mut slice: Vec<_> = ribbon
        .iter()
        .filter(|v| (v[0] + 0.008).abs() < 0.0005)
        .map(|v| v[1])
        .collect();
    slice.sort_by(f32::total_cmp);
    assert!(
        slice
            .windows(2)
            .any(|w| w[0] < 0.04 && w[1] > 0.04 && w[1] - w[0] > 0.0008)
    );
    let pieces = render(0.060, 1., true, 1);
    // The skipped segment spans x = -10 to 0 mm. Only its end caps
    // may extend into the gap. Check triangles, not just vertex positions.
    for triangle in pieces.as_chunks::<3>().0 {
        assert!(triangle.iter().all(|v| v[0] < -0.008) || triangle.iter().all(|v| v[0] > -0.002));
    }
    assert!(
        pieces
            .iter()
            .any(|v| v[0] > -0.010 && v[0] < -0.008 && v[3] > 0.9)
    );
    assert!(
        pieces
            .iter()
            .any(|v| v[0] < 0. && v[0] > -0.002 && v[3] < -0.9)
    );
}

#[test]
#[ignore = "native GPU"]
fn strand_web_requires_an_intact_shared_root() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Config::default()
        },
    );
    // Parallel pulls from 0 to 1 and 2 to 3. Only the short link from 0
    // to 2 can support a film. Reuse scratch across all the redraws.
    let render = |age: Option<f32>, time: f32, root_gap: f32, end_gap: f32, controls: Controls| {
        s.controls(&q, controls);
        let at = |i: usize| {
            Vec3::new(
                if i.is_multiple_of(2) { -0.03 } else { 0.03 },
                0.04 + [0., 0., root_gap, end_gap][i],
                0.10,
            )
        };
        let particles = [0, 1, 2, 3].map(|i| Particle::new(at(i), 0.00135));
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&particles));
        let mut links = [[0f32; 12]; 7];
        for (i, active) in [(0, 0.5), (2, time)] {
            links[3 * i][0] = f32::from_bits(i as u32 + 2);
            links[3 * i][6] = active;
            let knots: [[f32; 4]; 5] = std::array::from_fn(|j| {
                at(i)
                    .lerp(at(i + 1), (j + 1) as f32 / 6.)
                    .extend(0.)
                    .to_array()
            });
            q.write_buffer(&s.threads, 3 * i as u64 * 160, bytemuck::cast_slice(&knots));
        }
        if let Some(age) = age {
            links[1][0] = f32::from_bits(3);
            links[1][3] = age;
        }
        q.write_buffer(&s.links, 0, bytemuck::cast_slice(&links));
        let mut encoder = d.create_command_encoder(&Default::default());
        encoder.clear_buffer(&s.args, 0, None);
        encoder.clear_buffer(&s.field, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.surface.group, &[]);
            s.surface.dispatch(&mut pass, "splat", 4);
            // One workgroup must drain both pulls before the web lookup.
            s.surface.dispatch(&mut pass, "selectPulls", 7);
            s.surface.dispatch(&mut pass, "filaments", 64);
        }
        // Ignore the strand bodies. Read just the film geometry.
        encoder.clear_buffer(&s.args, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.surface.group, &[]);
            s.surface.dispatch(&mut pass, "selectWebs", 7);
            s.surface.dispatch(&mut pass, "webs", 64);
        }
        q.submit(Some(encoder.finish()));
        read_pull_mesh(&s, &d, &q)
    };
    let attached = Some(0.5);
    let normal = Controls::default();
    let web = render(attached, 0.5, 0.003, 0.003, normal);
    let mut solo = normal;
    solo.visuals.set(Effect::Strands, false);
    let sheet = render(attached, 0.5, 0.003, 0.003, solo);
    assert_eq!(sheet.len(), web.len());
    // The free edge arches toward the attachment in the middle.
    assert!(web.iter().all(|v| v[0] < -0.006));
    assert!(web.iter().any(|v| v[0] > -0.011));
    let middle: Vec<_> = web
        .iter()
        .filter(|v| (v[1] - 0.0415).abs() < 0.0001)
        .collect();
    assert!(!middle.is_empty() && middle.iter().all(|v| v[0] < -0.016));
    assert!(render(attached, -0.11, 0.003, 0.003, normal).is_empty());
    assert!(render(None, 0.5, 0.003, 0.003, normal).is_empty());
    assert!(render(Some(0.), 0.5, 0.003, 0.003, normal).is_empty());
    assert!(render(attached, 0.5, 0.009, 0.009, normal).is_empty());
    assert!(render(attached, 0.5, 0.003, -0.009, normal).is_empty());
    assert!(
        render(
            attached,
            0.5,
            0.003,
            0.003,
            Controls {
                points: true,
                ..normal
            }
        )
        .is_empty()
    );
    let thermal = render(
        attached,
        0.5,
        0.003,
        0.003,
        Controls {
            thermal_view: true,
            ..normal
        },
    );
    assert_eq!(thermal.len(), web.len());
    assert!(thermal.iter().all(|v| v[9] == 0.4));
}

#[test]
fn reference_pull_rises_settles_and_loops() {
    let mut last = Pose::default();
    for frame in 0..=720 {
        let t = frame as f32 / 60.;
        let pose = trace("pull", t);
        if frame <= 183 {
            assert_eq!(pose, trace("scoop", t));
        }
        assert!(pose.center.distance(last.center) < 0.0016);
        assert!((pose.pitch - last.pitch).abs() < 0.055);
        last = pose;
    }
    assert_eq!(last, Pose::default());
    // Spoon neck at the peak and in the lowered hold, 2.5 and 4.5 s
    // after the matched interval starts.
    assert!((trace("pull", 5.55).center.z - 0.0622).abs() < 1e-6);
    assert!((trace("pull", 7.55).center.z - 0.0478).abs() < 1e-6);
    assert!(trace("pull", 8.55).center.z > 0.049);
}

#[test]
#[ignore = "native GPU"]
fn strand_damage_relaxes_but_creeps_and_never_heals() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Default::default()
        },
    );
    // Isolate the history step from extraction and motion.
    s.controls(
        &q,
        Controls {
            elasticity: 0.,
            ..Default::default()
        },
    );
    let damage_increment = |length: f32, rest: f32| {
        let particles = [0., length].map(|x| Particle::new(Vec3::new(x, 0., 0.075), 0.00135));
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&particles));
        let mut link = [0f32; 12];
        link[0] = f32::from_bits(2);
        link[2] = rest;
        link[3] = 1.;
        link[5] = 0.25;
        link[6] = 0.5;
        link[7] = 0.003;
        q.write_buffer(&s.links, 0, bytemuck::cast_slice(&link));
        let mut e = d.create_command_encoder(&Default::default());
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.physics.group, &[]);
            s.physics.dispatch(&mut pass, "history", s.cheese);
        }
        q.submit(Some(e.finish()));
        let bytes = crate::read_buffer(&d, &q, &s.links, 48).unwrap();
        bytemuck::cast_slice::<u8, f32>(&bytes)[5] - 0.25
    };
    let held = damage_increment(0.045, 0.045);
    let drawn = damage_increment(0.045, 0.019);
    assert!(held > 0. && held < drawn);
    assert_eq!(damage_increment(0.012, 0.045), 0.);
    assert!(damage_increment(0.098, 0.098) > drawn);
}

#[test]
#[ignore = "native GPU"]
fn strand_drapes_over_tilted_lip_in_either_direction() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Default::default()
        },
    );
    let pose = Pose {
        center: Vec3::new(0., 0., 0.083),
        pitch: -0.29,
        yaw: 0.72,
    };
    let mut motor = motor_start();
    motor[..4].copy_from_slice(&pose.center.extend(pose.pitch).to_array());
    motor[12] = pose.yaw;
    q.write_buffer(&s.motor, 0, bytemuck::cast_slice(&motor));
    let render = |reverse: bool, points: bool, tail: f32| {
        s.controls(
            &q,
            Controls {
                pose,
                points,
                ..Default::default()
            },
        );
        let at = |t: f32| {
            let t = if reverse { 1. - t } else { t };
            pose.center + pose.rotation() * Vec3::new(0.012, 0., 0.007 + (tail - 0.007) * t)
        };
        let ends = [0., 1.].map(|t| Particle::new(at(t), 0.00135));
        let knots: [[f32; 4]; 5] =
            std::array::from_fn(|i| at((i + 1) as f32 / 6.).extend(0.).to_array());
        let mut link = [0f32; 12];
        link[0] = f32::from_bits(2);
        link[6] = 0.5;
        link[7] = 0.003;
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&ends));
        q.write_buffer(&s.threads, 0, bytemuck::cast_slice(&knots));
        q.write_buffer(&s.links, 0, bytemuck::cast_slice(&link));
        let mut e = d.create_command_encoder(&Default::default());
        e.clear_buffer(&s.args, 0, None);
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.surface.group, &[]);
            s.surface.dispatch(&mut pass, "selectPulls", 1);
            s.surface.dispatch(&mut pass, "filaments", 64);
        }
        q.submit(Some(e.finish()));
        let vertices = read_pull_mesh(&s, &d, &q);
        assert!(!vertices.is_empty());
        let saved = crate::read_buffer(&d, &q, &s.threads, 80).unwrap();
        assert_eq!(saved.as_slice(), bytemuck::cast_slice::<_, u8>(&knots));
        vertices
            .iter()
            .map(|v| pose.local(Vec3::from_slice(v)))
            .collect::<Vec<_>>()
    };
    for reverse in [false, true] {
        let pull = render(reverse, false, -0.033);
        assert!(pull.iter().any(|p| p.x > 0.018 && p.z > 0.010));
        for p in pull {
            let r2 = (p.x / 0.018).powi(2) + (p.y / 0.026).powi(2);
            assert!(r2 > 0.75 || (p.z - 0.010 * r2).abs() > 0.0005);
        }
    }
    // Raw knots stay visible in the particle diagnostic. A free thread
    // above the spoon should also retain its original path.
    assert!(render(false, true, -0.033).iter().all(|p| p.x < 0.016));
    assert!(render(false, false, 0.038).iter().all(|p| p.x < 0.016));
}

#[test]
#[ignore = "native GPU"]
fn strand_blends_into_a_liquid_surface_and_releases_on_redraw() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(
        &d,
        Config {
            tensile: true,
            ..Default::default()
        },
    );
    // Pull vertically out of a small square of cheese, away from the spoon.
    // The lower endpoint is in the middle of the square, below its skin.
    let at = |t: f32| Vec3::new(0., 0.04, 0.060 + 0.060 * t);
    let mut patch = vec![
        Particle::new(at(0.), 0.00135),
        Particle::new(at(1.), 0.00135),
    ];
    for x in -1..=1 {
        for y in -1..=1 {
            if (x, y) != (0, 0) {
                let offset = Vec3::new(x as f32, y as f32, 0.) * 0.003;
                patch.push(Particle::new(at(0.) + offset, 0.00135));
            }
        }
    }
    let mut link = [0f32; 12];
    link[0] = f32::from_bits(2);
    link[6] = 0.5;
    link[7] = 0.003;
    let knots: [[f32; 4]; 5] =
        std::array::from_fn(|i| at((i + 1) as f32 / 6.).extend(0.).to_array());
    q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&patch));
    q.write_buffer(&s.links, 0, bytemuck::cast_slice(&link));
    q.write_buffer(&s.threads, 0, bytemuck::cast_slice(&knots));

    let render = |pool: bool, thermal_view: bool| {
        s.controls(
            &q,
            Controls {
                thermal_view,
                ..Default::default()
            },
        );
        let mut e = d.create_command_encoder(&Default::default());
        e.clear_buffer(&s.args, 0, None);
        e.clear_buffer(&s.field, 0, None);
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.surface.group, &[]);
            if pool {
                s.surface.dispatch(&mut pass, "splat", patch.len() as u32);
                s.surface.dispatch(&mut pass, "roots", 6);
            }
            s.surface
                .dispatch(&mut pass, "filterSurface", s.config.field_size());
            s.surface
                .dispatch(&mut pass, "cells", s.config.field_size());
            // Skip faces so every measured vertex belongs to the strand.
            s.surface.dispatch(&mut pass, "selectPulls", 1);
            s.surface.dispatch(&mut pass, "filaments", 64);
        }
        q.submit(Some(e.finish()));
        read_pull_mesh(&s, &d, &q)
    };
    let joined = render(true, false);
    // The surface turns the normals upward and supplies its material
    // coordinate and optical depth at the foot. A free ring stays thin.
    let foot = |v: &[f32; 11]| {
        v[2] > 0.061 && v[2] < 0.066 && v[5] > 0.90 && v[9] > 0.237 && v[10] > 0.003
    };
    assert!(joined.iter().any(foot));
    let neck = |v: &&[f32; 11]| (v[2] - 0.090).abs() < 0.002;
    let free: Vec<_> = joined.iter().filter(neck).collect();
    assert!(!free.is_empty());
    assert!(free.iter().all(|v| v[9] < 0.22 && v[10] < 0.001));
    let thermal = render(true, true);
    assert_eq!(thermal.len(), joined.len());
    assert!(thermal.iter().all(|v| v[9] == 0.4));
    let detached = render(false, false);
    assert!(!detached.iter().any(foot));
    assert!(detached.iter().all(|v| v[9] < 0.22));
}

#[test]
#[ignore = "native GPU"]
fn screen_film_requires_visible_cheese_close_in_depth() {
    // Two adjacent patches, viewed from above. Sample only the corn on
    // the left. Move the right patch in depth without moving its outline.
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let r = Renderer::bowl(&d, 512, 256, format);
    let color = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("contact test"),
        size: wgpu::Extent3d {
            width: 512,
            height: 256,
            depth_or_array_layers: 1,
        },
        dimension: wgpu::TextureDimension::D2,
        mip_level_count: 1,
        sample_count: 1,
        format,
        view_formats: &[],
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    });
    let row = storage(&d, 1024, "corn scanline", Usage::empty());
    let render = |height: f32, material: f32, zoom: f32| {
        let mut vertices = vec![];
        let mut patch = |a, b, z, albedo: [f32; 4], thickness| {
            for (x, y) in [
                (a, -0.02),
                (b, -0.02),
                (b, 0.02),
                (b, 0.02),
                (a, 0.02),
                (a, -0.02),
            ] {
                vertices.extend([x, y, z, 0., 0., 1.]);
                vertices.extend(albedo);
                vertices.extend([thickness, 0., 0.]);
            }
        };
        patch(-0.025, 0., 0.03, [1., 0.42, 0.01, 0.38], 0.);
        patch(0., 0.025, height, [1., 0., 0., material], 0.003);
        let vb = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&vertices),
            usage: Usage::VERTEX,
        });
        let args = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&[12u32, 1, 0, 0]),
            usage: Usage::INDIRECT,
        });
        let mut e = d.create_command_encoder(&Default::default());
        r.draw_indirect(
            &q,
            &mut e,
            &color.create_view(&Default::default()),
            RenderSettings {
                camera: Camera {
                    zoom,
                    ..Default::default()
                },
                aspect: 2.,
                temperature: false,
            },
            BowlDraw {
                bulk: None,
                kernels: None,
                spoon: None,
                skillet: None,
                vertices: &vb,
                args: &args,
                wetting: 1.,
                visuals: Visuals::default(),
            },
        );
        e.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &color,
                mip_level: 0,
                aspect: wgpu::TextureAspect::All,
                origin: wgpu::Origin3d { x: 0, y: 128, z: 0 },
            },
            wgpu::ImageCopyBuffer {
                buffer: &row,
                layout: wgpu::ImageDataLayout::default(),
            },
            wgpu::Extent3d {
                width: 256,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        q.submit(Some(e.finish()));
        crate::read_buffer(&d, &q, &row, 1024).unwrap()
    };
    for zoom in [2.5, 5.] {
        let near = render(0.03, 0.24, zoom);
        let far = render(-0.01, 0.24, zoom);
        let steel = render(0.03, 0.16, zoom);
        // Blue transmission rises in the creamy film above golden corn.
        let blue = |line: &[u8], i: usize| i32::from(line[4 * (255 - i) + 2]);
        assert!(blue(&near, 1) > blue(&far, 1) + 25);
        assert!((blue(&far, 1) - blue(&steel, 1)).abs() <= 2);
        assert!((blue(&near, 18) - blue(&far, 18)).abs() <= 2);
    }
}

#[test]
#[ignore = "native GPU"]
fn trivet_edge_stops_a_side_impact_without_launching_the_spill() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::default());
    let edge = Vec3::new(-0.003, -0.094, COUNTER_Z);
    let r = 0.00135;
    // A contact correction pushes the parcel just inside the cork footprint.
    let mut f = Particle::new(edge + Vec3::new(0., 0.00001, r), r);
    f.previous = (edge + Vec3::new(0., -r, r)).extend(1.).to_array();
    q.write_buffer(&s.particles, 0, bytemuck::bytes_of(&f));
    let mut e = d.create_command_encoder(&Default::default());
    {
        let mut pass = e.begin_compute_pass(&Default::default());
        pass.set_bind_group(0, &s.physics.group, &[]);
        s.physics.dispatch(&mut pass, "polish", 64);
    }
    q.submit(Some(e.finish()));
    let (p, _) = s.read(&d, &q).unwrap();
    let contact = p[0].pos() - edge;
    assert!(
        (contact.z - r).abs() < 1e-6 && (contact.y + r).abs() < 1e-6,
        "{contact:?}"
    );
}

#[test]
#[ignore = "native GPU"]
fn trivet_edge_puddle_settles() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    for c in [Config::default(), Config::mobile()] {
        let s = Bowl::new(&d, c);
        let (mut food, n) = seed(c);
        let edge = Vec3::new(-0.003, -0.094, 0.);
        // Drop a small load directly over the rounded front of the cork.
        let count = 9 * 5 * 3;
        for (i, f) in food[..count].iter_mut().enumerate() {
            let xyz = Vec3::new(
                (i % 9) as f32 - 4.,
                ((i / 9) % 5) as f32 - 2.,
                (i / 45) as f32,
            );
            *f = Particle::new(edge + Vec3::Z * 0.022 + xyz * c.spacing, f.position[3]);
        }
        for (i, f) in food[n as usize..][..6].iter_mut().enumerate() {
            let x = (i / 2) as f32 * 0.011 - 0.011 + (i % 2) as f32 * 0.0031 - 0.00155;
            *f = Particle::new(edge + Vec3::new(x, 0., 0.036), f.position[3]);
        }
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&food));
        advance(&s, &d, &q, 0, 150, "rest");
        let mut peak = 0f32;
        // Measure vertical travel in the last substep of each frame.
        // Allow slow settling and rolling, but catch mat-height jumps.
        for i in 150..180 {
            advance(&s, &d, &q, i, i + 1, "rest");
            let (p, m) = s.read(&d, &q).unwrap();
            assert_eq!(m[27].to_bits(), 0);
            let mut near_edge = 0;
            for f in p[..count].iter().chain(&p[n as usize..][..6]) {
                let radius = (f.pos().truncate() - glam::Vec2::new(-0.003, -0.009)).length();
                if (radius - 0.085).abs() < 0.006 {
                    near_edge += 1;
                    peak = peak.max((f.pos().z - f.previous[2]).abs());
                }
            }
            assert!(near_edge > 5, "spill cleared the test area");
        }
        assert!(
            peak < 0.00025,
            "spacing {} peak {} mm",
            c.spacing,
            peak * 1000.
        );
    }
}

#[test]
#[ignore = "native GPU"]
fn wet_steel_supports_cheese_and_transports_it_during_a_cursor_sweep() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    for config in [Config::default(), Config::mobile()] {
        let sim = Bowl::new(&d, config);
        let h = 0.070;
        let r = 0.45 * config.spacing;
        let mut motor = motor_start();
        motor[..4].copy_from_slice(&[0., 0., h, 0.]);
        // Start at full gravity with a parcel touching the underside.
        motor[21] = (config.hz * config.substeps) as f32;
        let bead = Particle::new(Vec3::Z * (h - r - 0.00065), r);
        q.write_buffer(&sim.motor, 0, bytemuck::cast_slice(&motor));
        q.write_buffer(&sim.particles, 0, bytemuck::bytes_of(&bead));
        let move_to = |x, wetting| {
            let u = Controls {
                pose: Pose {
                    center: Vec3::new(x, 0., h),
                    pitch: 0.,
                    yaw: 0.,
                },
                wetting,
                direct_xy: true,
                ..Default::default()
            };
            sim.controls(&q, u);
            let mut e = d.create_command_encoder(&Default::default());
            sim.tick(&mut e);
            q.submit(Some(e.finish()));
            let (p, m) = sim.read(&d, &q).unwrap();
            assert_eq!(m[27].to_bits(), 0);
            assert_eq!(m[0], x);
            p[0].pos() - Vec3::from_slice(&m)
        };
        for i in 0..12 {
            let local = move_to(i as f32 * 0.002, 1.);
            assert!(
                local.x.abs() < 0.002 && (local.z + r + 0.00065).abs() < 0.0003,
                "{local:?}"
            );
        }
        for _ in 0..4 {
            move_to(0.022, 0.);
        }
        assert!(move_to(0.022, 0.).z < -0.015);
    }
}
