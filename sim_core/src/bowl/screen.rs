//! Experimental orthographic depth surface, rebuilt even on camera-only
//! redraws. No projected data flows back into the solver or its histories.
use super::{
    BOWL_VERTEX_BYTES, Bowl, Controls, Effect, Passes, RenderSettings, Usage, skin_source, storage,
    temporal,
};
use wgpu::{Buffer, CommandEncoder, Device, IndexFormat, Queue, RenderPass};

// A 1 mm top-down projection covers the 70 mm pool and its rim.
pub(crate) const SIDE: u32 = 192;
// The wire shader shares an index pattern with the unindexed triangle list.
const _: () = assert!(SIDE.is_multiple_of(12));
const PIXELS: u32 = SIDE * SIDE;
const HEADER: u64 = 20; // DrawIndexedIndirectArgs
const CASTERS: u64 = PIXELS as u64 * 40; // after depth, path and two 16-byte layers

pub(crate) struct Surface {
    passes: Passes,
    projection: Buffer,
    history: std::cell::Cell<temporal::History>,
    count: u32,
    samples: Buffer,
    pub(super) vertices: Buffer,
    pub(super) indices: Buffer,
}

impl Bowl {
    /// Allocate the experimental path only when requested. Returns true when
    /// the caller needs to rebuild the mesh, including while paused.
    pub fn set_screen_fluid(&mut self, device: &Device, q: &Queue, enabled: bool) -> bool {
        let on = enabled && self.cheese > 0 && !self.config.tensile;
        if self.screen.is_some() == on {
            return false;
        }
        self.screen = on.then(|| Surface::new(device, self));
        self.mesh_tick.set(None);
        let mut frame = self.frame.get();
        frame.invalidate_history();
        self.frame.set(frame);
        self.controls(q, self.controls.get());
        true
    }

    pub(super) fn screen_surface(&self) -> Option<&Surface> {
        let u = self.controls.get();
        self.screen
            .as_ref()
            .filter(|_| u.visuals.enabled(Effect::Fluid) && !u.thermal_view && !u.points)
    }
}

impl Surface {
    fn new(d: &Device, bowl: &Bowl) -> Self {
        let n = u64::from(PIXELS);
        // Timing parameters followed by two sets of depth, normal,
        // occlusion and browning samples for pre-lighting filtering.
        let projection = storage(
            d,
            16 + n * 2 * 16,
            "pool projection and history",
            Usage::empty(),
        );
        let samples = storage(
            d,
            CASTERS + 16 * u64::from(bowl.cheese),
            "fluid depth, moments and casters",
            Usage::VERTEX,
        );
        let vertices = storage(d, n * BOWL_VERTEX_BYTES, "visible fluid", Usage::VERTEX);
        let indices = storage(
            d,
            HEADER + n * 6 * 4,
            "fluid patches",
            Usage::INDEX | Usage::INDIRECT,
        );
        let passes = Passes::new(
            d,
            &format!(
                "{}\nconst SIDE = {SIDE}u;\n{}",
                skin_source(bowl.config),
                include_str!("screen.wgsl")
            ),
            &["projectFluid", "filterRows", "filterColumns", "buildSheet"],
            &[
                (0, &bowl.params),
                (1, &bowl.particles),
                (2, &bowl.field),
                (5, &bowl.motor),
                (6, &vertices),
                (8, &bowl.net),
                (10, &projection),
                (11, &samples),
                (12, &indices),
            ],
        );
        Self {
            passes,
            count: bowl.cheese,
            history: Default::default(),
            projection,
            samples,
            vertices,
            indices,
        }
    }

    pub(super) fn project(
        &self,
        q: &Queue,
        e: &mut CommandEncoder,
        settings: RenderSettings,
        frame: temporal::Frame,
        u: Controls,
    ) {
        let mut history = self.history.get();
        let (write, ticks, weight) = history.surface(settings, frame, u);
        self.history.set(history);
        let data = [ticks, weight, write as f32, 0.];
        q.write_buffer(&self.projection, 0, bytemuck::bytes_of(&data));
        // Both filter stages overwrite every occupied sample.
        e.clear_buffer(&self.samples, 0, Some(u64::from(PIXELS) * 8));
        e.clear_buffer(&self.indices, 0, Some(HEADER));
        let mut pass = e.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("screen-space bulk fluid"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &self.passes.group, &[]);
        self.passes.dispatch(&mut pass, "projectFluid", self.count);
        for stage in ["filterRows", "filterColumns", "buildSheet"] {
            self.passes.dispatch(&mut pass, stage, PIXELS);
        }
    }

    pub(crate) fn shadows<'a>(&'a self, pass: &mut RenderPass<'a>) {
        pass.set_vertex_buffer(0, self.samples.slice(CASTERS..));
        pass.draw(0..6, 0..self.count);
    }

    pub(crate) fn render<'a>(&'a self, pass: &mut RenderPass<'a>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(HEADER..), IndexFormat::Uint32);
        pass.draw_indexed_indirect(&self.indices, 0);
    }
}

#[test]
#[ignore = "native GPU"]
fn projection_preserves_the_pool_under_meshed_drips_during_paused_orbits() {
    use super::{Config, Controls, Particle};
    use crate::{continuum::render::Camera, read_buffer};
    use glam::Vec3;
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let mut sim = Bowl::new(&d, Config::for_hz(1000).unwrap().with_spacing(0.002));
    let frame = sim.frame.get();
    assert!(sim.set_screen_fluid(&d, &q, true));
    assert!(!sim.set_screen_fluid(&d, &q, true));
    assert!(frame != sim.frame.get());
    assert_eq!(frame.tick, sim.frame.get().tick);

    // Two drops above two patches of pool, plus a spill outside the
    // rim. The lower drop is still below the rim, clear of the pool.
    let mut u = Controls::default();
    u.visuals.set(Effect::LooseDrops, false);
    sim.controls(&q, u);
    let mut food = vec![Particle::new(Vec3::splat(0.25), 0.001); sim.cheese as usize];
    for (block, (x, z)) in [
        (0., 0.016),
        (0., 0.085),
        (0.018, 0.016),
        (0.018, 0.031),
        (0.085, 0.01),
    ]
    .into_iter()
    .enumerate()
    {
        for k in 0..27 {
            let site = Vec3::new((k % 3) as f32, (k / 3 % 3) as f32, (k / 9) as f32);
            let p = Vec3::new(x, 0., z) + (site - Vec3::ONE) * 0.002;
            food[block * 27 + k] = Particle::new(p, 0.0009);
        }
    }
    q.write_buffer(&sim.particles, 0, bytemuck::cast_slice(&food));
    let before = sim.read(&d, &q).unwrap();
    // Compare every lifted vertex with the full surface net, including
    // normals, thickness and the underside. Ignore atomic allocation order.
    let mesh = |sim: &Bowl| {
        let mut e = d.create_command_encoder(&Default::default());
        sim.reconstruct(&mut e);
        q.submit(Some(e.finish()));
        let args = read_buffer(&d, &q, &sim.args, 24).unwrap();
        let args: &[u32] = bytemuck::cast_slice(&args);
        assert_eq!(args[4], 0);
        let n = u64::from(args[5]); // deformable vertices only
        assert!(n > 0);
        let bytes = read_buffer(&d, &q, &sim.vertices, n * BOWL_VERTEX_BYTES).unwrap();
        let mut lifted = Vec::new();
        for v in bytes.as_chunks::<{ BOWL_VERTEX_BYTES as usize }>().0 {
            let v: [f32; 11] = bytemuck::pod_read_unaligned(&v[..44]);
            if v[2] > 0.025 || v[0] > 0.072 {
                lifted.push(v.map(f32::to_bits));
            } else {
                assert!(sim.screen_surface().is_none(), "pool was also meshed");
            }
        }
        lifted.sort_unstable();
        lifted
    };
    let drips = mesh(&sim);
    assert!(
        drips
            .iter()
            .any(|v| f32::from_bits(v[2]) > 0.08 && f32::from_bits(v[5]) < -0.5)
    );
    assert!(
        drips
            .iter()
            .any(|v| (0.025..0.035).contains(&f32::from_bits(v[2])))
    );
    assert!(drips.iter().any(|v| f32::from_bits(v[0]) > 0.08));
    let surface = sim.screen_surface().unwrap();
    let render = |tilt| {
        let settings = RenderSettings {
            camera: Camera {
                tilt,
                yaw: 0.,
                zoom: 2.,
            },
            aspect: 1.,
            temperature: false,
        };
        let mut e = d.create_command_encoder(&Default::default());
        surface.project(&q, &mut e, settings, sim.frame.get(), sim.controls.get());
        q.submit(Some(e.finish()));
        let bytes = read_buffer(&d, &q, &surface.indices, surface.indices.size()).unwrap();
        let args: &[u32] = bytemuck::cast_slice(&bytes);
        assert_eq!(&args[1..5], &[1, 0, 0, 0]);
        assert!(args[0] > 0 && args[0].is_multiple_of(3));
        let indices = &args[5..5 + args[0] as usize];
        let data = read_buffer(&d, &q, &surface.vertices, surface.vertices.size()).unwrap();
        let mut pool = Vec::new();
        for &i in indices {
            let slot = (u64::from(i) * BOWL_VERTEX_BYTES) as usize;
            let v: [f32; 11] = bytemuck::pod_read_unaligned(&data[slot..slot + 44]);
            assert!(v.iter().all(|x| x.is_finite()));
            assert!((Vec3::from_slice(&v[3..]).length() - 1.).abs() < 0.001);
            assert!(
                v[2] < 0.025 && v[0] < 0.072,
                "double projection of drip or spill"
            );
            pool.push((i, v.map(f32::to_bits)));
        }
        assert!(pool.iter().any(|(_, v)| f32::from_bits(v[0]) > 0.015));
        assert!(pool.iter().any(|(_, v)| f32::from_bits(v[0]) < 0.005));
        pool.sort_unstable();
        pool
    };
    let top = render(0.);
    let side = render(std::f32::consts::FRAC_PI_2);
    assert_eq!(top, side, "the pool must not develop gaps on orbit");
    assert_eq!(top, render(0.));
    assert_eq!(sim.read(&d, &q).unwrap(), before);
    let mut hidden = Controls::default();
    hidden.visuals.set(Effect::Fluid, false);
    for mode in [
        hidden,
        Controls {
            points: true,
            ..Default::default()
        },
        Controls {
            thermal_view: true,
            ..Default::default()
        },
    ] {
        sim.controls(&q, mode);
        assert!(sim.screen_surface().is_none());
    }
    sim.controls(&q, Controls::default());
    assert!(sim.screen_surface().is_some());
    assert!(sim.set_screen_fluid(&d, &q, false));
    sim.controls(&q, u);
    assert!(sim.screen_surface().is_none());
    assert_eq!(drips, mesh(&sim));
    assert_eq!(sim.read(&d, &q).unwrap(), before);
}

#[test]
#[ignore = "native GPU"]
fn submerged_spoon_keeps_a_clipped_pool_and_the_sides_of_the_wake() {
    use super::{Config, Particle};
    use crate::{continuum::render::Camera, read_buffer};
    use glam::Vec3;
    let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
    let mut sim = Bowl::new(&d, Config::default());
    sim.set_screen_fluid(&d, &q, true);
    let surface = sim.screen_surface().unwrap();
    // A horizontal dish with a single layer of cheese pressed against its
    // underside. Keep a second patch well away from the spoon as a control.
    let mut food = vec![Particle::new(Vec3::splat(0.25), 0.00135); sim.cheese as usize];
    let mut u = Controls::default();
    u.visuals.set(Effect::LooseDrops, false);
    u.visuals.set(Effect::Table, false);
    sim.controls(&q, u);
    for (k, f) in food[..18].iter_mut().enumerate() {
        let x = (k % 3) as f32 - 1.;
        let y = (k / 3 % 3) as f32 - 1.;
        let offset = if k < 9 { 0. } else { 0.046 };
        *f = Particle::new(Vec3::new(offset + 0.003 * x, 0.003 * y, 0.014), 0.00135);
    }
    q.write_buffer(&sim.particles, 0, bytemuck::cast_slice(&food));
    q.write_buffer(&sim.motor, 0, bytemuck::cast_slice(&[0f32, 0., 0.0162, 0.]));
    let mut e = d.create_command_encoder(&Default::default());
    sim.reconstruct(&mut e);
    let settings = RenderSettings {
        camera: Camera {
            tilt: 0.96,
            yaw: 0.,
            zoom: 2.,
        },
        aspect: 1.,
        temperature: false,
    };
    surface.project(&q, &mut e, settings, sim.frame.get(), u);
    q.submit(Some(e.finish()));

    let data = read_buffer(&d, &q, &surface.indices, surface.indices.size()).unwrap();
    let words: &[u32] = bytemuck::cast_slice(&data);
    let indices = &words[5..5 + words[0] as usize];
    let center = (SIDE + 1) * (SIDE / 2);
    assert!(indices.contains(&center), "hole under the spoon");
    assert!(indices.contains(&(center + 46)));
    assert!(!indices.contains(&(center + 23)), "bridged empty space");
    let data = read_buffer(&d, &q, &surface.vertices, surface.vertices.size()).unwrap();
    let offset = (u64::from(center) * BOWL_VERTEX_BYTES) as usize;
    let position: [f32; 3] = bytemuck::pod_read_unaligned(&data[offset..offset + 12]);
    assert!((0.014..0.0162).contains(&position[2]), "{position:?}");

    let args = read_buffer(&d, &q, &sim.args, 4).unwrap();
    let count = bytemuck::cast_slice::<_, u32>(&args)[0];
    assert!(count > 0, "missing vertical surfaces around the spoon");
    let data = read_buffer(&d, &q, &sim.vertices, u64::from(count) * BOWL_VERTEX_BYTES).unwrap();
    let mut side = false;
    for v in data.as_chunks::<{ BOWL_VERTEX_BYTES as usize }>().0 {
        let v: [f32; 6] = bytemuck::pod_read_unaligned(&v[..24]);
        assert!(v[0].abs() < 0.01, "meshed distant pool");
        side |= v[5].abs() < 0.6;
    }
    assert!(side);
}
