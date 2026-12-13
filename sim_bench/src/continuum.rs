use anyhow::{Result, ensure};
use sim_core::continuum::{
    Simulation,
    render::{Camera, RenderSettings, Renderer},
};
use std::time::Instant;
pub fn run(args: &[String]) -> Result<()> {
    let value = |flag: &str| {
        args.windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].as_str())
    };
    let steps: usize = value("--steps").unwrap_or("180").parse()?;
    let spacing: f64 = value("--spacing").unwrap_or("0.012").parse()?;
    ensure!(
        steps > 0 && (0.002..=0.03).contains(&spacing),
        "invalid steps or spacing"
    );
    let scene = value("--scene").unwrap_or("pan");
    ensure!(
        ["pan", "tensile", "scoop", "cooling"].contains(&scene),
        "unknown continuum scene"
    );
    let (adapter, device, queue) = pollster::block_on(sim_core::headless_device())?;
    println!("Adapter: {:?}", adapter.get_info());
    let mut sim = Simulation::new(
        spacing,
        if scene == "tensile" { 0 } else { 40 },
        scene == "tensile",
    );
    if scene == "scoop" {
        sim.spoon.position = glam::DVec3::new(0., -0.08, 0.025);
        sim.spoon.previous = sim.spoon.position;
        sim.spoon.target = sim.spoon.position;
    }
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("continuum benchmark"),
        size: wgpu::Extent3d {
            width: 960,
            height: 960,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    let mut renderer = Renderer::new(&device, 960, 960, wgpu::TextureFormat::Rgba8UnormSrgb);
    let camera = Camera {
        tilt: if args.iter().any(|a| a == "--overhead") {
            0.
        } else {
            0.65
        },
        ..Default::default()
    };
    let mut csv = String::from(
        "frame,time_s,neck_area_proxy_m2,connected,grip_force_n,mean_temperature_c,pan_temperature_c,volume_error,local_volume_rms,local_volume_max,max_height_m\n",
    );
    let mut times = Vec::new();
    let mass = sim.mesh.total_volume();
    let mut failure = None;
    for frame in 0..steps {
        let t = sim.diagnostics.time;
        match scene {
            "tensile" => sim.grip_extension = ((t - 0.3) * 0.006).clamp(0., 0.035),
            "scoop" => {
                sim.spoon.target.x = 0.;
                sim.spoon.target.y = -0.08 + ((t - 0.5) * 0.03).clamp(0., 0.08);
                sim.spoon.target.z = if t < 2.5 {
                    0.004
                } else {
                    0.004 + ((t - 2.5) * 0.03).clamp(0., 0.1)
                };
                sim.spoon.target_tilt = if t < 2.5 {
                    -0.55
                } else {
                    (-0.55 + (t - 2.5) * 0.6).clamp(-0.55, 0.)
                };
                if t > 5. {
                    sim.spoon.target_tilt = ((t - 5.) * 0.5).min(1.);
                }
            }
            "cooling" => sim.thermal.speed = 20.,
            _ => {}
        }
        let start = Instant::now();
        let mut remaining = 1. / 60.;
        while remaining > 1e-8 {
            match sim.advance(remaining) {
                Ok(dt) => {
                    remaining -= dt;
                    if sim.mesh.nodes.iter().any(|n| {
                        n.mass > 1e-12 && (n.position.z > 0.35 || n.velocity.length() > 5.)
                    }) {
                        failure = Some("scene exceeded height/speed acceptance envelope".into());
                        break;
                    }
                }
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.encode(
            &device,
            &queue,
            &mut encoder,
            &view,
            &sim,
            RenderSettings {
                camera,
                aspect: 1.,
                temperature: false,
            },
        );
        queue.submit(Some(encoder.finish()));
        device.poll(wgpu::Maintain::Wait);
        times.push(start.elapsed().as_secs_f64() * 1000.);
        if value("--csv").is_some() {
            use std::fmt::Write;
            let (connected, area) = sim.tensile_measurement();
            let mass = sim.mesh.nodes.iter().map(|n| n.mass).sum::<f64>();
            let temperature = sim
                .mesh
                .nodes
                .iter()
                .map(|n| n.mass * n.temperature)
                .sum::<f64>()
                / mass;
            writeln!(
                csv,
                "{frame},{},{area},{connected},{},{temperature},{},{},{},{},{}",
                sim.diagnostics.time,
                sim.diagnostics.grip_force_n,
                sim.pan.temperature,
                sim.diagnostics.volume_error,
                sim.diagnostics.local_volume_rms,
                sim.diagnostics.local_volume_max,
                sim.diagnostics.max_height
            )?;
        }
        if frame % 60 == 0 {
            println!("frame={frame} {:?}", sim.diagnostics);
        }
        if let Some(prefix) = value("--capture")
            && args.iter().any(|a| a == "--sequence")
            && frame % 30 == 0
        {
            super::capture(
                &device,
                &queue,
                &output,
                960,
                960,
                &format!("{prefix}-{scene}-{frame:04}.ppm"),
            )?;
        }
        if failure.is_some() {
            break;
        }
    }
    if let Some(prefix) = value("--capture") {
        super::capture(
            &device,
            &queue,
            &output,
            960,
            960,
            &format!("{prefix}-{scene}.ppm"),
        )?;
    }
    if let Some(path) = value("--csv") {
        std::fs::write(path, csv)?;
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{scene}: median={:.2}ms p95={:.2}ms material_volume_drift={:.3e} {:?}",
        times[times.len() / 2],
        times[(times.len() * 95 / 100).min(times.len() - 1)],
        sim.mesh.total_volume() / mass - 1.,
        sim.diagnostics
    );
    ensure!(failure.is_none(), "{}", failure.unwrap_or_default());
    Ok(())
}
