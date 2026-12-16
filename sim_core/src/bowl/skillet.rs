//! Static 14 cm cast-iron skillet. Dimensions below are millimetres.
//! Both the turned body and the grip use closed, indexed strips.
use super::{BOWL_VERTEX_BYTES, Effect, LIP_REACH, LIP_WIDTH, SKILLET_RIM, Visuals};
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use wgpu::{Buffer, BufferUsages, Device, util::DeviceExt};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Vertex {
    pub(super) position: [f32; 3],
    pub(super) normal: [f32; 3],
    pub(super) color: [f32; 4],
    thickness: f32,
    // Static vertices have no motion tag. Store the corner ID in its place.
    pub(super) corner: u32,
    z_tag: u32,
}
const _: () = assert!(size_of::<Vertex>() as u64 == BOWL_VERTEX_BYTES);

#[derive(Default)]
pub(super) struct Model {
    pub(super) vertices: Vec<Vertex>,
    pub(super) indices: Vec<u16>,
    trivet_start: u32,
}

impl Model {
    fn vertex(&mut self, p: Vec3, color: [f32; 4], [col, row]: [usize; 2]) -> u16 {
        let index = self.vertices.len().try_into().unwrap();
        self.vertices.push(Vertex {
            position: (p * 0.001).to_array(),
            normal: [0.; 3],
            color,
            thickness: 0.,
            corner: super::wire_corner(col, row),
            z_tag: 0,
        });
        index
    }

    fn join(&mut self, a: &[u16], b: &[u16]) {
        assert_eq!(a.len(), b.len());
        let p = |i: u16| Vec3::from(self.vertices[i as usize].position);
        for i in 0..a.len() {
            let j = (i + 1) % a.len();
            // Long diagonals can cut across the concave shoulder of the grip.
            if a[i] != a[j]
                && b[i] != b[j]
                && p(a[j]).distance_squared(p(b[i])) < p(a[i]).distance_squared(p(b[j]))
            {
                self.indices.extend([a[i], b[i], a[j], a[j], b[i], b[j]]);
                continue;
            }
            if b[i] != b[j] {
                self.indices.extend([a[i], b[i], b[j]]);
            }
            if a[i] != a[j] {
                self.indices.extend([a[i], b[j], a[j]]);
            }
        }
    }

    fn body(&mut self) {
        const SIDES: usize = 96;
        // Radius, height, flare at each pouring lip, exposed metal.
        // The floor, 17 mm fillet and side meet the solver's inner wall.
        let mut profile = vec![(53., 0., 0., 0.)];
        for i in 1..=8 {
            let (s, c) = (i as f32 * FRAC_PI_2 / 8.).sin_cos();
            profile.push((53. + 17. * s, 17. * (1. - c), 0., 0.));
        }
        let rim = 1000. * SKILLET_RIM;
        profile.extend([
            (70., rim - 3.5, 0.43, 0.),
            (70., rim - 0.9, 0.92, 0.08),
            (70.24, rim - 0.24, 1., 0.47),
        ]);
        let inside = profile.len();
        profile.extend([
            (70.85, rim, 1., 0.55),
            (72.95, rim, 1., 0.17),
            (73.62, rim - 0.23, 1., 0.52),
            (73.95, rim - 0.88, 1., 0.20),
            (73.78, rim - 2.3, 0.84, 0.),
            (73.02, 16., 0.13, 0.),
            (71.18, 9., 0., 0.),
            (68.5, 2.7, 0., 0.),
            (65.4, -1.65, 0., 0.05),
            (63.4, -3.35, 0., 0.),
            (61., -4., 0., 0.),
        ]);
        // Cast iron carries wear, cooking surface and grip masks in RGB.
        // Paint the masks on the profile so the oil follows both pour lips.
        let mut last = [self.vertex(Vec3::ZERO, [0., 1., 0., 0.68], [0, 1]); SIDES];
        let base_row = profile.len();
        for (row, (r, z, flare, wear)) in profile.into_iter().enumerate() {
            let material = [wear, if row < inside { 1. } else { 0. }, 0., 0.68];
            let ring = std::array::from_fn::<_, SIDES, _>(|i| {
                // Spend more of the angular samples on the two pouring lips.
                let a = TAU * i as f32 / SIDES as f32;
                let radial = Vec2::from_angle(a + 0.18 * (2. * a).sin());
                let lip = flare * (1. - (radial.x / LIP_WIDTH).powi(2)).max(0.).powi(3);
                self.vertex(
                    (radial * (r + 1000. * LIP_REACH * lip)).extend(z - 0.8 * lip),
                    material,
                    [i, row],
                )
            });
            self.join(&last, &ring);
            last = ring;
        }
        let base = [self.vertex(-4. * Vec3::Z, [0., 0., 0., 0.68], [0, base_row]); SIDES];
        self.join(&last, &base);
    }

    fn handle(&mut self) {
        // Corresponding loops around the teardrop hanging hole and the
        // outside of the grip. The first and last strips meet inside the hole.
        const N: usize = 48;
        let outline = |i: usize, inset: f32, hole: bool| {
            let side = if i <= N / 2 { -1. } else { 1. };
            let j = i.min(N - i) as f32;
            if hole {
                let (s, c) = (PI * j / 24.).sin_cos();
                return Vec2::new(
                    130. - (9.5 + inset) * c,
                    side * (3.8 + inset) * s * (1. - 0.38 * c),
                );
            }
            // Start inside the sidewall, sweep over the waist, round the end.
            let w = 10.8 - inset;
            if j < 4. {
                Vec2::new(71. + inset, side * w * j / 4.)
            } else if j < 14. {
                Vec2::new(71. + inset + (63. - inset) * (j - 4.) / 10., side * w)
            } else {
                let (s, c) = ((j - 14.) * FRAC_PI_2 / 10.).sin_cos();
                Vec2::new(134. + w * s, side * w * c)
            }
        };
        let mut first = None;
        let mut last: Option<[u16; N]> = None;
        // A rolled edge on both the outside and the inside of the casting.
        // Inset the broad faces, then loft them over the rising handle.
        for (row, (t, bevel, h, wear)) in [
            (0., 0., -0.62, 0.),
            (0., 0., 0.62, 0.),
            (0., 0.34, 0.89, 0.32),
            (0., 1.22, 1., 0.20),
            (0.28, 1.22, 1., 0.),
            (0.57, 1.22, 1., 0.),
            (0.80, 1.22, 1., 0.),
            (1., 1.75, 1., 0.10),
            (1., 0.48, 0.86, 0.36),
            (1., 0., 0.52, 0.08),
            (1., 0., -0.52, 0.),
            (1., 0.48, -0.86, 0.08),
            (1., 1.75, -1., 0.),
            (0.8, 1.22, -1., 0.),
            (0.57, 1.22, -1., 0.),
            (0.28, 1.22, -1., 0.),
            (0., 1.22, -1., 0.),
            (0., 0.34, -0.89, 0.),
        ]
        .into_iter()
        .enumerate()
        {
            let ring = std::array::from_fn::<_, N, _>(|i| {
                let p = outline(i, bevel, true).lerp(outline(i, bevel, false), t);
                let x = p.x;
                let root = ((91. - x) / 20.).clamp(0., 1.).powi(2);
                let grip = ((x - 86.) / 46.).clamp(0., 1.);
                let y = p.y * (0.68 + 0.32 * grip * grip * (3. - 2. * grip) + 0.56 * root);
                let arch = 1000. * SKILLET_RIM - 6.3 + 0.22 * (x - 72.)
                    - 0.0013 * (x - 97.).max(0.).powi(2);
                let z = arch + h * (3.25 + 2.35 * root) - 0.006 * y * y;
                let x = x - root * y * y / 144.;
                self.vertex(Vec3::new(x, y, z), [wear, 0., 1., 0.68], [i, row])
            });
            if let Some(prev) = last {
                self.join(&prev, &ring);
            } else {
                first = Some(ring);
            }
            last = Some(ring);
        }
        self.join(&last.unwrap(), &first.unwrap());
    }

    fn trivet(&mut self) {
        const SIDES: usize = 96;
        let center = Vec3::new(-3., -9., 0.);
        let cork = [0.72, 0.39, 0.18, 0.84];
        self.trivet_start = self.indices.len() as u32;
        let mut last = [self.vertex(center - 4.1 * Vec3::Z, cork, [0; 2]); SIDES];
        for (row, (r, z)) in [
            (83.7, -4.1),
            (84.7, -4.4),
            (85., -5.1),
            (85., -11.),
            (84., -12.),
        ]
        .into_iter()
        .enumerate()
        {
            let ring = std::array::from_fn::<_, SIDES, _>(|i| {
                let radial = Vec2::from_angle(TAU * i as f32 / SIDES as f32);
                self.vertex(center + (radial * r).extend(z), cork, [i, row + 1])
            });
            self.join(&last, &ring);
            last = ring;
        }
        let base = [self.vertex(center - 12. * Vec3::Z, cork, [0; 2]); SIDES];
        self.join(&last, &base);
    }

    pub(super) fn build() -> Self {
        let mut m = Self::default();
        m.body();
        m.handle();
        let axis = Vec2::from_angle(1.29);
        for v in &mut m.vertices {
            let p = Vec3::from(v.position);
            v.position = axis.rotate(p.truncate()).extend(p.z).to_array();
        }
        m.trivet();
        // Angle weighting keeps the flat faces smooth beside the closely
        // spaced bevels, regardless of how each quad was triangulated.
        for tri in m.indices.as_chunks::<3>().0 {
            let ids = [tri[0], tri[1], tri[2]].map(usize::from);
            let p = ids.map(|i| Vec3::from(m.vertices[i].position));
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize();
            for i in 0..3 {
                let angle = (p[(i + 1) % 3] - p[i]).angle_between(p[(i + 2) % 3] - p[i]);
                let v = &mut m.vertices[ids[i]];
                v.normal = (Vec3::from(v.normal) + angle * n).to_array();
            }
        }
        for v in &mut m.vertices {
            v.normal = Vec3::from(v.normal).normalize().to_array();
        }
        m
    }
}

pub(crate) struct Skillet {
    vertices: Buffer,
    indices: Buffer,
    trivet_start: u32,
    index_count: u32,
}

impl Skillet {
    pub(super) fn new(d: &Device) -> Self {
        let model = Model::build();
        Self {
            vertices: d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cast iron"),
                contents: bytemuck::cast_slice(&model.vertices),
                usage: BufferUsages::VERTEX,
            }),
            indices: d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("skillet triangles"),
                contents: bytemuck::cast_slice(&model.indices),
                usage: BufferUsages::INDEX,
            }),
            trivet_start: model.trivet_start,
            index_count: model.indices.len() as u32,
        }
    }

    // Keep the trivet on the table layer, sharing the pan's static draw.
    pub(super) fn range(&self, visuals: Visuals) -> std::ops::Range<u32> {
        let first = if visuals.enabled(Effect::Bowl) {
            0
        } else {
            self.trivet_start
        };
        let end = if visuals.enabled(Effect::Table) {
            self.index_count
        } else {
            self.trivet_start
        };
        first..end
    }

    pub(crate) fn render<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, visuals: Visuals) {
        let range = self.range(visuals);
        if range.is_empty() {
            return;
        }
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(range, 0, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn cast_lip_meets_the_collision_rim_and_keeps_the_grip_dry() {
        let mut model = Model::default();
        model.body();
        let top = model
            .vertices
            .iter()
            .map(|v| v.position[2])
            .fold(0., f32::max);
        assert!((top - SKILLET_RIM).abs() < 1e-7);
        assert!(model.vertices.iter().any(|v| {
            (v.position[2] - top).abs() < 1e-7 && v.color[0] > 0. && v.color[1] == 0.
        }));
        assert!(model.vertices.iter().any(|v| v.color[1] == 1.));
        let start = model.vertices.len();
        model.handle();
        for v in &model.vertices[start..] {
            assert_eq!(&v.color[1..3], &[0., 1.]);
        }
    }

    #[test]
    fn skillet_is_closed_with_consistent_normals() {
        let m = Model::build();
        let mut edges = HashSet::new();
        for tri in m.indices.as_chunks::<3>().0 {
            let corners = [tri[0], tri[1], tri[2]].map(|i| m.vertices[i as usize]);
            let [a, b, c] = corners.map(|v| Vec3::from(v.position));
            let face = (b - a).cross(c - a).normalize();
            for (i, vertex) in corners.iter().enumerate() {
                let normal = Vec3::from(vertex.normal);
                assert!(normal.is_normalized());
                assert!(face.dot(normal) > 0., "fold at {tri:?} {a:?} {b:?} {c:?}");
                assert!(edges.insert((tri[i], tri[(i + 1) % 3])));
            }
        }
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
    }
}
