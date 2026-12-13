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
        for pair in p[m as usize..].chunks_exact(2) {
            assert!((pair[0].pos().distance(pair[1].pos()) - 0.0031).abs() < 1e-7);
        }
    }
    assert_eq!(n, 5556);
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
fn advance(sim: &Bowl, d: &Device, q: &Queue, start: u32, end: u32, scene: &str) {
    for i in start..end {
        sim.controls(
            q,
            Controls {
                pose: trace(scene, i as f32 / 60.),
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
            .chunks_exact(40)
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
fn resting_bowl_does_not_chatter_between_projections() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    // An even number of substeps can hide a two-cycle in rendered frames.
    // Check both parities, and measure the last substep before velocity smoothing.
    for substeps in [4, 3, 2] {
        let s = Bowl::new(
            &d,
            Config {
                substeps,
                iterations: Config::iterations_for_substeps(substeps),
                ..Default::default()
            },
        );
        advance(&s, &d, &q, 0, 180, "rest");
        let (mut older, _) = s.read(&d, &q).unwrap();
        advance(&s, &d, &q, 180, 181, "rest");
        let (mut last, _) = s.read(&d, &q).unwrap();
        let mut motion = [[0.; 2]; 2];
        let samples = 30;
        for tick in 181..181 + samples {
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
            }
            older = last;
            last = now;
        }
        for (particle_count, totals) in [s.cheese, s.len - s.cheese].into_iter().zip(motion) {
            let [step, jitter] = totals.map(|sum| (sum / (particle_count * samples) as f32).sqrt());
            // Allow gradual settling. A changing frame displacement catches
            // reversals without treating steady drift as vibration.
            assert!(step < 0.000025, "{substeps} substeps, RMS step {step} m");
            assert!(
                jitter < 0.000030,
                "{substeps} substeps, RMS jitter {jitter} m"
            );
        }
    }
}

#[test]
#[ignore = "native GPU"]
fn repeated_scoops_keep_corn_mixed_and_release_the_load() {
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let s = Bowl::new(&d, Config::default());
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
    advance(&s, &d, &q, 0, 60, "rest");
    advance(&s, &d, &q, 0, 360, "scoop");
    let (p, pose) = read();
    let held: Vec<_> = (0..s.cheese as usize)
        .filter(|&j| pose.inside(p[j].pos()))
        .collect();
    assert!(held.len() > 50);
    let retained = || {
        let (p, pose) = read();
        held.iter().filter(|&&j| pose.inside(p[j].pos())).count()
    };
    advance(&s, &d, &q, 360, 389, "scoop");
    assert!(retained() * 3 > held.len() * 2);
    advance(&s, &d, &q, 389, 469, "scoop");
    assert!(retained() * 3 < held.len());

    // Three continuous cycles, with no reseeding. Test physical mixing
    // independently of surface reconstruction or a persistent coating.
    advance(&s, &d, &q, 469, 1800, "scoop");
    let (p, _) = read();
    let (cheese, corn) = p.split_at(s.cheese as usize);
    let mean_z = |p: &[Particle]| p.iter().map(|f| f.pos().z).sum::<f32>() / p.len() as f32;
    let separation = (mean_z(corn) - mean_z(cheese)).abs();
    assert!(separation < 0.0018, "mean height difference {separation} m");
    let exposed = corn
        .chunks_exact(2)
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
        p.chunks_exact(2)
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
    for pair in corn.chunks_exact(2) {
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
            .chunks_exact(FILM_STRIDE as usize)
            .all(|f| f[6..].iter().all(|&x| x == 0.))
    );
    assert!(coating.chunks_exact(FILM_STRIDE as usize).any(|m| {
        let m = &m[..6];
        let low = m.iter().copied().fold(1., f32::min);
        let high = m.iter().copied().fold(0., f32::max);
        high - low > 0.65
    }));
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
            let bytes = crate::read_buffer(&d, &q, &s.vertices, args[0] as u64 * BOWL_VERTEX_BYTES)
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

fn shading_vertices(bytes: &[u8]) -> Vec<[f32; 11]> {
    bytes
        .chunks_exact(BOWL_VERTEX_BYTES as usize)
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
    let params = Params::new(s.config, n, n, Controls::default());
    q.write_buffer(&s.params, 0, bytemuck::bytes_of(&params));
    let mut e = d.create_command_encoder(&Default::default());
    e.clear_buffer(&s.args, 0, None);
    e.clear_buffer(&s.field, 0, None);
    {
        let mut pass = e.begin_compute_pass(&Default::default());
        pass.set_bind_group(0, &s.surface.group, &[]);
        s.surface.dispatch(&mut pass, "splat", n);
        for stage in ["filterSurface", "cells", "faces"] {
            s.surface.dispatch(&mut pass, stage, FIELD);
        }
    }
    q.submit(Some(e.finish()));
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
            .chunks_exact(BOWL_VERTEX_BYTES as usize)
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
    fn draw(&self, s: &Bowl, d: &Device, q: &Queue, tick: u32, offset: Vec3) {
        let Self {
            span,
            damage,
            broken,
            slot,
        } = *self;
        let clock = (tick * s.config.substeps) as f32;
        q.write_buffer(&s.motor, 21 * 4, bytemuck::bytes_of(&clock));
        let at = |t: f32| Vec3::new((t - 0.5) * span, 0.04, 0.10) + offset;
        let pair = [0., 1.].map(|t| Particle::new(at(t), 0.00135));
        q.write_buffer(&s.particles, 0, bytemuck::cast_slice(&pair));
        let mut link = [0f32; 12];
        link[0] = f32::from_bits(2); // one-based destination
        link[5] = damage;
        link[6] = if broken {
            -0.11
        } else {
            0.5 + tick as f32 / 60.
        };
        let mut slots = [[0f32; 12]; 3];
        slots[slot] = link;
        q.write_buffer(&s.links, 0, bytemuck::cast_slice(&slots));
        let knots: [[f32; 4]; 5] =
            std::array::from_fn(|i| at((i + 1) as f32 / 6.).extend(0.).to_array());
        q.write_buffer(&s.threads, slot as u64 * 160, bytemuck::cast_slice(&knots));
        let mut encoder = d.create_command_encoder(&Default::default());
        encoder.clear_buffer(&s.args, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.surface.group, &[]);
            s.surface.dispatch(&mut pass, "filaments", 3 * 64);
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
            .chunks_exact(BOWL_VERTEX_BYTES as usize)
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
    for triangle in pieces.chunks_exact(3) {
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
            s.surface.dispatch(&mut pass, "filaments", 7 * 64);
        }
        // Ignore the strand bodies. Read just the film geometry.
        encoder.clear_buffer(&s.args, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &s.surface.group, &[]);
            s.surface.dispatch(&mut pass, "webs", 7 * 64);
        }
        q.submit(Some(encoder.finish()));
        read_pull_mesh(&s, &d, &q)
    };
    let attached = Some(0.5);
    let normal = Controls::default();
    let web = render(attached, 0.5, 0.003, 0.003, normal);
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
            s.surface.dispatch(&mut pass, "filterSurface", FIELD);
            s.surface.dispatch(&mut pass, "cells", FIELD);
            // Skip faces so every measured vertex belongs to the strand.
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
            (&vb, &args),
            1.,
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
