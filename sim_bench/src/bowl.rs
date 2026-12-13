mod audit;
use anyhow::{Result, ensure};
use audit::{Residuals, supported};
use sim_core::{
    bowl::*,
    continuum::render::{Camera, RenderSettings, Renderer},
};
use std::{fmt::Write, time::Instant};
pub fn run(args: &[String]) -> Result<()> {
    let get = |flag: &str| {
        args.windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].as_str())
    };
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
    let replay = get("--replay")
        .map(|path| load_trace(path.as_ref()))
        .transpose()?;
    let steps: u32 = get("--steps")
        .map(str::parse)
        .transpose()?
        .unwrap_or_else(|| {
            replay
                .as_ref()
                .map_or(if scene == "pull" { 720 } else { 600 }, |r| r.len() as u32)
        });
    ensure!(
        replay.as_ref().is_none_or(|r| r.len() >= steps as usize),
        "replay is shorter than requested duration"
    );
    ensure!(
        !(flag("--physics-only") && get("--capture").is_some()),
        "capture requires rendering"
    );
    let every: u32 = get("--capture-every").unwrap_or("30").parse()?;
    ensure!(every > 0, "capture interval must be positive");
    let substeps = get("--substeps")
        .map(str::parse)
        .transpose()?
        .unwrap_or_else(|| Config::default().substeps);
    let c = Config {
        dry: flag("--dry") || matches!(scene, "dry" | "empty"),
        kernels: if scene == "empty" {
            0
        } else {
            get("--kernels").unwrap_or("330").parse()?
        },
        seed: get("--seed").unwrap_or("1").parse()?,
        spacing: get("--spacing").unwrap_or("0.003").parse()?,
        substeps,
        iterations: get("--iterations")
            .map(str::parse)
            .transpose()?
            .unwrap_or_else(|| Config::iterations_for_substeps(substeps)),
        tensile: scene == "tensile",
    };
    ensure!(
        c.valid() && steps > 0,
        "invalid scene dimensions or timestep"
    );
    let compare_coating = flag("--compare-coating");
    let compare_temporal = flag("--compare-temporal");
    let compare_motion = flag("--compare-motion");
    let compare_fluid = flag("--compare-fluid-motion");
    let strand_motion = !flag("--no-strand-motion");
    let fluid_motion = !flag("--no-fluid-motion");
    let comparisons = [
        compare_temporal,
        compare_motion,
        compare_fluid,
        compare_coating,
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
    let profile = flag("--profile");
    let features = if profile {
        wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };
    let (adapter, d, q) = pollster::block_on(sim_core::headless_device_with_features(features))?;
    let timer = profile.then(|| {
        (
            d.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("bowl timing"),
                ty: wgpu::QueryType::Timestamp,
                count: 4,
            }),
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bowl timings"),
                size: 32,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
        )
    });
    let mut gpu = [vec![], vec![], vec![]];
    let sim = Bowl::new(&d, c);
    println!("{} {c:?}, cheese={}", adapter.get_info().name, sim.cheese);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 960,
            height: 960,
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
    let r = Renderer::bowl(&d, 960, 960, format);
    // The reference needs its own history even on ticks without a capture.
    let reference = (compare_motion || compare_fluid).then(|| Renderer::bowl(&d, 960, 960, format));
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
        Camera {
            tilt: 0.83,
            yaw: 0.72,
            zoom: 1.49,
        }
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
    let ingredients = Controls {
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
    for tick in 0..steps {
        let t = tick as f32 / 60.;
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
            pose: replay
                .as_ref()
                .map_or_else(|| trace(scene, t), |v| v[tick as usize]),
            thermal_view: flag("--temperature"),
            points: flag("--points"),
            cooling: if scene == "cooling" { 20. } else { 0. },
            ..ingredients
        };
        let settings = RenderSettings {
            camera,
            aspect: 1.,
            temperature: false,
        };
        let start = Instant::now();
        sim.controls(&q, u);
        let mut encoder = d.create_command_encoder(&Default::default());
        let mark = |e: &mut wgpu::CommandEncoder, i| {
            if let Some((set, _)) = &timer {
                e.write_timestamp(set, i);
            }
        };
        mark(&mut encoder, 0);
        sim.tick(&mut encoder);
        mark(&mut encoder, 1);
        if !flag("--physics-only") {
            sim.reconstruct(&mut encoder);
        }
        mark(&mut encoder, 2);
        if !flag("--physics-only") {
            sim.draw(&q, &mut encoder, &r, &view, settings);
        }
        mark(&mut encoder, 3);
        if let Some((set, out)) = &timer {
            encoder.resolve_query_set(set, 0..4, out, 0);
        }
        q.submit(Some(encoder.finish()));
        d.poll(wgpu::Maintain::Wait);
        let ms = start.elapsed().as_secs_f64() * 1000.;
        if tick >= steps.min(30) / 2 {
            times.push(ms);
            if let Some((_, out)) = &timer {
                let data = sim_core::read_buffer(&d, &q, out, 32)?;
                let stamps: Vec<_> = data
                    .chunks_exact(8)
                    .map(|b| u64::from_ne_bytes(b.try_into().unwrap()))
                    .collect();
                for (idx, pair) in stamps.windows(2).enumerate() {
                    gpu[idx].push(
                        pair[1].saturating_sub(pair[0]) as f64
                            * q.get_timestamp_period() as f64
                            * 1e-6,
                    );
                }
            }
        }
        if tick % 6 == 0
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
                .chunks_exact(2)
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
                    && f.pos().z >= -0.005),
                "invalid position or temperature at {tick}"
            );
            ensure!(
                p[sim.cheese as usize..].chunks_exact(2).all(|pair| (pair[0]
                    .pos()
                    .distance(pair[1].pos())
                    - 0.0031)
                    .abs()
                    < 2e-6),
                "rigid kernel stretched at {tick}"
            );
            if (294..354).contains(&tick) {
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
            if tick == 468 {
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
            if tick % 60 == 0 || tick + 1 == steps {
                println!(
                    "t={:.2} z={:.1}mm pitch={:.2} carry={kernels}/{payload} T={temp:.1} speed={speed:.2} pen={pen:.2}mm comp95={p95:.3} span={span:.1}mm long={long} strands={born}/{broken}/{returned}",
                    m[20],
                    m[2] * 1000.,
                    m[3]
                );
            }
        }
        let capture = get("--capture")
            .filter(|_| tick + 1 == steps || flag("--sequence") && tick % every == 0);
        if let Some(prefix) = capture {
            super::capture(
                &d,
                &q,
                &tex,
                960,
                960,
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
                        960,
                        960,
                        &format!("{prefix}-{name}-{scene}-{tick:04}.ppm"),
                    )?;
                }
            }
        }
        if let Some(reference) = &reference {
            let name = if compare_fluid { "no-fluid" } else { "camera" };
            sim.controls(
                &q,
                Controls {
                    strand_motion: compare_fluid && u.strand_motion,
                    fluid_motion: false,
                    ..u
                },
            );
            let mut redraw = d.create_command_encoder(&Default::default());
            sim.draw(&q, &mut redraw, reference, &view, settings);
            q.submit(Some(redraw.finish()));
            if let Some(prefix) = capture {
                super::capture(
                    &d,
                    &q,
                    &tex,
                    960,
                    960,
                    &format!("{prefix}-{name}-{scene}-{tick:04}.ppm"),
                )?;
            }
        }
    }
    if let Some(file) = get("--csv") {
        std::fs::write(file, csv)?;
    }
    if profile {
        for (name, t) in ["physics", "reconstruction", "shadow + draw"]
            .iter()
            .zip(&mut gpu)
        {
            t.sort_by(f64::total_cmp);
            println!(
                "{name} GPU p50 {:.3} p95 {:.3} ms",
                t[t.len() / 2],
                t[t.len() * 95 / 100]
            );
        }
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
    if steps >= 469 && matches!(scene, "dry" | "scoop" | "alternate" | "empty" | "cooling") {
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
            "Spoon overlap p99 {:.3} mm max {:.3} mm, ceramic p99 {:.3} mm max {:.3} mm",
            post.spoon * 1000.,
            post.spoon_max * 1000.,
            post.ceramic * 1000.,
            post.ceramic_max * 1000.
        );
    }
    if strict {
        ensure!(
            [post.corn, post.mixed, post.spoon, post.ceramic]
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
            steps >= 469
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
