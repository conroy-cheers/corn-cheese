//! GPU bowl. The app and benchmark use the same simulation and indirect draw path.
mod checkpoint;
mod scene;
pub(crate) mod temporal;
#[cfg(test)]
mod tests;
use crate::continuum::render::{RenderSettings, Renderer};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
pub use scene::*;
use wgpu::{Buffer, BufferUsages as Usage, Device, Queue, util::DeviceExt};
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct Particle {
    /// xyz and contact radius in metres.
    pub position: [f32; 4],
    /// Previous substep position and remaining bulk mass fraction.
    pub previous: [f32; 4],
    /// m/s and temperature in Celsius.
    pub velocity: [f32; 4],
    /// Cheese stores compression, pressure and density in xyz. Corn stores
    /// its transverse axis in the first proxy and spin in the second.
    /// Both use w for the last pre-projection overlap.
    pub wet: [f32; 4],
}
impl Particle {
    fn new(p: Vec3, r: f32) -> Self {
        Self {
            position: p.extend(r).to_array(),
            previous: p.extend(0.).to_array(),
            velocity: [0., 0., 0., 70.],
            wet: [0.; 4],
        }
    }
    pub fn pos(&self) -> Vec3 {
        Vec3::from_slice(&self.position)
    }
}
// Packed above the visibility bit of Params.display.w in the compute shaders.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coating {
    #[default]
    Hybrid = 0,
    Mesh = 1,
    /// Draw hybrid while also advancing the original film for matched captures.
    Compare = 2,
}

#[derive(Clone, Copy, Debug)]
pub struct Controls {
    pub pose: Pose,
    pub cooling: f32,
    pub viscosity: f32,
    pub wetting: f32,
    pub elasticity: f32,
    pub cohesion: f32,
    pub thermal_view: bool,
    pub points: bool,
    /// Show the deposited film and contact meniscus without affecting mechanics.
    pub show_coating: bool,
    pub coating: Coating,
    /// Stabilize the shaded scene before compositing the controls.
    pub temporal: bool,
    /// Reproject the moving strand surface as well as the camera.
    pub strand_motion: bool,
    /// Follow the reconstructed fluid using parcel movement between draws.
    pub fluid_motion: bool,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            pose: Pose::default(),
            cooling: 0.,
            viscosity: 0.68,
            wetting: 1.,
            elasticity: 1.,
            cohesion: 1.,
            thermal_view: false,
            points: false,
            show_coating: true,
            coating: Coating::Hybrid,
            temporal: true,
            strand_motion: true,
            fluid_motion: true,
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    counts: [u32; 4],
    goal: [f32; 4],
    settings: [f32; 4],
    material: [f32; 4],
    display: [u32; 4],
}
impl Params {
    fn new(c: Config, n: u32, len: u32, u: Controls) -> Self {
        Self {
            counts: [len, n, c.substeps, c.tensile as u32],
            goal: u.pose.center.extend(u.pose.pitch).to_array(),
            settings: [
                u.pose.yaw,
                c.spacing,
                1. / (60. * c.substeps as f32),
                u.cooling,
            ],
            material: [u.viscosity, u.wetting, u.elasticity, u.cohesion],
            display: [
                u.thermal_view as u32,
                u.points as u32,
                c.seed,
                u.show_coating as u32 | ((u.coating as u32) << 1),
            ],
        }
    }
}
struct Passes {
    group: wgpu::BindGroup,
    stages: std::collections::BTreeMap<String, wgpu::ComputePipeline>,
}
impl Passes {
    fn new(d: &Device, src: &str, names: &[&str], buffers: &[(u32, &Buffer)]) -> Self {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(names[0]),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "const SECTORS = {SECTORS}u; const RINGS = {RINGS}u; const ROOT_STEPS = {ROOT_STEPS}u; const RINGS_PER_PULL = {RINGS_PER_PULL}u;\n{}\n{}",
                    include_str!("common.wgsl"),
                    src
                )
                .into(),
            ),
        });
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &buffers
                .iter()
                .map(|&(i, _)| wgpu::BindGroupLayoutEntry {
                    binding: i,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: if i == 0 {
                            wgpu::BufferBindingType::Uniform
                        } else {
                            wgpu::BufferBindingType::Storage { read_only: false }
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect::<Vec<_>>(),
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &buffers
                .iter()
                .map(|&(i, b)| wgpu::BindGroupEntry {
                    binding: i,
                    resource: b.as_entire_binding(),
                })
                .collect::<Vec<_>>(),
        });
        let pipeline = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let stages = names
            .iter()
            .map(|name| {
                (
                    name.to_string(),
                    d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(name),
                        layout: Some(&pipeline),
                        module: &module,
                        entry_point: name,
                    }),
                )
            })
            .collect();
        Self { group, stages }
    }
    fn dispatch<'a>(&'a self, p: &mut wgpu::ComputePass<'a>, stage: &str, n: u32) {
        if n != 0 {
            p.set_pipeline(&self.stages[stage]);
            p.dispatch_workgroups(n.div_ceil(64), 1, 1);
        }
    }
}
fn storage(d: &Device, size: u64, label: &str, extra: Usage) -> Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(256),
        usage: Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST | extra,
        mapped_at_creation: false,
    })
}
// All rings share the two poles. Each workgroup holds one complete skin.
const SECTORS: u64 = 24;
const RINGS: u64 = 14;
const FILM_SITES: u64 = SECTORS * (RINGS - 1) + 2;
// Six directional samples, the optional reference mesh, and its validity bit.
const FILM_STRIDE: u64 = 6 + FILM_SITES + 1;
const _: () = assert!(FILM_SITES * 48 <= 16384);
const ROOT_STEPS: u64 = 8;
const RINGS_PER_PULL: u64 = 61;
// Eleven shading floats and a packed Uint16x4 backward motion attribute.
pub(crate) const BOWL_VERTEX_BYTES: u64 = 52;
const FIELD: u32 = 112 * 112 * 112;
const GRID: u32 = 32 * 32 * 32;
// Each candidate column reserves two vec4s for the reference and packed position.
// The header holds two counters (padded to vec4 alignment), then GRID ranges.
const CANDIDATE_CAPACITY: u64 = 192;
const MAX_VERTICES: u64 = 2_100_000;
pub struct Bowl {
    pub config: Config,
    pub cheese: u32,
    pub len: u32,
    params: Buffer,
    controls: std::cell::Cell<Controls>,
    frame: std::cell::Cell<temporal::Frame>,
    particles: Buffer,
    motor: Buffer,
    links: Buffer,
    threads: Buffer,
    coating: Buffer,
    physics: Passes,
    saved: [Buffer; 4],
    recovery: Passes,
    surface: Passes,
    corn: Passes,
    field: Buffer,
    vertices: Buffer,
    args: Buffer,
}
impl Bowl {
    pub fn new(d: &Device, c: Config) -> Self {
        assert!(c.valid());
        let (initial, n) = seed(c);
        let len = initial.len() as u32;
        let params = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bowl parameters"),
            contents: bytemuck::bytes_of(&Params::new(c, n, len, Controls::default())),
            usage: Usage::UNIFORM | Usage::COPY_DST,
        });
        let empty = Usage::empty();
        let initialized = |label, bytes: &[u8]| {
            d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytes,
                usage: Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST,
            })
        };
        let particles = if initial.is_empty() {
            storage(d, 256, "empty", empty)
        } else {
            initialized("food", bytemuck::cast_slice(&initial))
        };
        let motor = initialized("motor", bytemuck::cast_slice(&motor_start()));
        let links = storage(d, n as u64 * 3 * 48, "memory", empty);
        let threads = storage(d, n as u64 * 3 * 160, "strand nodes", empty);
        let grid = storage(d, (2 * GRID + len * 3) as u64 * 4, "grid", empty);
        let scratch = storage(d, len as u64 * 64, "contact", empty);
        // Candidate columns use the particle count as stride, so adjacent lanes
        // read adjacent IDs. A dense particle can fall back to an exhaustive scan.
        // WGSL requires at least one aligned element after the fixed header
        // even when a scene contains only the spoon and bowl.
        let candidates = storage(
            d,
            (u64::from(len.max(1)) * (CANDIDATE_CAPACITY + 8) + 4 + 4 * GRID as u64) * 4,
            "neighbors",
            empty,
        );
        let coating = storage(
            d,
            (len - n) as u64 / 2 * FILM_STRIDE * 4,
            "kernel coating",
            empty,
        );
        let physics = Passes::new(
            d,
            &format!(
                "const CAPACITY = {CANDIDATE_CAPACITY}u;\n{}",
                include_str!("physics.wgsl")
            ),
            &[
                "drive",
                "relieve",
                "predict",
                "clear",
                "countBins",
                "reserve",
                "history",
                "density",
                "solve",
                "apply",
                "tension",
                "velocity",
                "commit",
                "reaction",
                "coat",
                "wetKernel",
                "extract",
                "debit",
                "neighbors",
                "pack",
                "contact",
                "polish",
            ],
            &[
                (0, &params),
                (1, &particles),
                (2, &grid),
                (3, &links),
                (4, &threads),
                (5, &motor),
                (6, &scratch),
                (7, &candidates),
                (8, &coating),
            ],
        );
        let field = storage(
            d,
            // Four density/occupancy channels and five flow moment channels.
            FIELD as u64 * 9 * 4,
            "density, corn, filtered surface, strand occupancy and flow",
            empty,
        );
        let vertices = storage(
            d,
            MAX_VERTICES * BOWL_VERTEX_BYTES,
            "bowl triangles",
            Usage::VERTEX,
        );
        let args = storage(d, 256, "draw count", Usage::INDIRECT);
        // Mesh scratch shares one storage binding. Each endpoint has a
        // direction/strength vec4 and ROOT_STEPS+1 samples of the strand.
        // A parcel anchors at most one live pull. Two snapshots of its
        // adaptive sections allow a same-tick rebuild without losing motion.
        let snapshot = 16 + RINGS_PER_PULL * 32;
        // Three two-position histories for the parcel and its two density
        // contributions at a strand foot and over the spoon lip.
        let root_size = 16 * (ROOT_STEPS + 3) + 2 * snapshot + 3 * 32;
        let net = storage(
            d,
            16 + FIELD as u64 * 32 + u64::from(n.max(1)) * root_size,
            "surface net and strand roots",
            empty,
        );
        let skin = concat!(
            include_str!("surface.wgsl"),
            "\n",
            include_str!("flow.wgsl")
        );
        let geometry = concat!(
            "\n",
            include_str!("filaments.wgsl"),
            "\n",
            include_str!("motion.wgsl"),
            "\n",
            include_str!("webs.wgsl")
        );
        let surface = Passes::new(
            d,
            &format!("{skin}{geometry}"),
            &[
                "splat",
                "roots",
                "filterSurface",
                "cells",
                "faces",
                "solids",
                "filaments",
                "webs",
            ],
            &[
                (0, &params),
                (1, &particles),
                (2, &field),
                (3, &links),
                (4, &threads),
                (5, &motor),
                (6, &vertices),
                (7, &args),
                (8, &net),
            ],
        );
        // Keep each pipeline within the eight storage bindings on the device.
        let corn = Passes::new(
            d,
            skin,
            &["kernels"],
            &[
                (0, &params),
                (1, &particles),
                (2, &field),
                (5, &motor),
                (6, &vertices),
                (7, &args),
                (9, &coating),
            ],
        );
        let saved = [&particles, &links, &threads, &motor]
            .map(|b| storage(d, b.size(), "last accepted tick", empty));
        let recovery = Passes::new(
            d,
            include_str!("recover.wgsl"),
            &["recover"],
            &[
                (0, &params),
                (1, &particles),
                (2, &saved[0]),
                (3, &links),
                (4, &threads),
                (5, &motor),
                (6, &saved[1]),
                (7, &saved[2]),
                (8, &saved[3]),
            ],
        );
        Self {
            config: c,
            controls: std::cell::Cell::new(Controls::default()),
            frame: std::cell::Cell::new(temporal::Frame::new()),
            cheese: n,
            len,
            params,
            particles,
            motor,
            links,
            threads,
            coating,
            physics,
            saved,
            recovery,
            surface,
            corn,
            field,
            vertices,
            args,
        }
    }
    pub fn reset(&self, q: &Queue) {
        self.frame.set(temporal::Frame::new());
        let (p, _) = seed(self.config);
        if !p.is_empty() {
            q.write_buffer(&self.particles, 0, bytemuck::cast_slice(&p));
        }
        q.write_buffer(&self.motor, 0, bytemuck::cast_slice(&motor_start()));
        for buffer in [&self.links, &self.threads, &self.coating] {
            q.write_buffer(buffer, 0, &vec![0; buffer.size() as usize]);
        }
    }
    pub fn controls(&self, q: &Queue, u: Controls) {
        self.controls.set(u);
        q.write_buffer(
            &self.params,
            0,
            bytemuck::bytes_of(&Params::new(self.config, self.cheese, self.len, u)),
        );
    }
    /// Encode exactly one 60 Hz tick. Caller submits between different controls.
    pub fn tick<'a>(&'a self, e: &'a mut wgpu::CommandEncoder) {
        self.frame.set(self.frame.get().next());
        for (source, dest) in [&self.particles, &self.links, &self.threads, &self.motor]
            .into_iter()
            .zip(&self.saved)
        {
            e.copy_buffer_to_buffer(source, 0, dest, 0, source.size());
        }
        let mut p = e.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bowl mechanics"),
            timestamp_writes: None,
        });
        p.set_bind_group(0, &self.physics.group, &[]);
        let run = |pass: &mut wgpu::ComputePass<'a>, i, n| self.physics.dispatch(pass, i, n);
        let refresh = |pass: &mut wgpu::ComputePass<'a>| {
            run(pass, "clear", GRID);
            run(pass, "countBins", self.len);
            run(pass, "reserve", GRID);
            run(pass, "pack", self.len);
            run(pass, "neighbors", self.len);
        };
        for _ in 0..self.config.substeps {
            run(&mut p, "drive", 1);
            run(&mut p, "predict", self.len);
            run(&mut p, "relieve", 1);
            refresh(&mut p);
            run(&mut p, "history", self.cheese);
            run(&mut p, "extract", self.cheese * 3);
            run(&mut p, "debit", self.len);
            for _ in 0..self.config.iterations {
                refresh(&mut p);
                run(&mut p, "density", self.len);
                run(&mut p, "tension", self.cheese * 3);
                run(&mut p, "solve", self.len);
                run(&mut p, "apply", self.len);
                run(&mut p, "relieve", 1);
            }
            for _ in 0..6 {
                refresh(&mut p);
                run(&mut p, "contact", self.len);
                run(&mut p, "polish", self.len);
            }
            refresh(&mut p);
            run(&mut p, "velocity", self.len);
            run(&mut p, "commit", self.len);
            run(&mut p, "reaction", 1);
        }
        // The optional reference pass can initialize from the previous
        // directional samples. Both histories advance only on accepted ticks.
        if self.cheese != 0 {
            let kernels = (self.len - self.cheese) / 2;
            if self.controls.get().coating != Coating::Hybrid {
                run(&mut p, "coat", kernels * 64);
            }
            run(&mut p, "wetKernel", kernels * 6);
        }
        p.set_bind_group(0, &self.recovery.group, &[]);
        self.recovery
            .dispatch(&mut p, "recover", (self.cheese * 3).max(self.len).max(1));
    }
    pub fn reconstruct(&self, e: &mut wgpu::CommandEncoder) {
        e.clear_buffer(&self.field, 0, None);
        e.clear_buffer(&self.args, 0, None);
        {
            let mut p = e.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bowl reconstruction"),
                timestamp_writes: None,
            });
            p.set_bind_group(0, &self.surface.group, &[]);
            let mut run = |i, n| self.surface.dispatch(&mut p, i, n);
            run("splat", self.len);
            if self.cheese > 0 {
                run("roots", self.cheese * 3 * 6);
                run("filterSurface", FIELD);
                run("cells", FIELD);
                run("faces", FIELD);
            }
            run("solids", 128 * 27);
            // Each link owns one workgroup of cross sections.
            run("filaments", self.cheese * 3 * 64);
            run("webs", self.cheese * 3 * 64);
            p.set_bind_group(0, &self.corn.group, &[]);
            self.corn
                .dispatch(&mut p, "kernels", (self.len - self.cheese) / 2 * 64);
        }
    }
    pub fn draw(
        &self,
        q: &Queue,
        e: &mut wgpu::CommandEncoder,
        r: &Renderer,
        target: &wgpu::TextureView,
        settings: RenderSettings,
    ) {
        let u = self.controls.get();
        let screen = self.cheese != 0
            && self.len > self.cheese
            && u.show_coating
            && !u.thermal_view
            && !u.points
            && u.wetting > 0.
            && u.coating != Coating::Mesh;
        let filter = r
            .temporal
            .as_ref()
            .filter(|_| u.temporal && !u.points && !u.thermal_view);
        r.draw_indirect(
            q,
            e,
            filter.map_or(target, |f| &f.scene),
            settings,
            (&self.vertices, &self.args),
            if screen { u.wetting } else { 0. },
        );
        if let Some(filter) = filter {
            filter.resolve(q, e, target, settings, self.frame.get(), u);
        }
    }
    /// Small async copy for the live UI. No parcel readback or device wait.
    pub fn telemetry(&self, d: &Device, q: &Queue) -> std::sync::mpsc::Receiver<[f32; 32]> {
        let staging = std::sync::Arc::new(d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bowl telemetry"),
            size: 128,
            usage: Usage::COPY_DST | Usage::MAP_READ,
            mapped_at_creation: false,
        }));
        let mut e = d.create_command_encoder(&Default::default());
        e.copy_buffer_to_buffer(&self.motor, 0, &staging, 0, 128);
        q.submit(Some(e.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        let buffer = staging.clone();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |ok| {
            if ok.is_ok() {
                let _ = tx.send(bytemuck::pod_read_unaligned(
                    &buffer.slice(..).get_mapped_range(),
                ));
            }
        });
        rx
    }
    pub fn read(&self, d: &Device, q: &Queue) -> anyhow::Result<(Vec<Particle>, [f32; 32])> {
        let raw = crate::read_buffer(d, q, &self.particles, self.particles.size())?;
        let state = crate::read_buffer(d, q, &self.motor, 128)?;
        let draw = crate::read_buffer(d, q, &self.args, 20)?;
        anyhow::ensure!(
            u32::from_ne_bytes(draw[0..4].try_into()?) as u64 <= MAX_VERTICES
                && draw[16..20] == [0; 4],
            "surface overflow"
        );
        Ok((
            bytemuck::cast_slice(&raw)[..self.len as usize].to_vec(),
            bytemuck::pod_read_unaligned(&state),
        ))
    }
}
fn motor_start() -> [f32; 32] {
    let mut m = [0.; 32];
    m[28] = 22.;
    m[29] = 70.;
    let p = Pose::default();
    m[..4].copy_from_slice(&p.center.extend(p.pitch).to_array());
    m[4..8].copy_from_slice(&p.center.extend(p.pitch).to_array());
    m
}
