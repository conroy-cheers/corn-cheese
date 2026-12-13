//! GPU-resident shallow 3D viscoelastic food simulation.
//! Positions use metres, time seconds, and z points out of the pan.
pub mod bowl;
pub mod continuum;
pub mod diagnostics;
mod render;
pub use render::Renderer;

use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use glam::{Quat, Vec3};
use wgpu::util::DeviceExt;

pub const BONDS_PER_PARTICLE: u32 = 6;
pub const GRID_X: u32 = 40;
pub const GRID_Z: u32 = 16;
pub const CELLS: u32 = GRID_X * GRID_X * GRID_Z;
pub const SUBSTEPS: u32 = 3;
pub const ITERATIONS: u32 = 5;
const MAX_SUBSTEPS: u32 = 8;
pub const DT: f32 = 1.0 / 60.0;

/// Numerical resolution; material parameters remain separate.
#[derive(Clone, Copy, Debug)]
pub struct SolverConfig {
    pub substeps: u32,
    pub iterations: u32,
    pub contact_iterations: u32,
}
impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            substeps: SUBSTEPS,
            iterations: ITERATIONS,
            contact_iterations: 2,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Particle {
    pub position: [f32; 4], // xyz, collision radius
    pub previous: [f32; 4], // xyz, inverse mass
    pub velocity: [f32; 4], // xyz, phase: cheese=0, corn=1
    pub local: [f32; 4],    // rigid rest offset or cheese reference position
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Body {
    pub center: [f32; 4],
    pub rotation: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Bond {
    ends: [u32; 4],     // a, b (MAX=empty), next at a, next at b
    material: [f32; 4], // rest, lambda, contact age, damage
    delta: [f32; 4],    // xyz correction, w birth length (persists through plastic relaxation)
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    counts: [u32; 4],        // particles, cheese, bodies, bonds
    domain: [f32; 4],        // pan radius, support, spacing, density normalization
    material: [f32; 4],      // viscosity /s, compliance, relaxation time, break ratio
    tool: [f32; 4],          // xyz, active
    tool_previous: [f32; 4], // xyz, radius
    step: [f32; 4],          // dt, adhesion, cohesion, yield strain
    settings: [u32; 4],
}
#[derive(Clone, Copy, Debug)]
pub struct Material {
    pub viscosity: f32,
    pub compliance: f32,
    pub relaxation_time: f32,
    pub break_ratio: f32,
    pub adhesion: f32,
    pub cohesion: f32,
    pub yield_strain: f32,
}
impl Default for Material {
    fn default() -> Self {
        Self {
            viscosity: 35.0,
            compliance: 0.00003,
            relaxation_time: 0.35,
            break_ratio: 3.2,
            adhesion: 0.6,
            cohesion: 0.12,
            yield_strain: 0.25,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Tool {
    pub position: Vec3,
    pub previous: Vec3,
    pub radius: f32,
    pub active: bool,
}
impl Default for Tool {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 0.0, 0.055),
            previous: Vec3::new(0.0, 0.0, 0.055),
            radius: 0.085,
            active: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Pan,
    Pull,
    Pile,
    Channel,
    Tensile,
}
impl Scene {
    pub const ALL: [Self; 5] = [
        Self::Pan,
        Self::Pull,
        Self::Pile,
        Self::Channel,
        Self::Tensile,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Pan => "Pan",
            Self::Pull => "Cheese pull",
            Self::Pile => "Kernel pile",
            Self::Channel => "Scrape channel",
            Self::Tensile => "Controlled tensile test",
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub spacing: f32,
    pub kernels: u32,
    pub scene: Scene,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            spacing: 0.020,
            kernels: 360,
            scene: Scene::Pan,
        }
    }
}

pub struct InitialState {
    pub particles: Vec<Particle>,
    pub bodies: Vec<Body>,
    pub cheese_count: u32,
    pub density_normalization: f32,
}
fn proxy_offsets() -> [Vec3; 4] {
    [
        Vec3::new(-0.020, -0.008, 0.0),
        Vec3::new(0.020, -0.008, 0.0),
        Vec3::new(0.0, 0.012, -0.005),
        Vec3::new(0.0, 0.004, 0.005),
    ]
}
pub fn initial_state(config: Config) -> InitialState {
    assert!((0.018..=0.045).contains(&config.spacing));
    assert!(config.kernels <= 800);
    let s = config.spacing;
    let mut bodies = Vec::new();
    if matches!(config.scene, Scene::Pan | Scene::Pile) {
        for i in 0..config.kernels {
            let angle = i as f32 * 2.3999631;
            let radius = ((i as f32 + 0.5) / config.kernels.max(1) as f32).sqrt()
                * if config.scene == Scene::Pile {
                    0.32
                } else {
                    0.70
                };
            let center = Vec3::new(
                angle.cos() * radius,
                angle.sin() * radius,
                0.035
                    + if config.scene == Scene::Pile {
                        (i % 4) as f32 * 0.025
                    } else {
                        0.042 * ((i * 17 % 31) as f32 / 31.0)
                    },
            );
            let q = Quat::from_rotation_z(angle + 0.7) * Quat::from_rotation_x(0.25 * angle.sin());
            bodies.push(Body {
                center: center.extend(0.0).to_array(),
                rotation: q.to_array(),
            });
        }
    }
    let mut particles = Vec::new();
    let extent = (0.73 / s).ceil() as i32;
    for z in 0..(0.08 / s).round().max(2.0) as i32 {
        for y in -extent..=extent {
            for x in -extent..=extent {
                let hash = |salt: i32| {
                    let mut v = (x.wrapping_mul(73856093)
                        ^ y.wrapping_mul(19349663)
                        ^ (z + salt).wrapping_mul(83492791)) as u32;
                    v = v.wrapping_mul(1664525).wrapping_add(1013904223);
                    (v >> 8) as f32 / 16777216.0 - 0.5
                };
                let p = Vec3::new(
                    (x as f32 + hash(1) * 0.22) * s,
                    (y as f32 + hash(7) * 0.22) * s,
                    s * 0.53 + z as f32 * s + hash(13) * s * 0.045,
                );
                let inside = match config.scene {
                    Scene::Pan | Scene::Pile => p.truncate().length() < 0.72,
                    Scene::Pull => p.x.abs() < 0.34 && p.y.abs() < 0.13,
                    Scene::Tensile => {
                        p.x.abs() < 0.34 && p.y.abs() < 0.055 + 0.085 * (p.x.abs() / 0.34).powi(2)
                    }
                    Scene::Channel => p.x.abs() < 0.52 && p.y.abs() < 0.42,
                };
                if !inside {
                    continue;
                }
                if bodies.iter().any(|body| {
                    let c = Vec3::from_slice(&body.center);
                    let q = Quat::from_array(body.rotation);
                    proxy_offsets()
                        .iter()
                        .any(|o| p.distance(c + q * *o) < 0.019 + s * 0.48)
                }) {
                    continue;
                }
                particles.push(Particle {
                    position: p.extend(s * 0.50).to_array(),
                    previous: p
                        .extend(
                            if (config.scene == Scene::Pull && p.x < -0.25)
                                || (config.scene == Scene::Tensile && p.x.abs() > 0.25)
                            {
                                0.0
                            } else {
                                1.0
                            },
                        )
                        .to_array(),
                    velocity: [0.0; 4],
                    local: p.extend(0.0).to_array(),
                });
            }
        }
    }
    let cheese_count = particles.len() as u32;
    for body in &bodies {
        let c = Vec3::from_slice(&body.center);
        let q = Quat::from_array(body.rotation);
        for o in proxy_offsets() {
            let p = c + q * o;
            particles.push(Particle {
                position: p.extend(0.019).to_array(),
                previous: p.extend(0.35 * (s / 0.02).powi(3)).to_array(),
                velocity: [0.0, 0.0, 0.0, 1.0],
                local: o.extend(0.0).to_array(),
            });
        }
    }
    let mut norm = 0.0;
    for z in -3..=3 {
        for y in -3..=3 {
            for x in -3..=3 {
                let q2 = Vec3::new(x as f32, y as f32, z as f32).length_squared() / 2.1_f32.powi(2);
                norm += (1.0 - q2).max(0.0).powi(3);
            }
        }
    }
    InitialState {
        particles,
        bodies,
        cheese_count,
        density_normalization: norm,
    }
}

pub struct GpuSimulation {
    pub particles: wgpu::Buffer,
    pub bodies: wgpu::Buffer,
    pub bonds: wgpu::Buffer,
    pub(crate) scratch: wgpu::Buffer,
    pub particle_count: u32,
    pub cheese_count: u32,
    pub body_count: u32,
    pub config: Config,
    pub material: Material,
    pub solver: SolverConfig,
    params: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    pipelines: Vec<wgpu::ComputePipeline>,
    normalization: f32,
    tick: std::cell::Cell<u32>,
}
impl GpuSimulation {
    pub fn new(device: &wgpu::Device, config: Config) -> Self {
        Self::from_state(device, config, initial_state(config))
    }
    fn from_state(device: &wgpu::Device, config: Config, state: InitialState) -> Self {
        let particle_count = state.particles.len() as u32;
        let storage = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST;
        let particles = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("food particles"),
            contents: bytemuck::cast_slice(&state.particles),
            usage: storage,
        });
        let dummy_body = [Body::zeroed()];
        let bodies = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("rigid kernel poses"),
            contents: bytemuck::cast_slice(if state.bodies.is_empty() {
                &dummy_body
            } else {
                &state.bodies
            }),
            usage: storage,
        });
        let bond_count = state.cheese_count * BONDS_PER_PARTICLE;
        let initial_bonds: Vec<_> = (0..bond_count)
            .map(|i| Bond {
                ends: [i / BONDS_PER_PARTICLE, u32::MAX, u32::MAX, u32::MAX],
                material: [0.0; 4],
                delta: [0.0; 4],
            })
            .collect();
        let bonds = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("persistent material bonds"),
            contents: bytemuck::cast_slice(&initial_bonds),
            usage: storage,
        });
        let scratch = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("solver scratch"),
            size: particle_count as u64 * 32,
            usage: storage,
            mapped_at_creation: false,
        });
        // Histogram, prefix starts, scatter cursors, sorted IDs, bond adjacency heads.
        let grid = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("count scan scatter grid"),
            size: (CELLS * 3 + particle_count * 3 + 800) as u64 * 4,
            usage: storage,
            mapped_at_creation: false,
        });
        let attachments = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("persistent spoon attachments"),
            size: particle_count as u64 * 16,
            usage: storage,
            mapped_at_creation: false,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("substep uniforms"),
            size: MAX_SUBSTEPS as u64 * 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64),
            },
            count: None,
        }];
        for binding in 1..=6 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("simulation layout"),
            entries: &entries,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("simulation buffers"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &params,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: scratch.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: grid.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: bonds.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: bodies.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: attachments.as_entire_binding(),
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("food solver"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sim.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("simulation pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let names = [
            "predict",
            "clear_grid",
            "count_cells",
            "scan_cells",
            "scatter",
            "update_bonds",
            "link_bonds",
            "density",
            "solve_bonds",
            "solve",
            "apply",
            "rigid",
            "velocity",
            "viscosity",
            "apply_velocity",
            "scan_totals",
            "add_offsets",
            "surface_shape",
            "gather_bonds",
            "contact_polish",
        ];
        let pipelines = names
            .iter()
            .map(|name| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: name,
                })
            })
            .collect();
        Self {
            particles,
            bodies,
            bonds,
            scratch,
            particle_count,
            cheese_count: state.cheese_count,
            body_count: state.bodies.len() as u32,
            config,
            material: Material::default(),
            solver: SolverConfig::default(),
            params,
            bind_group,
            pipelines,
            normalization: state.density_normalization,
            tick: std::cell::Cell::new(0),
        }
    }
    /// Encode one fixed 1/60 s tick. Submit before encoding another tick (uniforms are reused).
    pub fn encode_tick(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, tool: Tool) {
        let substeps = self.solver.substeps;
        assert!((1..=MAX_SUBSTEPS).contains(&substeps));
        assert!((1..=16).contains(&self.solver.iterations));
        assert!(self.solver.contact_iterations <= 8);
        let mut data = vec![0u8; substeps as usize * 256];
        for sub in 0..substeps {
            let p = tool
                .previous
                .lerp(tool.position, (sub + 1) as f32 / substeps as f32);
            let prev = tool
                .previous
                .lerp(tool.position, sub as f32 / substeps as f32);
            let params = Params {
                counts: [
                    self.particle_count,
                    self.cheese_count,
                    self.body_count,
                    self.cheese_count * BONDS_PER_PARTICLE,
                ],
                domain: [
                    0.82,
                    self.config.spacing * 2.1,
                    self.config.spacing,
                    self.normalization,
                ],
                material: [
                    self.material.viscosity,
                    self.material.compliance * (self.config.spacing / 0.02).powi(2),
                    self.material.relaxation_time,
                    self.material.break_ratio,
                ],
                tool: p.extend(if tool.active { 1.0 } else { 0.0 }).to_array(),
                tool_previous: prev.extend(tool.radius).to_array(),
                step: [
                    DT / substeps as f32,
                    self.material.adhesion,
                    self.material.cohesion,
                    self.material.yield_strain,
                ],
                settings: [
                    self.config.scene as u32,
                    self.solver.iterations,
                    sub,
                    self.tick.get(),
                ],
            };
            let bytes = bytemuck::bytes_of(&params);
            data[sub as usize * 256..sub as usize * 256 + bytes.len()].copy_from_slice(bytes);
        }
        queue.write_buffer(&self.params, 0, &data);
        self.tick.set(self.tick.get().wrapping_add(1));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("shallow 3D food tick"),
            timestamp_writes: None,
        });
        for sub in 0..substeps {
            pass.set_bind_group(0, &self.bind_group, &[sub * 256]);
            let mut dispatch = |index: usize, count: u32| {
                pass.set_pipeline(&self.pipelines[index]);
                pass.dispatch_workgroups(count.div_ceil(64).max(1), 1, 1);
            };
            dispatch(0, self.particle_count);
            dispatch(1, CELLS.max(self.particle_count));
            dispatch(2, self.particle_count);
            dispatch(3, CELLS);
            dispatch(15, 64);
            dispatch(16, CELLS);
            dispatch(4, self.particle_count);
            dispatch(5, self.cheese_count);
            dispatch(6, self.cheese_count * BONDS_PER_PARTICLE);
            for _ in 0..self.solver.iterations {
                dispatch(8, self.cheese_count * BONDS_PER_PARTICLE);
                dispatch(18, self.particle_count);
                dispatch(10, self.particle_count);
                dispatch(1, CELLS);
                dispatch(2, self.particle_count);
                dispatch(3, CELLS);
                dispatch(15, 64);
                dispatch(16, CELLS);
                dispatch(4, self.particle_count);
                dispatch(7, self.particle_count);
                dispatch(9, self.particle_count);
                dispatch(10, self.particle_count);
                dispatch(11, self.body_count);
            }
            let contact_iterations = if self.body_count > 0 {
                self.solver.contact_iterations
            } else {
                0
            };
            for polish in 0..=contact_iterations {
                dispatch(1, CELLS);
                dispatch(2, self.particle_count);
                dispatch(3, CELLS);
                dispatch(15, 64);
                dispatch(16, CELLS);
                dispatch(4, self.particle_count);
                if polish < contact_iterations {
                    dispatch(7, self.particle_count);
                    dispatch(19, self.particle_count);
                    dispatch(10, self.particle_count);
                    dispatch(11, self.body_count);
                }
            }
            dispatch(12, self.particle_count);
            for _ in 0..3 {
                dispatch(13, self.particle_count);
                dispatch(14, self.particle_count);
            }
        }
        pass.set_pipeline(&self.pipelines[17]);
        pass.dispatch_workgroups(self.cheese_count.div_ceil(64), 1, 1);
    }
    pub fn reset(&mut self, device: &wgpu::Device) {
        let material = self.material;
        let solver = self.solver;
        *self = Self::new(device, self.config);
        self.material = material;
        self.solver = solver;
    }
    pub fn read_particles(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<Particle>> {
        let bytes = read_buffer(
            device,
            queue,
            &self.particles,
            self.particle_count as u64 * 64,
        )?;
        Ok(bytemuck::cast_slice(&bytes).to_vec())
    }
    pub fn material_diagnostics(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        particles: &[Particle],
    ) -> Result<diagnostics::MaterialDiagnostics> {
        let data = read_buffer(
            device,
            queue,
            &self.bonds,
            self.cheese_count as u64 * BONDS_PER_PARTICLE as u64 * 48,
        )?;
        let bonds: &[Bond] = bytemuck::cast_slice(&data);
        let mut report = diagnostics::MaterialDiagnostics::default();
        let mut adjacency = vec![Vec::new(); self.cheese_count as usize];
        let dt = DT / self.solver.substeps as f32;
        for bond in bonds.iter().filter(|b| b.ends[1] != u32::MAX) {
            let a = bond.ends[0] as usize;
            let b = bond.ends[1] as usize;
            if bond.material[2] < 0.15 {
                report.pending_bonds += 1;
                continue;
            }
            report.mature_bonds += 1;
            adjacency[a].push(b);
            adjacency[b].push(a);
            let direction = (Vec3::from_slice(&particles[a].position)
                - Vec3::from_slice(&particles[b].position))
            .normalize_or_zero();
            let force = direction.x * bond.material[1] / (dt * dt);
            if particles[a].previous[3] == 0.0 && particles[a].local[0] > 0.25 {
                report.right_grip_force -= force;
            }
            if particles[b].previous[3] == 0.0 && particles[b].local[0] > 0.25 {
                report.right_grip_force += force;
            }
        }
        let mut seen = vec![false; self.cheese_count as usize];
        let mut todo: Vec<_> = particles[..self.cheese_count as usize]
            .iter()
            .enumerate()
            .filter(|(_, p)| p.previous[3] == 0.0 && p.local[0] < -0.25)
            .map(|(i, _)| i)
            .collect();
        while let Some(i) = todo.pop() {
            if seen[i] {
                continue;
            }
            seen[i] = true;
            if particles[i].previous[3] == 0.0 && particles[i].local[0] > 0.25 {
                report.grips_connected = true;
                break;
            }
            todo.extend(adjacency[i].iter().copied().filter(|&j| !seen[j]));
        }
        let width = self.config.spacing * 2.0;
        let bins = (0.30 / width).floor() as usize;
        let mut area = vec![0.0; bins];
        for particle in &particles[..self.cheese_count as usize] {
            let x = particle.position[0] + bins as f32 * width * 0.5;
            if x >= 0.0 && x < bins as f32 * width {
                area[(x / width) as usize] += self.config.spacing.powi(3) / width;
            }
        }
        report.neck_area = area.iter().copied().fold(f32::INFINITY, f32::min);
        Ok(report)
    }
    pub fn bond_metrics(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<(usize, f32)> {
        let bytes = read_buffer(
            device,
            queue,
            &self.bonds,
            self.cheese_count as u64 * BONDS_PER_PARTICLE as u64 * 48,
        )?;
        let bonds: &[Bond] = bytemuck::cast_slice(&bytes);
        let active: Vec<_> = bonds.iter().filter(|b| b.ends[1] != u32::MAX).collect();
        Ok((
            active.len(),
            active.iter().map(|b| b.material[3]).fold(0.0, f32::max),
        ))
    }
}
pub fn read_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    size: u64,
) -> Result<Vec<u8>> {
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("explicit diagnostic readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &staging, 0, size);
    queue.submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv().context("readback callback lost")??;
    let bytes = staging.slice(..).get_mapped_range().to_vec();
    staging.unmap();
    Ok(bytes)
}
pub async fn headless_device() -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    headless_device_with_features(wgpu::Features::empty()).await
}
pub async fn headless_device_with_features(
    required_features: wgpu::Features,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::default();
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .await
        .context("no compute-capable GPU adapter")?;
    let (device, queue) = adapter
        .request_device(
            &wgpu::DeviceDescriptor {
                label: Some("corn cheese GPU"),
                required_features,
                required_limits: wgpu::Limits::default(),
            },
            None,
        )
        .await?;
    Ok((adapter, device, queue))
}

#[cfg(test)]
mod tests;
