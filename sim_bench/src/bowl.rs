mod audit;
mod timing;
use anyhow::{Result, ensure};
use audit::{Residuals, supported};
use sim_core::{
    bowl::*,
    continuum::render::{BowlQuality, BowlSampling, Camera, RenderSettings, Renderer},
};
use std::{fmt::Write, time::Instant};
use timing::{GpuTimes, Throughput};
pub fn run(args: &[String]) -> Result<()> {
    let get = |flag: &str| {
        args.windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].as_str())
    };
    if let Some(path) = get("--opening-mesh") {
        std::fs::write(path, opening_mesh()?)?;
        return Ok(());
    }
    let flag = |s: &str| args.iter().any(|a| a == s);
    let scene = get("--scene").unwrap_or("scoop");
    ensure!(
        [
            "soak",
            "rest",
            "dry",
            "scoop",
            "pull",
            "alternate",
            "stir",
            "scrape",
            "tensile",
            "empty",
            "cooling"
        ]
        .contains(&scene),
        "unknown bowl scene"
    );
    ensure!(!flag("--hz") || get("--hz").is_some(), "missing --hz value");
    let hz: u32 = get("--hz").unwrap_or("60").parse()?;
    ensure!(
        !flag("--spacing") || get("--spacing").is_some(),
        "missing --spacing value"
    );
    let mobile = flag("--mobile");
    ensure!(
        !mobile || hz == 60,
        "--mobile uses the 60 Hz benchmark clock"
    );
    let preset = if mobile {
        Config::mobile()
    } else {
        Config::for_hz(hz)?
    };
    let spacing = get("--spacing")
        .map(str::parse)
        .transpose()?
        .unwrap_or(preset.spacing);
    let preset = if mobile {
        preset
    } else {
        preset.with_spacing(spacing)
    };
    let (width, height) = render_size(args)?.unwrap_or((960, 960));
    let release = 7.8;
    let replay = get("--replay")
        .map(|path| load_replay(path.as_ref(), hz))
        .transpose()?;
    let steps: u32 = get("--steps")
        .map(str::parse)
        .transpose()?
        .unwrap_or_else(|| {
            replay
                .as_ref()
                .map_or(hz * if scene == "pull" { 12 } else { 10 }, |r| {
                    r.len() as u32
                })
        });
    ensure!(
        replay.as_ref().is_none_or(|r| r.len() >= steps as usize),
        "replay is shorter than requested duration"
    );
    ensure!(
        !(flag("--physics-only") && get("--capture").is_some()),
        "capture requires rendering"
    );
    let capture_from: u32 = get("--capture-from").unwrap_or("0").parse()?;
    if get("--capture-from").is_some() {
        ensure!(
            flag("--sequence") && get("--capture").is_some() && capture_from < steps,
            "--capture-from needs a captured sequence and a tick before --steps"
        );
    }
    let every: u32 = get("--capture-every")
        .map(str::parse)
        .transpose()?
        .unwrap_or(hz / 2);
    ensure!(every > 0, "capture interval must be positive");
    let substeps = get("--substeps")
        .map(str::parse)
        .transpose()?
        .unwrap_or(preset.substeps);
    let c = Config {
        dry: flag("--dry") || matches!(scene, "dry" | "empty"),
        kernels: if scene == "empty" {
            0
        } else {
            get("--kernels")
                .map(str::parse)
                .transpose()?
                .unwrap_or(preset.kernels)
        },
        seed: get("--seed").unwrap_or("1").parse()?,
        spacing,
        hz,
        substeps,
        iterations: get("--iterations")
            .map(str::parse)
            .transpose()?
            .unwrap_or_else(|| {
                if substeps == preset.substeps {
                    preset.iterations
                } else {
                    Config::iterations_for_substeps(substeps)
                }
            }),
        tensile: scene == "tensile",
        mobile,
    };
    ensure!(
        c.valid() && steps > 0,
        "invalid scene dimensions or timestep"
    );
    let compare_coating = flag("--compare-coating");
    let compare_temporal = flag("--compare-temporal");
    let compare_motion = flag("--compare-motion");
    let compare_fluid = flag("--compare-fluid-motion");
    let compare_culling = flag("--compare-culling");
    let compare_screen = flag("--compare-screen-fluid");
    let screen = (mobile
        && !flag("--physics-only")
        && !c.dry
        && !c.tensile
        && !flag("--temperature")
        && !flag("--points"))
        || compare_screen
        || flag("--screen-fluid");
    if screen {
        ensure!(
            !c.dry
                && !c.tensile
                && !flag("--physics-only")
                && !flag("--points")
                && !flag("--temperature"),
            "screen-space fluid requires a shaded bowl with cheese"
        );
    }
    ensure!(
        !compare_screen || get("--capture").is_some(),
        "--compare-screen-fluid requires --capture"
    );
    if compare_culling {
        ensure!(
            get("--capture").is_some() && c.kernels > 0 && !c.tensile,
            "--compare-culling requires --capture and corn kernels"
        );
    }
    let strand_motion = !flag("--no-strand-motion");
    let fluid_motion = !flag("--no-fluid-motion");
    let comparisons = [
        compare_temporal,
        compare_motion,
        compare_fluid,
        compare_coating,
        compare_culling,
        compare_screen,
    ];
    ensure!(
        comparisons.into_iter().filter(|&enabled| enabled).count() <= 1,
        "choose one comparison mode"
    );
    if compare_temporal || compare_motion || compare_fluid {
        ensure!(
            get("--capture").is_some()
                && !flag("--no-temporal")
                && !flag("--temperature")
                && !flag("--points"),
            "temporal comparisons require --capture in the normal filtered view"
        );
    }
    if compare_motion || compare_fluid {
        ensure!(
            !c.dry && (fluid_motion || (compare_motion && strand_motion)),
            "motion comparisons require a wet bowl with the corresponding motion enabled"
        );
    }
    ensure!(
        !compare_coating || !flag("--mesh-coating"),
        "--compare-coating already captures the mesh coating"
    );
    if compare_coating {
        ensure!(
            get("--capture").is_some()
                && c.kernels > 0
                && !c.dry
                && !c.tensile
                && !flag("--no-wetting")
                && !flag("--temperature")
                && !flag("--points"),
            "--compare-coating requires --capture and a wet bowl of corn in the normal view"
        );
    }
    let strict = flag("--check-contacts");
    let check_residuals = flag("--check-residuals") || strict;
    let audit = check_residuals || flag("--audit");
    let physics_only = flag("--physics-only");
    let mut throughput = flag("--throughput").then(Throughput::default);
    let warmup = if throughput.is_some() {
        ensure!(
            steps > Throughput::WARMUP,
            "throughput needs more than 30 steps"
        );
        ensure!(
            !audit && !flag("--accept") && !flag("--csv") && !flag("--capture"),
            "run capture, CSV and validation separately from --throughput"
        );
        Throughput::WARMUP
    } else {
        steps.min(30) / 2
    };
    let profile = flag("--profile") || throughput.is_some();
    let features = if profile {
        wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };
    let (adapter, d, q) = pollster::block_on(sim_core::headless_device_with_features(features))?;
    let timer = profile.then(|| GpuTimes::new(&d, steps)).transpose()?;
    let mut sim = Bowl::new(&d, c);
    sim.set_screen_fluid(&d, &q, screen);
    let mesh_reference = compare_screen.then(|| Bowl::new(&d, c));
    println!("{} {c:?}, cheese={}", adapter.get_info().name, sim.cheese);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let quality = if mobile {
        BowlQuality::Fast
    } else {
        BowlQuality::for_rate(hz, flag("--single-sample"))
    };
    if !physics_only {
        println!("Render {width}x{height}, quality {quality:?}");
    }
    let mut sampling = BowlSampling::from(quality);
    sampling.contact_msaa &= !mobile;
    let make_renderer = || Renderer::bowl_with_quality(&d, width, height, format, sampling);
    let mut r = make_renderer();
    let intro = flag("--intro");
    // The reference needs its own history even on ticks without a capture.
    let mut reference =
        (compare_motion || compare_fluid || compare_culling || compare_screen).then(make_renderer);
    let orbit = flag("--orbit");
    let yaw = get("--camera-yaw").map(str::parse::<f32>).transpose()?;
    ensure!(
        yaw.is_none_or(f32::is_finite),
        "--camera-yaw must be finite"
    );
    ensure!(
        !orbit || !(flag("--overhead") || flag("--side") || yaw.is_some()),
        "choose one camera view"
    );
    let zoom = get("--zoom").map(str::parse::<f32>).transpose()?;
    let preset = if scene == "pull" {
        pull_camera()
    } else {
        skillet_camera()
    };
    let camera = Camera {
        tilt: if flag("--overhead") {
            0.
        } else if flag("--side") {
            1.36
        } else {
            preset.tilt
        },
        yaw: yaw.unwrap_or(preset.yaw),
        zoom: zoom.unwrap_or(preset.zoom),
    };
    ensure!(
        (0.8..=5.0).contains(&camera.zoom),
        "--zoom needs a value from 0.8 to 5"
    );
    if let Some(path) = get("--load-start") {
        sim.load_start(&q, path.as_ref())?;
    }
    let settle: u32 = get("--settle").unwrap_or("0").parse()?;
    let mut visuals = BowlSampling::from(quality).initial_visuals();
    ensure!(
        !(flag("--no-kernel-culling") && (flag("--kernel-culling") || compare_culling)),
        "choose one kernel culling mode"
    );
    if flag("--kernel-culling") || compare_culling {
        visuals.set(Effect::KernelCulling, true);
    }
    if flag("--no-kernel-culling") {
        visuals.set(Effect::KernelCulling, false);
    }
    if !physics_only && c.kernels > 0 && !c.tensile {
        println!(
            "Camera kernel culling: {}",
            visuals.enabled(Effect::KernelCulling)
        );
    }
    let ingredients = Controls {
        visuals,
        temporal: !flag("--no-temporal") && !compare_coating,
        strand_motion,
        fluid_motion,
        coating: if compare_coating {
            Coating::Compare
        } else if flag("--mesh-coating") {
            Coating::Mesh
        } else {
            Coating::Hybrid
        },
        wetting: if flag("--no-wetting") { 0. } else { 1. },
        elasticity: if flag("--no-links") { 0. } else { 1. },
        ..Default::default()
    };
    sim.controls(&q, ingredients);
    for _ in 0..settle {
        let mut encoder = d.create_command_encoder(&Default::default());
        sim.tick(&mut encoder);
        q.submit(Some(encoder.finish()));
    }
    d.poll(wgpu::Maintain::Wait);
    if let Some(path) = get("--save-start") {
        sim.save_start(&d, &q, path.as_ref())?;
    }
    let mut worst = 0f32;
    let mut worst_p99 = 0f32;
    let mut post = Residuals::default();
    let mut worst_speed = 0f32;
    let mut times = vec![];
    let mut csv = String::from(
        "frame,time,x,y,z,pitch,kernels,cheese,temperature,max_speed,penetration_mm,compression_p95,spawned,broken,returned,ms,yaw,spoon_temp,bowl_temp,penetration_p99_mm,span_mm,threads_ge_30mm\n",
    );
    let mut stayed = vec![true; ((sim.len - sim.cheese) / 2) as usize];
    let mut max_span = 0f32;
    let mut max_long = 0u32;
    let mut lowest = f32::INFINITY;
    let mut held = u32::MAX;
    let mut tipped = 0;
    let mut loaded = u32::MAX;
    let initial = if throughput.is_some() {
        sim.read(&d, &q)?.1[21]
    } else {
        0.
    };
    let mut substeps = 0;
    let mut seconds = 0_f64;
    for tick in 0..steps {
        let (sample, delta) = replay.as_ref().map_or((None, None), |v| {
            let (sample, delta) = v[tick as usize];
            (Some(sample), delta)
        });
        let start_seconds = seconds;
        let delta = delta.map(|dt| dt.min(c.frame_limit()));
        let t = start_seconds as f32;
        if intro {
            r.set_intro_time(t);
            if let Some(reference) = &mut reference {
                reference.set_intro_time(t);
            }
        }
        seconds = delta.map_or_else(
            || f64::from(tick + 1) / f64::from(hz),
            |dt| seconds + dt.as_secs_f64(),
        );
        // Camera movement is independent of simulation and input. Over
        // one ten-second cycle, descend to the side of the lifted spoon.
        let camera = if orbit {
            let phase = std::f32::consts::TAU * t / 10.;
            let raised = 0.5 - 0.5 * phase.cos();
            Camera {
                tilt: 0.69 + 0.33 * raised,
                yaw: 0.93 - 0.26 * (phase - 0.65).cos(),
                // Ease back to keep the lift in frame even from a close-up.
                zoom: zoom.map_or(1.78 - 0.34 * raised, |z| {
                    z + (1.44_f32.min(z) - z) * raised.powi(3)
                }),
            }
        } else {
            camera
        };
        let u = Controls {
            pose: sample.map_or_else(|| trace(scene, t), |s| s.pose),
            grip: sample.and_then(|s| s.grip),
            direct_xy: sample.is_some_and(|s| s.direct_xy),
            thermal_view: flag("--temperature"),
            points: flag("--points"),
            cooling: if scene == "cooling" { 20. } else { 0. },
            ..ingredients
        };
        let settings = RenderSettings {
            camera,
            aspect: width as f32 / height as f32,
            temperature: false,
        };
        let start = Instant::now();
        let mut encoder = d.create_command_encoder(&Default::default());
        let mark = |e: &mut wgpu::CommandEncoder, i| {
            if let Some(timer) = &timer {
                timer.mark(e, i);
            }
        };
        mark(&mut encoder, 0);
        substeps += if let Some(dt) = delta {
            sim.advance_frame(&q, &mut encoder, u, dt)
        } else {
            sim.controls(&q, u);
            sim.tick(&mut encoder);
            c.substeps
        };
        mark(&mut encoder, 1);
        if !physics_only {
            sim.reconstruct(&mut encoder);
        }
        mark(&mut encoder, 2);
        if !physics_only {
            sim.draw(&q, &mut encoder, &r, &view, settings);
        }
        mark(&mut encoder, 3);
        if let Some(timer) = &timer {
            timer.resolve(&mut encoder, tick);
        }
        let id = q.submit(Some(encoder.finish()));
        if let Some(run) = &mut throughput {
            run.submitted(&d, id, tick);
            continue;
        }
        d.poll(wgpu::Maintain::Wait);
        let ms = start.elapsed().as_secs_f64() * 1000.;
        if tick >= warmup {
            times.push(ms);
        }
        if delta.is_some()
            || tick.is_multiple_of(hz / 10)
            || tick + 1 == steps
            || get("--csv").is_some()
            || flag("--accept")
            || check_residuals
        {
            let (p, m) = sim.read(&d, &q)?;
            ensure!(
                m[27].to_bits() == 0,
                "invalid particle {} by tick {tick}",
                m[27].to_bits()
            );
            let pose = Pose {
                center: glam::Vec3::from_slice(&m),
                pitch: m[3],
                yaw: m[12],
            };
            let cheese = &p[..sim.cheese as usize];
            if audit {
                post.sample(&p, sim.cheese as usize, c.spacing, pose);
            }
            let kernels = p[sim.cheese as usize..]
                .as_chunks::<2>()
                .0
                .iter()
                .filter(|pair| pose.inside((pair[0].pos() + pair[1].pos()) * 0.5))
                .count() as u32;
            let payload = cheese.iter().filter(|f| pose.inside(f.pos())).count() as u32;
            let temp = cheese.iter().map(|f| f.velocity[3]).sum::<f32>() / sim.cheese.max(1) as f32;
            let speed = p
                .iter()
                .map(|f| glam::Vec3::from_slice(&f.velocity).length())
                .fold(0., f32::max);
            let pen = p.iter().map(|f| f.wet[3]).fold(0., f32::max) * 1000.;
            let mut comp: Vec<_> = cheese
                .iter()
                .filter(|f| f.wet[2] >= 4.)
                .map(|f| f.wet[0])
                .collect();
            comp.sort_by(f32::total_cmp);
            let p95 = comp.get(comp.len() * 95 / 100).copied().unwrap_or_default();
            let mut contacts: Vec<_> = p.iter().map(|f| f.wet[3]).filter(|d| *d > 0.).collect();
            contacts.sort_by(f32::total_cmp);
            let p99 = contacts
                .get(contacts.len() * 99 / 100)
                .copied()
                .unwrap_or_default();
            worst = worst.max(p95);
            worst_p99 = worst_p99.max(p99);
            worst_speed = worst_speed.max(speed);
            let [born, broken, returned] = [m[24], m[25], m[26]].map(f32::to_bits);
            let active = born
                .checked_sub(returned)
                .ok_or_else(|| anyhow::anyhow!("strand accounting underflow"))?;
            let debits = cheese.iter().filter(|f| f.previous[3] < 0.99).count() as u32;
            ensure!(
                debits == 2 * active,
                "material ledger mismatch at {tick}: {debits} endpoint debits, {active} threads"
            );
            ensure!(
                p.iter().all(|f| f.pos().is_finite()
                    && f.velocity[3].is_finite()
                    && f.pos().z >= COUNTER_Z + f.position[3] - 0.0002),
                "invalid position or temperature at {tick}"
            );
            ensure!(
                p[sim.cheese as usize..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|pair| (pair[0].pos().distance(pair[1].pos()) - 0.0031).abs() < 2e-6),
                "rigid kernel stretched at {tick}"
            );
            if (4.9..5.9).contains(&start_seconds) {
                lowest = lowest.min(m[2]);
                held = held.min(kernels);
                loaded = loaded.min(payload);
                for (all, now) in
                    stayed
                        .iter_mut()
                        .zip(supported(&p, sim.cheese as usize, pose, c.spacing))
                {
                    *all &= now;
                }
            }
            if start_seconds <= release && seconds > release {
                tipped = kernels;
            }
            let span = m[22] * 1000.;
            let long = m[23].to_bits();
            max_span = max_span.max(span);
            max_long = max_long.max(long);
            writeln!(
                csv,
                "{tick},{},{},{},{},{},{kernels},{payload},{temp},{speed},{pen},{p95},{born},{broken},{returned},{ms},{},{},{},{},{span},{long}",
                m[20],
                m[0],
                m[1],
                m[2],
                m[3],
                m[12],
                m[28],
                m[29],
                p99 * 1000.
            )?;
            if tick.is_multiple_of(hz) || tick + 1 == steps {
                println!(
                    "t={:.2} z={:.1}mm pitch={:.2} carry={kernels}/{payload} T={temp:.1} speed={speed:.2} pen={pen:.2}mm comp95={p95:.3} span={span:.1}mm long={long} strands={born}/{broken}/{returned}",
                    m[20],
                    m[2] * 1000.,
                    m[3]
                );
            }
        }
        let capture = get("--capture").filter(|_| {
            tick + 1 == steps || flag("--sequence") && tick >= capture_from && tick % every == 0
        });
        if let Some(prefix) = capture {
            super::capture(
                &d,
                &q,
                &tex,
                width,
                height,
                &format!("{prefix}-{scene}-{tick:04}.ppm"),
            )?;
            // Redraw the same accepted tick without advancing either history.
            for (name, view_controls) in [
                (
                    "mesh",
                    compare_coating.then_some(Controls {
                        coating: Coating::Mesh,
                        ..u
                    }),
                ),
                (
                    "bare",
                    compare_coating.then_some(Controls {
                        show_coating: false,
                        ..u
                    }),
                ),
                (
                    "raw",
                    compare_temporal.then_some(Controls {
                        temporal: false,
                        ..u
                    }),
                ),
            ] {
                if let Some(view_controls) = view_controls {
                    sim.controls(&q, view_controls);
                    let mut redraw = d.create_command_encoder(&Default::default());
                    if compare_coating {
                        sim.reconstruct(&mut redraw);
                    }
                    sim.draw(&q, &mut redraw, &r, &view, settings);
                    q.submit(Some(redraw.finish()));
                    super::capture(
                        &d,
                        &q,
                        &tex,
                        width,
                        height,
                        &format!("{prefix}-{name}-{scene}-{tick:04}.ppm"),
                    )?;
                }
            }
        }
        if let Some(reference) = &reference {
            let mut other = u;
            let name = if compare_screen {
                "mesh"
            } else if compare_culling {
                other.visuals.set(Effect::KernelCulling, false);
                "unculled"
            } else {
                other.strand_motion = compare_fluid && u.strand_motion;
                other.fluid_motion = false;
                if compare_fluid { "no-fluid" } else { "camera" }
            };
            let mut redraw = d.create_command_encoder(&Default::default());
            let other_sim = mesh_reference.as_ref().unwrap_or(&sim);
            if compare_screen {
                other_sim.mirror_for_render(&mut redraw, &sim);
            }
            other_sim.controls(&q, other);
            if compare_screen {
                other_sim.reconstruct(&mut redraw);
            }
            other_sim.draw(&q, &mut redraw, reference, &view, settings);
            q.submit(Some(redraw.finish()));
            if compare_culling && tick + 1 == steps {
                // Expose the primary camera's count in final telemetry.
                sim.controls(&q, u);
            }
            if let Some(prefix) = capture {
                super::capture(
                    &d,
                    &q,
                    &tex,
                    width,
                    height,
                    &format!("{prefix}-{name}-{scene}-{tick:04}.ppm"),
                )?;
            }
        }
    }
    if let Some(run) = throughput {
        run.finish(&d, steps, (!physics_only).then_some((width, height)));
        let (_, m) = sim.read(&d, &q)?;
        ensure!(
            m[27].to_bits() == 0 && m[21] - initial == substeps as f32,
            "solver rejected a step or stopped advancing"
        );
        println!(
            "Verified {steps} accepted ticks including warmup, {:.3} simulated seconds",
            seconds
        );
    }
    if !physics_only && visuals.enabled(Effect::KernelCulling) {
        let rx = sim.render_telemetry(&d, &q);
        d.poll(wgpu::Maintain::Wait);
        if let Some(culled) = rx.recv()?.culled {
            println!(
                "{culled}/{} kernels culled from the final camera draw",
                c.kernels
            );
        }
    }
    if let Some(timer) = timer {
        timer.report(&d, &q, warmup, physics_only)?;
    }
    if flag("--throughput") {
        return Ok(());
    }
    if let Some(file) = get("--csv") {
        std::fs::write(file, csv)?;
    }
    times.sort_by(f64::total_cmp);
    println!(
        "p50 {:.2} p95 {:.2} p99 {:.2} ms",
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() * 99 / 100]
    );
    println!(
        "worst sampled compression p95 {worst:.4}, overlap p99 {:.3} mm, speed {worst_speed:.2} m/s",
        worst_p99 * 1000.
    );
    let connected = stayed.iter().filter(|v| **v).count();
    println!(
        "Longest intact strand span {max_span:.2} mm, peak {max_long} spanning at least 30 mm"
    );
    if seconds > release && matches!(scene, "dry" | "scoop" | "alternate" | "empty" | "cooling") {
        println!(
            "minimum held {held} kernels, {loaded} cheese, after pour {tipped} kernels, {connected} continuously connected"
        );
    }
    if audit {
        println!(
            "Independent post-projection particle/solid overlap p99 {:.3} mm max {:.3} mm",
            post.p99 * 1000.,
            post.max * 1000.
        );
        println!(
            "After projection: corn-corn p99 {:.3} mm, corn-cheese p99 {:.3} mm, compression p95 {:.2}%, max {:.2}%",
            post.corn * 1000.,
            post.mixed * 1000.,
            post.compression * 100.,
            post.peak * 100.
        );
        println!(
            "Spoon overlap p99 {:.3} mm max {:.3} mm, skillet p99 {:.3} mm max {:.3} mm",
            post.spoon * 1000.,
            post.spoon_max * 1000.,
            post.skillet * 1000.,
            post.skillet_max * 1000.
        );
    }
    if strict {
        ensure!(
            [post.corn, post.mixed, post.spoon, post.skillet]
                .iter()
                .all(|&v| v < 0.1 * c.spacing),
            "per-contact p99 overlap exceeds 10% of parcel spacing"
        );
    }
    if check_residuals {
        ensure!(
            post.compression < 0.05 && post.p99 < c.spacing * 0.1,
            "post-projection check failed (compression p95 must be below 5%, pooled overlap p99 below {:.3} mm)",
            c.spacing * 100.
        );
    }
    if flag("--accept") {
        ensure!(
            seconds > release
                && lowest >= 0.10
                && connected >= 3
                && held >= 3
                && (c.dry || loaded > 0)
                && tipped * 2 <= held,
            "payload check failed"
        );
    }
    Ok(())
}
