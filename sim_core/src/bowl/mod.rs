//! GPU bowl. The app and benchmark use the same simulation and indirect draw path.
mod checkpoint;

// Each 2x2 patch has four distinct corner IDs, so either diagonal gives
// three different basis vectors. Zero is reserved for untagged geometry.
fn wire_corner(col: usize, row: usize) -> u32 {
    1 + (col & 1) as u32 + 2 * (row & 1) as u32
}
#[cfg(not(target_arch = "wasm32"))]
mod opening;
#[cfg(not(target_arch = "wasm32"))]
pub use opening::opening_mesh;
pub(crate) mod culling;
mod scene;
pub(crate) mod screen;
pub(crate) mod skillet;
pub(crate) mod spoon;
pub use spoon::handle_grip;
pub(crate) mod visuals;
pub use visuals::{Effect, MeshSettings, Visuals};
pub(crate) mod temporal;
#[cfg(test)]
mod tests;
use crate::continuum::render::{BowlDraw, RenderSettings, Renderer};
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
pub use scene::*;
use std::time::Duration;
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
    /// Constrain the spoon horizontally to the cursor while solving for height and tilt.
    pub direct_xy: bool,
    /// If present, constrain the projected handle instead of the pivot.
    pub grip: Option<GripRay>,
    pub cooling: f32,
    pub viscosity: f32,
    pub wetting: f32,
    pub elasticity: f32,
    pub cohesion: f32,
    pub thermal_view: bool,
    pub points: bool,
    pub visuals: Visuals,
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
            direct_xy: false,
            grip: None,
            cooling: 0.,
            viscosity: 0.68,
            wetting: 1.,
            elasticity: 1.,
            cohesion: 1.,
            thermal_view: false,
            points: false,
            visuals: Visuals::default(),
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
    disabled: [u32; 4],
    timing: [f32; 4],
    grip: [f32; 4],
}
impl Params {
    fn new(c: Config, n: u32, len: u32, u: Controls) -> Self {
        Self {
            counts: [len, n, c.substeps, c.tensile as u32],
            timing: [0., 0., 0., c.hz as f32],
            grip: [0.; 4],
            goal: u.pose.center.extend(u.pose.pitch).to_array(),
            settings: [
                u.pose.yaw,
                c.spacing,
                1. / (c.hz * c.substeps) as f32,
                u.cooling,
            ],
            material: [u.viscosity, u.wetting, u.elasticity, u.cohesion],
            disabled: u.visuals.uniform(),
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
                    "const SECTORS = {SECTORS}u; const RINGS = {RINGS}u; const ROOT_STEPS = {ROOT_STEPS}u; const RINGS_PER_PULL = {RINGS_PER_PULL}u;\nconst HANDLE_GRIP = vec3f(0.,{},{}); const SKILLET_RIM = {SKILLET_RIM}; const COUNTER_Z = {COUNTER_Z};\n{}\n{}",
                    handle_grip().y, handle_grip().z, include_str!("common.wgsl"),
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
// Dense pan lattice plus a sparse extension for spills. An extra, never
// written sample provides zero density for unallocated neighbors.
const SPILL_SLOTS: u32 = 1 << 16;
impl Config {
    // Keep the same 2 mm lattice. Beyond the compact volume, spills and
    // the edges of high lifts already use the sparse extension.
    fn grid_width(self) -> u32 {
        if self.mobile { 80 } else { 112 }
    }
    fn field_size(self) -> u32 {
        self.grid_width().pow(3) + SPILL_SLOTS
    }
}
const GRID: u32 = 32 * 32 * 32;
// Each candidate column reserves two vec4s for the reference and packed position.
// The header holds two counters (padded to vec4 alignment), then GRID ranges.
const CANDIDATE_CAPACITY: u64 = 192;
// The physical radius of a corn proxy does not shrink with parcel spacing.
const PROXY_CAPACITY: u64 = 384;
// Three ten-bit counts share the fourth word of each reference position.
const _: () = assert!(CANDIDATE_CAPACITY < 1024 && PROXY_CAPACITY < 1024);
const PROXY_LANES: u32 = 16;
const _: () = assert!(PROXY_LANES.is_power_of_two() && PROXY_LANES <= 64);
const MAX_VERTICES: u64 = 2_100_000;

/// Sampled asynchronously after a draw. Physics always includes the full bowl.
#[derive(Clone, Copy, Debug)]
pub struct BowlTelemetry {
    pub motor: [f32; 32],
    pub culled: Option<u32>,
}

#[derive(Clone, Copy)]
struct MeshTick {
    built: u64,
    updated: u64,
    settings: MeshSettings,
}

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
    candidates: Buffer,
    physics: Passes,
    saved: [Buffer; 4],
    recovery: Passes,
    surface: Passes,
    corn: Passes,
    spoon: spoon::Spoon,
    skillet: skillet::Skillet,
    kernels: culling::Kernels,
    field: Buffer,
    net: Buffer,
    screen: Option<screen::Surface>,
    mesh_tick: std::cell::Cell<Option<MeshTick>>,
    vertices: Buffer,
    args: Buffer,
}
impl Config {
    /// Refit for at most 8 ms. Finer bowls can also amortize reconstruction
    /// at 400 Hz while retaining their full kernel and shading quality.
    pub fn mesh_interval(self) -> u64 {
        match self.hz {
            1000 => 8,
            400 if self.spacing < 0.003 => 3,
            _ => 1,
        }
    }
}

fn skin_source(c: Config) -> String {
    let width = c.grid_width();
    let mobile = c.mobile;
    let skin = concat!(
        include_str!("surface.wgsl"),
        "\n",
        include_str!("flow.wgsl")
    );
    format!(
        "const WIDTH = {width}u; const MOBILE = {mobile}; const REFIT = {}; const MAX_TICKS = {}.; const SPILL_SLOTS = {SPILL_SLOTS}u;\n{}\n{skin}",
        c.mesh_interval() > 1,
        c.motion_ticks(),
        visuals::WGSL
    )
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
        // Each set of columns uses its own particle count as stride, so adjacent lanes
        // read adjacent IDs. A dense particle can fall back to an exhaustive scan.
        // WGSL requires at least one aligned element after the fixed header
        // even when a scene contains only the spoon and bowl.
        let candidates = storage(
            d,
            (8 * u64::from(len.max(1))
                + CANDIDATE_CAPACITY * u64::from(n)
                + PROXY_CAPACITY * u64::from(len - n)
                + 4
                + 4 * GRID as u64)
                * 4,
            "neighbors",
            empty,
        );
        let coating = storage(
            d,
            (len - n) as u64 / 2 * FILM_STRIDE * 4,
            "kernel coating",
            empty,
        );
        // Shorter time steps allow a smaller Verlet skin. The rebuild
        // threshold stays at half the skin for every preset.
        let pad = match c.hz {
            1000 => 0.00075,
            400 => 0.00095,
            _ => 0.00165,
        };
        let physics = Passes::new(
            d,
            &format!(
                "const CAPACITY = {CANDIDATE_CAPACITY}u; const PROXY_CAPACITY = {PROXY_CAPACITY}u; const PAD = {pad}; const PROXY_LANES = {PROXY_LANES}u;\nconst LIP_WIDTH = {LIP_WIDTH}; const LIP_REACH = {LIP_REACH};\n{}",
                include_str!("physics.wgsl")
            ),
            &[
                "drive",
                "blockedTiles",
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
                "loadTiles",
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
        let refit = c.mesh_interval() > 1;
        let field_stride = u64::from(c.field_size()) + 1;
        let field = storage(
            d,
            // Four density/occupancy channels and five flow moment channels.
            (field_stride * (9 + u64::from(refit)) + u64::from(SPILL_SLOTS)) * 4,
            "density, corn, filtered surface, strand occupancy and flow",
            empty,
        );
        let kernels = culling::Kernels::new(d, (len - n) / 2);
        // Retire the old expanded corn reservation. At 1000 Hz retain
        // room for just as much cheese as with the coarsest kernel grid.
        let capacity = if c.mobile {
            850_000
        } else {
            MAX_VERTICES - u64::from(kernels.draw(c.hz == 1000).index_count())
        };
        let vertices = storage(
            d,
            capacity * BOWL_VERTEX_BYTES,
            "bowl triangles",
            Usage::VERTEX,
        );
        // Keep the indirect arguments and the short-lived material bindings
        // in one allocation to stay within the eight storage buffer limit.
        let bindings = if refit {
            // Two parcel records plus seven reference and seven moved knots.
            capacity + u64::from(n) * 16
        } else {
            1
        };
        let args = storage(
            d,
            256 + bindings * 16,
            "draw count and material bindings",
            Usage::INDIRECT,
        );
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
            16 + field_stride * 32 + u64::from(n.max(1)) * root_size,
            "surface net and strand roots",
            empty,
        );
        let skin = skin_source(c);
        let spoon = spoon::Spoon::new(d, &skin, &params, &field, &motor);
        let geometry = concat!(
            "\n",
            include_str!("filaments.wgsl"),
            "\n",
            include_str!("motion.wgsl"),
            "\n",
            include_str!("webs.wgsl"),
            "\n",
            include_str!("refit.wgsl")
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
                "finishDraw",
                "selectPulls",
                "filaments",
                "selectWebs",
                "webs",
                "saveMesh",
                "moveKnots",
                "refit",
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
            &skin,
            &["kernels"],
            &[
                (0, &params),
                (1, &particles),
                (2, &field),
                (5, &motor),
                (6, &kernels.vertices),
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
            frame: std::cell::Cell::new(temporal::Frame::new(c)),
            cheese: n,
            len,
            params,
            particles,
            motor,
            links,
            threads,
            coating,
            candidates,
            physics,
            saved,
            recovery,
            surface,
            spoon,
            skillet: skillet::Skillet::new(d),
            corn,
            kernels,
            field,
            net,
            screen: None,
            mesh_tick: std::cell::Cell::new(None),
            vertices,
            args,
        }
    }
    pub fn reset(&self, q: &Queue) {
        self.frame.set(temporal::Frame::new(self.config));
        self.mesh_tick.set(None);
        self.spoon.clear_film(q);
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
        let mut params = Params::new(self.config, self.cheese, self.len, u);
        let frame = self.frame.get();
        if !frame.delta.is_zero() {
            params.counts[2] = frame.substeps;
            params.settings[2] = frame.delta.as_secs_f32() / frame.substeps as f32;
            params.timing[0] = frame.tick as f32;
            params.timing[1] = (frame.elapsed - frame.delta).as_secs_f32();
            params.timing[2] = (frame.steps - u64::from(frame.substeps)) as f32;
        }
        // xy are diagnostic bitsets. z replaces only the pool with a
        // projected surface, retaining the mesh on lifted cheese.
        params.disabled[2] = u32::from(self.screen_surface().is_some());
        params.disabled[3] = u32::from(u.direct_xy);
        if let Some(ray) = u.grip.filter(|_| u.direct_xy) {
            // For handle steering goal.xy is the ray origin. The motor
            // evaluates the offset at the solved pitch, yaw and height.
            params.goal[..2].copy_from_slice(&ray.origin.to_array());
            params.grip = [ray.slope.x, ray.slope.y, spoon_reach(u.pose.center.z), 0.];
        }
        q.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
    }
    /// Encode exactly one fixed tick. Caller submits between different controls.
    pub fn tick<'a>(&'a self, e: &'a mut wgpu::CommandEncoder) {
        self.frame.set(self.frame.get().next());
        let polish = match self.config.hz {
            1000 => 2,
            400 => 4,
            _ => 6,
        };
        self.solve(e, self.config.substeps, self.config.iterations, polish);
    }

    /// One motor sample, recovery snapshot and surface history per presented
    /// frame. Divide the measured interval evenly to bound prediction errors.
    /// Returns the number of internal steps for benchmark accounting.
    pub fn advance_frame(
        &self,
        q: &Queue,
        e: &mut wgpu::CommandEncoder,
        u: Controls,
        delta: Duration,
    ) -> u32 {
        let delta = frame_duration(delta.min(self.config.frame_limit()));
        let max_step = if self.config.spacing < 0.0025 {
            0.0025
        } else {
            0.0043
        };
        let substeps = (delta.as_secs_f32() / max_step).ceil() as u32;
        let dt = delta.as_secs_f32() / substeps as f32;
        let (iterations, polish) = if dt < 0.002 {
            (1, 2)
        } else if dt <= 0.0025 {
            (3, 4)
        } else if self.config.mobile && self.config.spacing >= 0.003 {
            (3, 6)
        } else {
            (4, 6)
        };
        self.frame.set(self.frame.get().advance(delta, substeps));
        self.controls(q, u);
        self.solve(e, substeps, iterations, polish);
        substeps
    }

    fn solve<'a>(
        &'a self,
        e: &'a mut wgpu::CommandEncoder,
        substeps: u32,
        iterations: u32,
        polish: u32,
    ) {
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
        // Each partial reduction covers four particles per lane. Results
        // live in the first scratch entry of each 256-particle tile.
        let tile_lanes = self.len.div_ceil(256) * 64;
        // Keep parcels and proxies in separate workgroups. Each proxy
        // uses PROXY_LANES lanes to traverse its longer neighbor list.
        let pair_lanes = self.cheese.next_multiple_of(64) + (self.len - self.cheese) * PROXY_LANES;
        let relieve = |pass: &mut wgpu::ComputePass<'a>| {
            run(pass, "blockedTiles", tile_lanes);
            run(pass, "relieve", 1);
        };
        let refresh = |pass: &mut wgpu::ComputePass<'a>| {
            run(pass, "clear", GRID);
            run(pass, "countBins", self.len);
            run(pass, "reserve", GRID);
            run(pass, "pack", self.len);
            run(pass, "neighbors", self.len);
        };
        for _ in 0..substeps {
            run(&mut p, "drive", 1);
            run(&mut p, "predict", self.len);
            relieve(&mut p);
            refresh(&mut p);
            run(&mut p, "history", self.cheese);
            run(&mut p, "extract", self.cheese * 3);
            run(&mut p, "debit", self.len);
            for _ in 0..iterations {
                refresh(&mut p);
                run(&mut p, "density", self.len);
                run(&mut p, "tension", self.cheese * 3);
                run(&mut p, "solve", pair_lanes);
                run(&mut p, "apply", self.len);
                relieve(&mut p);
            }
            for _ in 0..polish {
                refresh(&mut p);
                run(&mut p, "contact", pair_lanes);
                run(&mut p, "polish", self.len);
            }
            refresh(&mut p);
            run(&mut p, "velocity", pair_lanes);
            run(&mut p, "commit", self.len);
            run(&mut p, "loadTiles", tile_lanes);
            run(&mut p, "reaction", 1);
        }
        // The optional reference pass can initialize from the previous
        // directional samples. Both histories advance only on accepted ticks.
        if self.cheese != 0 {
            let kernels = (self.len - self.cheese) / 2;
            if self.controls.get().coating != Coating::Hybrid {
                run(&mut p, "coat", kernels * 64);
            }
            run(&mut p, "wetKernel", kernels * 64);
        }
        p.set_bind_group(0, &self.recovery.group, &[]);
        self.recovery
            .dispatch(&mut p, "recover", (self.cheese * 3).max(self.len).max(1));
    }
    pub fn reconstruct(&self, e: &mut wgpu::CommandEncoder) {
        let controls = self.controls.get();
        let tick = self.frame.get().tick;
        let mut interval = self.config.mesh_interval();
        let delta = self.frame.get().delta;
        if !delta.is_zero() {
            interval = interval.min((8_000_000 / delta.as_nanos()) as u64);
        }
        let visible = |effect| controls.visuals.enabled(effect);
        let refit = interval > 1
            && visible(Effect::Refit)
            && !controls.points
            && !controls.thermal_view
            && self.cheese > 0;
        let settings = controls.mesh_settings();
        // Budget for one more frame at the current draw cadence. Otherwise,
        // drawing every six ticks with an eight-tick mesh lifetime alternates
        // frozen shading with a twelve-tick jump in the surface normals.
        let cached = self.mesh_tick.get().filter(|mesh| {
            refit
                && mesh.settings == settings
                && tick >= mesh.updated
                && (tick - mesh.built) + (tick - mesh.updated) <= interval
        });
        self.mesh_tick.set(refit.then_some(MeshTick {
            built: cached.map_or(tick, |mesh| mesh.built),
            updated: tick,
            settings,
        }));
        let reuse = cached.is_some();
        if !reuse {
            // Lifted cheese needs the same motion moments and refit
            // bindings with either pool renderer.
            e.clear_buffer(&self.field, 0, None);
            e.clear_buffer(&self.args, 0, Some(256));
        }
        {
            let mut p = e.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bowl reconstruction"),
                timestamp_writes: None,
            });
            p.set_bind_group(0, &self.surface.group, &[]);
            let mut run = |i, n| self.surface.dispatch(&mut p, i, n);
            if reuse {
                run("moveKnots", self.cheese * 3);
                run("refit", 65536);
            } else {
                run("splat", self.len);
                if self.cheese > 0 {
                    run("roots", self.cheese * 3 * 6);
                    run("filterSurface", self.config.field_size());
                    run("cells", self.config.field_size());
                    if visible(Effect::Fluid) || visible(Effect::LooseDrops) {
                        run("faces", self.config.field_size());
                    }
                }
                // Web anchors come from the strand pass, even in a webs-only view.
                // A bounded worker pool strides over the entire GPU list,
                // including dense lifts, without a readback or draw limit.
                let links = self.cheese * 3;
                let workers = links.min(512) * 64;
                if visible(Effect::Strands) || visible(Effect::Webs) {
                    run("selectPulls", links);
                    run("filaments", workers);
                }
                if visible(Effect::Webs) {
                    run("selectWebs", links);
                    run("webs", workers);
                }
                if refit {
                    run("saveMesh", 65536);
                }
            }
            run("finishDraw", 1);
            if visible(Effect::Spoon) {
                self.spoon.pose(&mut p);
            }
            if visible(Effect::Kernels) {
                p.set_bind_group(0, &self.corn.group, &[]);
                self.corn
                    .dispatch(&mut p, "kernels", (self.len - self.cheese) / 2 * 64);
            }
        }
    }
    fn kernel_draw(&self) -> Option<culling::KernelDraw<'_>> {
        let visuals = self.controls.get().visuals;
        (self.len > self.cheese && visuals.enabled(Effect::Kernels)).then(|| {
            self.kernels.draw(
                (self.config.mobile || self.config.hz == 1000)
                    && visuals.enabled(Effect::CoarseKernels),
            )
        })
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
            && u.visuals.enabled(Effect::Kernels)
            && u.visuals.enabled(Effect::ContactFilm)
            && !u.thermal_view
            && !u.points
            && u.wetting > 0.
            && u.coating != Coating::Mesh;
        let filter = r
            .temporal
            .as_ref()
            .filter(|_| u.temporal && !u.points && !u.thermal_view);
        let bulk = self.screen_surface();
        if let Some(surface) = bulk {
            surface.project(q, e, settings, self.frame.get(), u);
        }
        r.draw_indirect(
            q,
            e,
            filter.map_or(target, |f| &f.scene),
            settings,
            BowlDraw {
                bulk,
                kernels: self.kernel_draw(),
                spoon: u.visuals.enabled(Effect::Spoon).then_some(&self.spoon),
                skillet: Some(&self.skillet),
                vertices: &self.vertices,
                args: &self.args,
                wetting: if screen { u.wetting } else { 0. },
                visuals: u.visuals,
            },
        );
        if let Some(filter) = filter {
            filter.resolve(q, e, target, settings, self.frame.get(), u);
        }
    }
    /// Small async copy for the live UI. No parcel readback or device wait.
    pub fn telemetry(&self, d: &Device, q: &Queue) -> std::sync::mpsc::Receiver<[f32; 32]> {
        self.map_telemetry(d, q, |sample| sample.motor)
    }

    pub fn render_telemetry(
        &self,
        d: &Device,
        q: &Queue,
    ) -> std::sync::mpsc::Receiver<BowlTelemetry> {
        self.map_telemetry(d, q, std::convert::identity)
    }

    fn map_telemetry<T: Send + 'static>(
        &self,
        d: &Device,
        q: &Queue,
        convert: fn(BowlTelemetry) -> T,
    ) -> std::sync::mpsc::Receiver<T> {
        let draw = self
            .kernel_draw()
            .filter(|_| self.controls.get().visuals.enabled(Effect::KernelCulling))
            .map(|k| (k.per_kernel, (self.len - self.cheese) / 2));
        let staging = std::sync::Arc::new(d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bowl telemetry"),
            size: 132,
            usage: Usage::COPY_DST | Usage::MAP_READ,
            mapped_at_creation: false,
        }));
        let mut e = d.create_command_encoder(&Default::default());
        e.copy_buffer_to_buffer(&self.motor, 0, &staging, 0, 128);
        if draw.is_some() {
            e.copy_buffer_to_buffer(&self.kernels.visible, 0, &staging, 128, 4);
        }
        q.submit(Some(e.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        let buffer = staging.clone();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |ok| {
            if ok.is_ok() {
                let bytes = buffer.slice(..).get_mapped_range();
                let culled = draw.map(|(stride, total)| {
                    let count = u32::from_ne_bytes(bytes[128..132].try_into().unwrap());
                    total.saturating_sub(count / stride)
                });
                let _ = tx.send(convert(BowlTelemetry {
                    motor: bytemuck::pod_read_unaligned(&bytes[..128]),
                    culled,
                }));
            }
        });
        rx
    }
    pub fn read(&self, d: &Device, q: &Queue) -> anyhow::Result<(Vec<Particle>, [f32; 32])> {
        let raw = crate::read_buffer(d, q, &self.particles, self.particles.size())?;
        let state = crate::read_buffer(d, q, &self.motor, 128)?;
        let draw = crate::read_buffer(d, q, &self.args, 20)?;
        anyhow::ensure!(
            u32::from_ne_bytes(draw[0..4].try_into()?) as u64
                <= self.vertices.size() / BOWL_VERTEX_BYTES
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
