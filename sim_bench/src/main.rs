mod bowl;
mod continuum;
use anyhow::{Result, ensure};
use glam::Vec3;
use sim_core::{Config, DT, GpuSimulation, Renderer, Scene, Tool};
use std::time::Instant;
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.iter().any(|a| a == "--bowl") {
        return bowl::run(&args);
    }
    if args.iter().any(|a| a == "--continuum") {
        return continuum::run(&args);
    }
    let quick = args.iter().any(|s| s == "--quick");
    let steps = args
        .windows(2)
        .find(|w| w[0] == "--steps")
        .map(|w| w[1].parse())
        .transpose()?
        .unwrap_or(if quick { 30 } else { 240 });
    ensure!(steps > 0, "--steps must be positive");
    let (adapter, device, queue) = pollster::block_on(sim_core::headless_device())?;
    println!("Adapter: {:?}", adapter.get_info());
    let selected = args
        .windows(2)
        .find(|w| w[0] == "--scene")
        .map(|w| w[1].as_str());
    ensure!(
        selected.is_none_or(|s| ["pan", "pull", "pile", "channel", "tensile"].contains(&s)),
        "unknown scene"
    );
    for scene in Scene::ALL {
        let slug = match scene {
            Scene::Pan => "pan",
            Scene::Pull => "pull",
            Scene::Pile => "pile",
            Scene::Channel => "channel",
            Scene::Tensile => "tensile",
        };
        if selected.is_some_and(|s| s != slug) {
            continue;
        }
        let sim = GpuSimulation::new(
            &device,
            Config {
                spacing: if quick { 0.035 } else { 0.020 },
                kernels: if quick { 100 } else { 360 },
                scene,
            },
        );
        let initial = sim.read_particles(&device, &queue)?;
        let width = 960;
        let height = 960;
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("benchmark render"),
            size: wgpu::Extent3d {
                width,
                height,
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
        let renderer = Renderer::new(
            &device,
            &sim,
            width,
            height,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let mut tool = Tool::default();
        let mut times = Vec::new();
        for tick in 0..steps {
            let t = tick as f32 * DT;
            tool.previous = tool.position;
            tool.active = t > 0.3 && (scene != Scene::Channel || t < 4.2);
            tool.position = match scene {
                Scene::Pan | Scene::Pile => {
                    Vec3::new((t * 1.7).cos() * 0.30, (t * 1.7).sin() * 0.30, 0.05)
                }
                Scene::Pull => Vec3::new(
                    0.16 + (t * 0.10).min(0.30),
                    0.0,
                    0.05 + (t * 0.05).min(0.25),
                ),
                Scene::Tensile => {
                    Vec3::new(0.30 + ((t - 0.60) * 0.16).clamp(0.0, 0.42), 0.0, 0.055)
                }
                Scene::Channel => Vec3::new(-0.55 + (t * 0.3).min(1.1), 0.0, 0.035),
            };
            if tick == 0 {
                tool.previous = tool.position;
            }
            let start = Instant::now();
            let mut encoder = device.create_command_encoder(&Default::default());
            sim.encode_tick(&queue, &mut encoder, tool);
            renderer.encode(&queue, &mut encoder, &sim, &view, tool);
            queue.submit(Some(encoder.finish()));
            device.poll(wgpu::Maintain::Wait);
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            if scene == Scene::Tensile && tick % 15 == 0 {
                let snapshot = sim.read_particles(&device, &queue)?;
                let report = sim.material_diagnostics(&device, &queue, &snapshot)?;
                println!(
                    "tensile t={t:.3} gap={:.3}: {report:?}",
                    0.5 + 2.0 * (tool.position.x - 0.30)
                );
            }
            if args.iter().any(|a| a == "--sequence")
                && tick % 30 == 0
                && let Some(path) = args.windows(2).find(|w| w[0] == "--capture").map(|w| &w[1])
            {
                capture(
                    &device,
                    &queue,
                    &output,
                    width,
                    height,
                    &format!("{path}-{slug}-{tick:04}.ppm"),
                )?;
            }
        }
        let final_state = sim.read_particles(&device, &queue)?;
        let mut max_speed = 0.0f32;
        let mut moved = 0.0;
        let mut max_height = 0.0f32;
        for (a, b) in initial.iter().zip(&final_state) {
            ensure!(
                b.position
                    .iter()
                    .chain(b.velocity.iter())
                    .all(|f| f.is_finite()),
                "nonfinite particle in {slug}"
            );
            let p = Vec3::from_slice(&b.position);
            ensure!(p.z >= b.position[3] - 0.002, "particle under pan: {p:?}");
            ensure!(p.truncate().length() < 0.84, "escaped pan");
            ensure!(p.z < 2.0, "explosive height");
            max_speed = max_speed.max(Vec3::from_slice(&b.velocity).length());
            max_height = max_height.max(p.z);
            moved += p.distance(Vec3::from_slice(&a.position));
        }
        let diagnostics =
            sim_core::diagnostics::measure(&final_state, sim.cheese_count, sim.config, tool);
        println!("{slug} residuals: {diagnostics:?}");
        let (bonds, damage) = sim.bond_metrics(&device, &queue)?;
        times.sort_by(f64::total_cmp);
        println!(
            "{slug}: {} particles, {} kernels; p50 {:.2} ms, p95 {:.2} ms (synchronized simulation + 960px render); mean displacement {:.4} m, max z {:.3}, speed {:.2}, bonds {bonds}, damage {damage:.2}",
            sim.cheese_count,
            sim.body_count,
            times[times.len() / 2],
            times[(times.len() * 95 / 100).min(times.len() - 1)],
            moved / final_state.len() as f32,
            max_height,
            max_speed
        );
        if let Some(path) = args.windows(2).find(|w| w[0] == "--capture").map(|w| &w[1]) {
            capture(
                &device,
                &queue,
                &output,
                width,
                height,
                &format!("{path}-{slug}.ppm"),
            )?;
        }
    }
    Ok(())
}
fn capture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    path: &str,
) -> Result<()> {
    let pitch = (width * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("capture"),
        size: (pitch * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::ImageCopyTexture {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::ImageCopyBuffer {
            buffer: &buffer,
            layout: wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let data = sim_core::read_buffer(device, queue, &buffer, (pitch * height) as u64)?;
    let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
    for row in data.chunks(pitch as usize) {
        for pixel in row[..width as usize * 4].chunks(4) {
            ppm.extend_from_slice(&pixel[..3]);
        }
    }
    std::fs::write(path, ppm)?;
    println!("Capture: {path}");
    Ok(())
}
