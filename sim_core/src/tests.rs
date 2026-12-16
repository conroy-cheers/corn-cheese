use super::*;

#[test]
fn initial_scene_is_reproducible_and_has_physical_scale() {
    for scene in Scene::ALL {
        let config = Config {
            spacing: 0.035,
            kernels: 80,
            scene,
        };
        let a = initial_state(config);
        let b = initial_state(config);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&a.particles),
            bytemuck::cast_slice::<_, u8>(&b.particles)
        );
        assert_eq!(
            a.particles.len(),
            a.cheese_count as usize + a.bodies.len() * 4
        );
        assert!(a.cheese_count > 100);
        for particle in &a.particles {
            assert!(particle.position.iter().all(|v| v.is_finite()));
            assert!(particle.position[2] >= particle.position[3] - 0.001);
        }
    }
}

fn tick(sim: &GpuSimulation, device: &wgpu::Device, queue: &wgpu::Queue, tool: Tool) {
    let mut encoder = device.create_command_encoder(&Default::default());
    sim.encode_tick(queue, &mut encoder, tool);
    queue.submit(Some(encoder.finish()));
}
fn read_bonds(sim: &GpuSimulation, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<Bond> {
    let bytes = read_buffer(
        device,
        queue,
        &sim.bonds,
        sim.cheese_count as u64 * BONDS_PER_PARTICLE as u64 * 48,
    )
    .unwrap();
    bytemuck::cast_slice(&bytes).to_vec()
}

#[test]
#[ignore = "requires a compute-capable GPU; run cargo test -p sim_core --release -- --ignored"]
fn gpu_contact_rigidity_and_persistent_material_regression() {
    let (_, device, queue) = pollster::block_on(headless_device()).expect("GPU adapter required");
    let sim = GpuSimulation::new(
        &device,
        Config {
            spacing: 0.035,
            kernels: 80,
            scene: Scene::Pile,
        },
    );
    let mut tool = Tool {
        active: true,
        ..Tool::default()
    };
    for step in 0..90 {
        tool.previous = tool.position;
        let t = step as f32 * DT;
        tool.position = Vec3::new((t * 3.0).sin() * 0.24, (t * 3.0).cos() * 0.24, 0.025);
        tick(&sim, &device, &queue, tool);
    }
    let particles = sim.read_particles(&device, &queue).unwrap();
    for a in &particles {
        assert!(
            a.position
                .iter()
                .chain(a.velocity.iter())
                .all(|v| v.is_finite())
        );
        let p = Vec3::from_slice(&a.position);
        assert!(p.z >= a.position[3] - 0.001, "under pan: {a:?}");
        assert!(p.truncate().length() < 0.84);
        assert!(Vec3::from_slice(&a.velocity).length() < 3.6);
    }
    let residual = diagnostics::measure(&particles, sim.cheese_count, sim.config, tool);
    eprintln!("pile contact regression: {residual:?}");
    assert!(residual.compression_p95 < 0.05);
    assert!(
        residual.contact_p95 < 0.08 && residual.contact_max < 0.30,
        "contact residual: {residual:?}"
    );
    for body in particles[sim.cheese_count as usize..].as_chunks::<4>().0 {
        for i in 0..4 {
            for j in i + 1..4 {
                let distance = Vec3::from_slice(&body[i].position)
                    .distance(Vec3::from_slice(&body[j].position));
                let rest =
                    Vec3::from_slice(&body[i].local).distance(Vec3::from_slice(&body[j].local));
                assert!((distance - rest).abs() < 0.00002, "rigid kernel deformed");
            }
        }
    }

    let mut sim = GpuSimulation::new(
        &device,
        Config {
            spacing: 0.035,
            kernels: 0,
            scene: Scene::Pull,
        },
    );
    sim.material.compliance = 1.0;
    sim.material.relaxation_time = 100.0;
    sim.material.break_ratio = 5.0;
    for _ in 0..30 {
        tick(&sim, &device, &queue, Tool::default());
    }
    let original = read_bonds(&sim, &device, &queue);
    let mut particles = sim.read_particles(&device, &queue).unwrap();
    let crossing: Vec<_> = original
        .iter()
        .enumerate()
        .filter(|(_, b)| {
            b.ends[1] != u32::MAX
                && particles[b.ends[0] as usize].position[0] < 0.0
                && particles[b.ends[1] as usize].position[0] >= 0.0
        })
        .map(|(i, b)| (i, *b))
        .collect();
    assert!(crossing.len() > 5, "no material connections across fixture");
    for a in &mut particles {
        if a.position[0] >= 0.0 {
            a.position[0] += 0.065;
        }
    }
    queue.write_buffer(&sim.particles, 0, bytemuck::cast_slice(&particles));
    tick(&sim, &device, &queue, Tool::default());
    let stretched = read_bonds(&sim, &device, &queue);
    let particles = sim.read_particles(&device, &queue).unwrap();
    assert!(
        crossing
            .iter()
            .any(|(i, b)| stretched[*i].ends[1] == b.ends[1]
                && Vec3::from_slice(&particles[b.ends[0] as usize].position)
                    .distance(Vec3::from_slice(&particles[b.ends[1] as usize].position))
                    > sim.config.spacing * 2.1),
        "bonds must persist outside fluid support"
    );
    let mut separated = particles;
    for a in &mut separated {
        if a.position[0] > 0.02 {
            a.position[0] += 0.35;
        }
    }
    queue.write_buffer(&sim.particles, 0, bytemuck::cast_slice(&separated));
    tick(&sim, &device, &queue, Tool::default());
    let broken = read_bonds(&sim, &device, &queue);
    let failed = crossing
        .iter()
        .filter(|(i, b)| broken[*i].ends[1] != b.ends[1] || broken[*i].material[2] < 0.01)
        .count();
    assert!(
        failed > crossing.len() / 2,
        "overstretched bonds must fail, including outside neighbour cells"
    );
}

#[test]
#[ignore = "requires a compute-capable GPU"]
fn gpu_spoon_lifts_attached_cheese_and_releases_it() {
    let (_, device, queue) = pollster::block_on(headless_device()).unwrap();
    let sim = GpuSimulation::new(
        &device,
        Config {
            spacing: 0.035,
            kernels: 0,
            scene: Scene::Pull,
        },
    );
    let mut tool = Tool {
        position: Vec3::new(0.20, 0.0, 0.05),
        previous: Vec3::new(0.20, 0.0, 0.05),
        active: true,
        ..Tool::default()
    };
    for i in 0..120 {
        tool.previous = tool.position;
        tool.position.z = 0.05 + 0.18 * (i as f32 / 119.0);
        tick(&sim, &device, &queue, tool);
    }
    let lifted = sim.read_particles(&device, &queue).unwrap();
    let peak = lifted.iter().map(|p| p.position[2]).fold(0.0, f32::max);
    assert!(peak > 0.18, "spoon failed to lift cheese: {peak}");
    for particle in lifted.iter().filter(|p| p.previous[3] == 0.0) {
        assert!(
            Vec3::from_slice(&particle.position).distance(Vec3::from_slice(&particle.local))
                < 1.0e-6,
            "fixed clamp moved"
        );
    }
    tool.active = false;
    for _ in 0..180 {
        tick(&sim, &device, &queue, tool);
    }
    let released = sim.read_particles(&device, &queue).unwrap();
    let final_peak = released.iter().map(|p| p.position[2]).fold(0.0, f32::max);
    assert!(
        final_peak < peak - 0.04,
        "released cheese remained attached: {final_peak} vs {peak}"
    );
}

#[test]
#[ignore = "requires a compute-capable GPU"]
fn gpu_single_bond_matches_xpbd_equation() {
    let (_, device, queue) = pollster::block_on(headless_device()).unwrap();
    let config = Config {
        spacing: 0.02,
        kernels: 0,
        scene: Scene::Channel,
    };
    let mut initial = initial_state(config);
    let rest = 0.045f32;
    let distance = rest * 1.1;
    initial.particles = vec![
        Particle {
            position: [-distance * 0.5, 0.0, 0.2, 0.01],
            previous: [-distance * 0.5, 0.0, 0.2, 1.0],
            velocity: [0.0; 4],
            local: [0.0; 4],
        },
        Particle {
            position: [distance * 0.5, 0.0, 0.2, 0.01],
            previous: [distance * 0.5, 0.0, 0.2, 1.0],
            velocity: [0.0; 4],
            local: [0.0; 4],
        },
    ];
    initial.cheese_count = 2;
    initial.bodies.clear();
    let mut sim = GpuSimulation::from_state(&device, config, initial);
    sim.solver = SolverConfig {
        substeps: 1,
        iterations: 1,
        contact_iterations: 0,
    };
    sim.material.yield_strain = 100.0;
    let bond = Bond {
        ends: [0, 1, u32::MAX, u32::MAX],
        material: [rest, 0.0, 1.0, 0.0],
        delta: [0.0, 0.0, 0.0, rest],
    };
    queue.write_buffer(&sim.bonds, 0, bytemuck::bytes_of(&bond));
    let alpha = sim.material.compliance * 1.1_f32.powi(2) / (DT * DT);
    let lambda = -(distance - rest) / (2.0 + alpha);
    tick(&sim, &device, &queue, Tool::default());
    let particles = sim.read_particles(&device, &queue).unwrap();
    let actual =
        Vec3::from_slice(&particles[0].position).distance(Vec3::from_slice(&particles[1].position));
    assert!(
        (actual - (distance + 2.0 * lambda)).abs() < 1.0e-6,
        "XPBD displacement mismatch: {actual}"
    );
    let b = read_bonds(&sim, &device, &queue)[0];
    assert!(
        (b.material[1] - lambda).abs() < 1.0e-6,
        "XPBD multiplier mismatch"
    );
}

#[test]
#[ignore = "requires a compute-capable GPU"]
fn gpu_bonds_require_consecutive_contact() {
    let (_, device, queue) = pollster::block_on(headless_device()).unwrap();
    let config = Config {
        spacing: 0.02,
        kernels: 0,
        scene: Scene::Channel,
    };
    let mut initial = initial_state(config);
    initial.particles = vec![
        Particle {
            position: [-0.014, 0.0, 0.2, 0.01],
            previous: [-0.014, 0.0, 0.2, 1.0],
            velocity: [0.0; 4],
            local: [0.0; 4],
        },
        Particle {
            position: [0.014, 0.0, 0.2, 0.01],
            previous: [0.014, 0.0, 0.2, 1.0],
            velocity: [0.0; 4],
            local: [0.0; 4],
        },
    ];
    initial.cheese_count = 2;
    initial.bodies.clear();
    let sim = GpuSimulation::from_state(&device, config, initial);
    for _ in 0..5 {
        tick(&sim, &device, &queue, Tool::default());
    }
    let pending = read_bonds(&sim, &device, &queue);
    assert!(
        pending
            .iter()
            .any(|b| b.ends[1] != u32::MAX && b.material[2] < 0.15)
    );
    let mut state = sim.read_particles(&device, &queue).unwrap();
    state[1].position[0] = 0.14;
    queue.write_buffer(&sim.particles, 0, bytemuck::cast_slice(&state));
    for _ in 0..15 {
        tick(&sim, &device, &queue, Tool::default());
    }
    assert!(
        read_bonds(&sim, &device, &queue)
            .iter()
            .all(|b| b.ends[1] == u32::MAX),
        "separated candidate matured"
    );
    let mut state = sim.read_particles(&device, &queue).unwrap();
    state[1].position[0] = state[0].position[0] + 0.028;
    state[1].position[2] = state[0].position[2];
    state[0].velocity = [0.0; 4];
    state[1].velocity = [0.0; 4];
    queue.write_buffer(&sim.particles, 0, bytemuck::cast_slice(&state));
    for _ in 0..12 {
        tick(&sim, &device, &queue, Tool::default());
    }
    assert!(
        read_bonds(&sim, &device, &queue)
            .iter()
            .any(|b| b.ends[1] != u32::MAX && b.material[2] >= 0.15),
        "sustained contact failed to mature"
    );
}

#[test]
#[ignore = "requires a compute-capable GPU"]
fn gpu_tensile_necks_before_rupture_at_two_step_resolutions() {
    let (_, device, queue) = pollster::block_on(headless_device()).unwrap();
    let mut rupture_times = Vec::new();
    for substeps in [3, 6] {
        let mut sim = GpuSimulation::new(
            &device,
            Config {
                spacing: 0.020,
                kernels: 0,
                scene: Scene::Tensile,
            },
        );
        sim.solver.substeps = substeps;
        let mut tool = Tool {
            position: Vec3::new(0.30, 0.0, 0.055),
            previous: Vec3::new(0.30, 0.0, 0.055),
            active: true,
            ..Tool::default()
        };
        let mut initial_area = 0.0f32;
        let mut minimum_connected_area = f32::INFINITY;
        let mut rupture = None;
        let mut connected_once = false;
        for frame in 0..240 {
            let t = frame as f32 * DT;
            tool.previous = tool.position;
            tool.position.x = 0.30 + ((t - 0.60) * 0.16).clamp(0.0, 0.42);
            tick(&sim, &device, &queue, tool);
            if frame % 6 != 0 || frame < 24 {
                continue;
            }
            let particles = sim.read_particles(&device, &queue).unwrap();
            let report = sim
                .material_diagnostics(&device, &queue, &particles)
                .unwrap();
            if frame == 24 {
                assert!(report.grips_connected);
                initial_area = report.neck_area;
            }
            if report.grips_connected {
                connected_once = true;
                minimum_connected_area = minimum_connected_area.min(report.neck_area);
            } else if connected_once && rupture.is_none() {
                assert!(
                    minimum_connected_area < initial_area * 0.60,
                    "ruptured before thinning: {minimum_connected_area} / {initial_area}"
                );
                rupture = Some(t);
            }
            let residual = diagnostics::measure(&particles, sim.cheese_count, sim.config, tool);
            assert!(
                residual.compression_p95 < 0.05,
                "compression error: {residual:?}"
            );
            let mean_squared_speed = particles
                .iter()
                .map(|p| Vec3::from_slice(&p.velocity).length_squared())
                .sum::<f32>()
                / particles.len() as f32;
            assert!(
                mean_squared_speed < 0.5 && particles.iter().all(|p| p.position[2] < 0.3),
                "bulk energy/height instability at {t}: {residual:?}"
            );
        }
        let t = rupture.expect("fixture did not rupture");
        assert!(t > 1.0, "premature grip tear");
        eprintln!(
            "{substeps} substeps: rupture {t:.2}s, neck area ratio {:.3}",
            minimum_connected_area / initial_area
        );
        rupture_times.push(t);
    }
    assert!(
        (rupture_times[0] - rupture_times[1]).abs() < 0.6,
        "rupture depends excessively on substep resolution: {rupture_times:?}"
    );
}

#[test]
#[ignore = "requires a compute-capable GPU"]
fn gpu_initial_network_has_no_preferred_cartesian_axis() {
    let (_, device, queue) = pollster::block_on(headless_device()).unwrap();
    let config = Config {
        spacing: 0.02,
        kernels: 0,
        scene: Scene::Channel,
    };
    let mut initial = initial_state(config);
    initial.particles.clear();
    initial.bodies.clear();
    for z in -3..=3 {
        for y in -3..=3 {
            for x in -3..=3 {
                let position = [
                    x as f32 * 0.02,
                    y as f32 * 0.02,
                    0.2 + z as f32 * 0.02,
                    0.01,
                ];
                initial.particles.push(Particle {
                    position,
                    previous: [position[0], position[1], position[2], 0.0],
                    velocity: [0.0; 4],
                    local: position,
                });
            }
        }
    }
    initial.cheese_count = initial.particles.len() as u32;
    let sim = GpuSimulation::from_state(&device, config, initial);
    for _ in 0..20 {
        tick(&sim, &device, &queue, Tool::default());
    }
    let particles = sim.read_particles(&device, &queue).unwrap();
    let bonds = read_bonds(&sim, &device, &queue);
    let mut diagonal = Vec3::ZERO;
    let mut signed = Vec3::ZERO;
    let mut count = 0.0;
    for bond in bonds
        .iter()
        .filter(|b| b.ends[1] != u32::MAX && b.material[2] >= 0.15)
    {
        let a = Vec3::from_slice(&particles[bond.ends[0] as usize].position);
        let b = Vec3::from_slice(&particles[bond.ends[1] as usize].position);
        let direction = (b - a).normalize();
        diagonal += direction * direction;
        signed += direction;
        count += 1.0;
    }
    assert!(count > 500.0);
    diagonal /= count;
    signed /= count;
    assert!(
        diagonal.max_element() / diagonal.min_element() < 1.25,
        "axis-biased network: {diagonal}"
    );
    assert!(
        signed.length() < 0.10,
        "spatially ordered ownership: {signed}"
    );
}
