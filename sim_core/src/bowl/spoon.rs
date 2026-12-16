//! One-piece pressed stainless spoon. Loft a curved sheet in tool space,
//! then roll the edge all the way around the bowl, neck and handle.
use super::{BOWL_VERTEX_BYTES, Passes, storage};
use glam::Vec3;
use std::f32::consts::{FRAC_PI_2, PI};
use wgpu::{Buffer, BufferUsages as Usage, Device, util::DeviceExt};

// Millimetres. The longitudinal coordinate s increases toward the hand (-Y).
// Each station specifies distance, half-width before rounding, and slope.
// Hermite tangents keep the polished edge continuous through the waist.
const PROFILE: [(f32, f32, f32); 7] = [
    (22., 10.04, -1.13),
    (27.5, 4.83, -0.60),
    (34., 2.80, -0.095),
    (42., 2.55, 0.014),
    (68., 3.48, 0.052),
    (96., 5.65, 0.097),
    (116., 7.15, 0.),
];

fn width(s: f32) -> f32 {
    if s < PROFILE[0].0 {
        let t = s / 26.;
        return 18. * (1. - t * t).max(0.).sqrt() * (1. + 0.055 * t);
    }
    for pair in PROFILE.windows(2) {
        let [(a, r, dr), (b, q, dq)] = [pair[0], pair[1]];
        if s <= b {
            let t = (s - a) / (b - a);
            let u = 1. - t;
            return r + (q - r) * t * t * (3. - 2. * t) + (b - a) * t * u * (u * dr - t * dq);
        }
    }
    // Elliptical palm end, tangent to the last station.
    7.15 * (1. - ((s - 116.) / 10.).powi(2)).max(0.).sqrt()
}

fn fade(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Grip the centerline a third of the way from the dish to the palm end.
pub fn handle_grip() -> Vec3 {
    let station = 26. + (126. - 26.) / 3.;
    Vec3::new(0., -station, height(station, 0.)) * 0.001
}

fn height(s: f32, x: f32) -> f32 {
    // Match the solver's paraboloid on both faces of the working end.
    let dish = 10. * ((s / 26.).powi(2) + (x / 18.).powi(2));
    if s <= 19. {
        return dish;
    }
    // The neck continues along the collision shaft. Ease the raised grip
    // into a shallower arc above the bowl, with a soft crown across it.
    let stem = 10. + (s - 26.) * (64. / 88.);
    let arc = 0.0041 * (s - 55.).max(0.).powi(2);
    let crown = 0.018 * x * x;
    let handle = stem - arc - crown;
    dish + (handle - dish) * fade(19., 33., s)
}

// Press a shallow groove along both rails and around the palm end after
// forming the shell. Offsetting the grooved surface would fold its sides.
fn groove(s: f32, x: f32) -> f32 {
    let u = (x / width(s.clamp(34., 116.))).hypot((s - 116.).max(0.) / 10.);
    -0.14 * (fade(0.54, 0.77, u) - fade(0.77, 1., u)) * fade(34., 66., s)
}

#[derive(Clone, Copy)]
struct Sample {
    p: Vec3,
    n: Vec3,
    half: f32,
    film: f32,
    corner: u32,
}

impl Sample {
    fn new(s: f32, x: f32, col: usize, row: usize) -> Self {
        let d = 0.04;
        let n = Vec3::new(
            height(s, x - d) - height(s, x + d),
            height(s + d, x) - height(s - d, x),
            2. * d,
        )
        .normalize();
        let edge = fade(19., 35., s);
        let half = 0.65 + 0.67 * edge - 0.28 * fade(43., 98., s);
        let radius = (x / 18.).hypot(s / 26.);
        Self {
            p: Vec3::new(x, -s, height(s, x)),
            n,
            half,
            corner: super::wire_corner(col, row),
            film: 0.00090 * (1. - fade(0.9, 1., radius)),
        }
    }

    // Point.p.w stores the corner ID as an exact integer for both faces and the rim.
    fn vertex(self, normal: Vec3, film: f32) -> [f32; 8] {
        let mut p = self.p + normal * self.half;
        let mut n = normal;
        if -p.y > 34. {
            let (s, x, d) = (-p.y, p.x, 0.04);
            p.z += groove(s, x);
            // Inverse transpose of the vertical displacement.
            n.x -= n.z * (groove(s, x + d) - groove(s, x - d)) / (2. * d);
            n.y += n.z * (groove(s + d, x) - groove(s - d, x)) / (2. * d);
            n = n.normalize();
        }
        p *= 0.001;
        [p.x, p.y, p.z, self.corner as f32, n.x, n.y, n.z, film]
    }
}

pub(super) struct Model {
    pub(super) vertices: Vec<[f32; 8]>,
    pub(super) indices: Vec<u16>,
}

impl Model {
    pub(super) fn build() -> Self {
        // Space the dish evenly for the wet film. On the grip, move those
        // same columns onto the groove floor (0.77) and its two shoulders.
        const GRIP: [f32; 6] = [0., 0.49, 0.64, 0.77, 0.90, 1.];
        const ACROSS: usize = 2 * (GRIP.len() - 1);
        const ROUND: usize = 4;
        let mut samples = Vec::new();
        let mut face = Vec::new();
        let mut left = Vec::new();
        let mut right = Vec::new();
        let mut previous: Option<[u16; ACROSS + 1]> = None;
        // Cluster rows at the rounded tips and neck. The long, gently
        // curved part of the handle only needs twelve spans.
        let dish = (0..32).map(|i| -26. * (i as f32 * (-22_f32 / 26.).acos() / 32.).cos());
        let neck = (0..11).map(|i| 22. + i as f32 * (18. / 11.));
        let grip = (0..12).map(|i| 40. + i as f32 * (76. / 12.));
        let end = (0..=10).map(|i| 116. + 10. * (i as f32 * FRAC_PI_2 / 10.).sin());
        for (station, s) in dish.chain(neck).chain(grip).chain(end).enumerate() {
            let w = width(s);
            let mut row = [samples.len() as u16; ACROSS + 1];
            if w == 0. {
                samples.push(Sample::new(s, 0., 0, station));
            } else {
                let blend = fade(34., 60., s);
                for (j, index) in row.iter_mut().enumerate() {
                    *index = samples.len() as u16;
                    let u = 2. * j as f32 / ACROSS as f32 - 1.;
                    let rail = GRIP[j.abs_diff(ACROSS / 2)] * u.signum();
                    let u = u + (rail - u) * blend;
                    samples.push(Sample::new(s, w * u, j, station));
                }
                right.push(row[ACROSS]);
            }
            left.push(row[0]);
            if let Some(prev) = previous {
                for (a, b) in prev.windows(2).zip(row.windows(2)) {
                    if b[0] != b[1] {
                        face.push([a[0], b[0], b[1]]);
                    }
                    if a[0] != a[1] {
                        face.push([a[0], b[1], a[1]]);
                    }
                }
            }
            previous = Some(row);
        }
        let back = samples.len() as u16;
        let mut vertices: Vec<_> = samples
            .iter()
            .map(|p| p.vertex(p.n, 0.80 * p.film))
            .collect();
        vertices.extend(samples.iter().map(|p| p.vertex(-p.n, p.film)));
        let mut indices = Vec::new();
        for [a, b, c] in face {
            indices.extend([a, b, c, a + back, c + back, b + back]);
        }
        // Roll a semicircle around the sheet boundary. Share the edge
        // vertices with both faces, including the two poles.
        let mut rim = left;
        rim.extend(right.into_iter().rev());
        let count = rim.len();
        let mut last = rim.clone();
        for band in 1..=ROUND {
            let (sin, cos) = (PI * band as f32 / ROUND as f32).sin_cos();
            let mut next = Vec::with_capacity(count);
            for (i, &index) in rim.iter().enumerate() {
                if band == ROUND {
                    next.push(index + back);
                    continue;
                }
                let sample = samples[index as usize];
                let at = |j: usize| samples[rim[j % count] as usize].p;
                let tangent =
                    (at(i + 1) - sample.p).normalize() + (sample.p - at(i + count - 1)).normalize();
                let out = tangent.cross(sample.n).normalize();
                next.push(vertices.len() as u16);
                let mut vertex = sample.vertex(cos * sample.n + sin * out, 0.);
                // The rim starts and ends on even columns of the two faces.
                vertex[3] = super::wire_corner(band, i) as f32;
                vertices.push(vertex);
            }
            for i in 0..count {
                let j = (i + 1) % count;
                indices.extend([last[i], next[i], next[j], last[i], next[j], last[j]]);
            }
            last = next;
        }
        Self { vertices, indices }
    }
}

pub(crate) struct Spoon {
    vertices: Buffer,
    indices: Buffer,
    transform: Passes,
    residue: Buffer,
    count: u32,
    pub(super) index_count: u32,
}

impl Spoon {
    pub(super) fn new(
        d: &Device,
        skin: &str,
        params: &Buffer,
        field: &Buffer,
        motor: &Buffer,
    ) -> Self {
        let model = Model::build();
        let source = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("spoon in tool coordinates"),
            contents: bytemuck::cast_slice(&model.vertices),
            usage: Usage::STORAGE,
        });
        let indices = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("spoon triangles"),
            contents: bytemuck::cast_slice(&model.indices),
            usage: Usage::INDEX,
        });
        let count = model.vertices.len() as u32;
        let vertices = storage(
            d,
            u64::from(count) * BOWL_VERTEX_BYTES,
            "posed spoon",
            Usage::VERTEX,
        );
        let residue = storage(d, u64::from(count) * 4, "spoon film expiry", Usage::empty());
        let transform = Passes::new(
            d,
            skin,
            &["poseSpoon"],
            &[
                (0, params),
                (2, field),
                (5, motor),
                (6, &vertices),
                (10, &source),
                (13, &residue),
            ],
        );
        Self {
            vertices,
            indices,
            transform,
            residue,
            count,
            index_count: model.indices.len() as u32,
        }
    }

    pub(super) fn clear_film(&self, q: &wgpu::Queue) {
        q.write_buffer(&self.residue, 0, &vec![0; self.residue.size() as usize]);
    }

    pub(super) fn pose<'a>(&'a self, pass: &mut wgpu::ComputePass<'a>) {
        pass.set_bind_group(0, &self.transform.group, &[]);
        self.transform.dispatch(pass, "poseSpoon", self.count);
    }

    pub(crate) fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    #[ignore = "native GPU"]
    fn spoon_residue_follows_both_faces_and_drains_in_simulation_time() {
        use crate::{
            bowl::{Bowl, Config, Controls, Effect},
            read_buffer,
        };
        let (_, d, q) = pollster::block_on(crate::headless_device()).unwrap();
        let sim = Bowl::new(&d, Config::default());
        let sample = |height: f32, time: f32, visible: bool| {
            let mut u = Controls::default();
            u.visuals.set(Effect::SpoonFilm, visible);
            sim.controls(&q, u);
            q.write_buffer(&sim.motor, 0, bytemuck::cast_slice(&[0., 0., height, 0.]));
            q.write_buffer(&sim.motor, 80, bytemuck::bytes_of(&time));
            let mut e = d.create_command_encoder(&Default::default());
            sim.reconstruct(&mut e);
            q.submit(Some(e.finish()));
            let b = &sim.spoon.vertices;
            let data = read_buffer(&d, &q, b, b.size()).unwrap();
            let mut peak = [0f32; 2];
            for v in data.as_chunks::<{ BOWL_VERTEX_BYTES as usize }>().0 {
                let v: [f32; 11] = bytemuck::pod_read_unaligned(&v[..44]);
                let face = usize::from(v[5] > 0.);
                peak[face] = peak[face].max(v[10]);
            }
            peak
        };
        sample(0.008, 1., true);
        let lifted = sample(0.080, 1.5, true);
        assert!(lifted.iter().all(|&v| v > 0.0002), "{lifted:?}");
        assert_eq!(sample(0.080, 1.5, false), [0.; 2]);
        assert_eq!(sample(0.080, 1.5, true), lifted);
        assert_eq!(sample(0.080, 10., true), [0.; 2]);
        sample(0.008, 11., true);
        sim.reset(&q);
        assert_eq!(sample(0.080, 0., true), [0.; 2]);
    }

    #[test]
    fn compact_mesh_follows_the_contact_surface_between_vertices() {
        let model = Model::build();
        assert!(model.indices.len() / 3 <= 4_000);
        // Check chord error on both faces of the dish, inside the rolled
        // edge and before the shoulder blends into the handle. Units are mm.
        let mut sampled = 0;
        for tri in model.indices.as_chunks::<3>().0 {
            let [a, b, c] = [tri[0], tri[1], tri[2]]
                .map(|i| Vec3::from_slice(&model.vertices[i as usize]) * 1000.);
            for p in [(a + b) * 0.5, (b + c) * 0.5, (c + a) * 0.5] {
                let r = (p.x / 18.).hypot(p.y / 26.);
                if p.y < -17. || r > 0.9 {
                    continue;
                }
                let normal =
                    Vec3::new(-20. * p.x / 18_f32.powi(2), -20. * p.y / 26_f32.powi(2), 1.);
                let distance = (p.z - 10. * r * r).abs() / normal.length();
                assert!(
                    (distance - 0.65).abs() < 0.2,
                    "dish offset {distance} mm at {p:?}"
                );
                sampled += 1;
            }
        }
        assert!(sampled > 0);
    }

    #[test]
    fn spoon_is_a_closed_shell_with_outward_normals() {
        let model = Model::build();
        let mut edges = HashSet::new();
        for v in &model.vertices {
            assert!(v.iter().all(|x| x.is_finite()));
            assert!((Vec3::from_slice(&v[4..]).length() - 1.).abs() < 1e-5);
        }
        for tri in model.indices.as_chunks::<3>().0 {
            let [i, j, k] = [tri[0], tri[1], tri[2]];
            let [a, b, c] = [i, j, k].map(|index| model.vertices[index as usize]);
            let [p, q, r] = [a, b, c].map(|v| Vec3::from_slice(&v));
            let face = (q - p).cross(r - p);
            let normal = [a, b, c]
                .iter()
                .map(|v| Vec3::from_slice(&v[4..]))
                .sum::<Vec3>();
            assert!(
                face.dot(normal) > 0.,
                "folded triangle at {p:?} {q:?} {r:?}"
            );
            for edge in [(i, j), (j, k), (k, i)] {
                assert!(edges.insert(edge));
            }
        }
        assert!(edges.iter().all(|&(i, j)| edges.contains(&(j, i))));
        assert_eq!(
            model.vertices.len() + model.indices.len() / 3,
            edges.len() / 2 + 2
        );
    }
}
