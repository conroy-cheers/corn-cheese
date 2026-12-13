use super::material::Conformation;
use glam::{DMat3 as Mat3, DVec3 as Vec3};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct Node {
    pub position: Vec3,
    pub previous: Vec3,
    pub velocity: Vec3,
    pub mass: f64,
    pub temperature: f64,
    pub pinned: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    Volume,
    Sheet,
    Filament,
    Droplet,
}
impl Dimension {
    pub fn count(self) -> usize {
        match self {
            Self::Volume => 4,
            Self::Sheet => 3,
            Self::Filament => 2,
            Self::Droplet => 1,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Element {
    pub nodes: [usize; 4],
    pub dimension: Dimension,
    /// Physical material volume; independent of changing representation.
    pub volume: f64,
    pub conformation: Conformation,
}
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub nodes: Vec<Node>,
    pub elements: Vec<Element>,
}
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub gradients: [Vec3; 4],
    pub measure: f64,
    pub normal: Vec3,
}
pub fn outer(a: Vec3, b: Vec3) -> Mat3 {
    Mat3::from_cols(a * b.x, a * b.y, a * b.z)
}
impl Element {
    pub fn ids(&self) -> &[usize] {
        &self.nodes[..self.dimension.count()]
    }
    pub fn geometry(&self, nodes: &[Node]) -> Option<Geometry> {
        let p = self.nodes.map(|i| nodes[i].position);
        let mut g = [Vec3::ZERO; 4];
        let normal;
        let measure;
        match self.dimension {
            Dimension::Volume => {
                let d = Mat3::from_cols(p[1] - p[0], p[2] - p[0], p[3] - p[0]);
                let determinant = d.determinant();
                if determinant <= 1e-18 {
                    return None;
                }
                measure = determinant / 6.;
                normal = Vec3::ZERO;
                let inv = d.inverse().transpose();
                g[1] = inv.x_axis;
                g[2] = inv.y_axis;
                g[3] = inv.z_axis;
                g[0] = -g[1] - g[2] - g[3];
            }
            Dimension::Sheet => {
                let cross = (p[1] - p[0]).cross(p[2] - p[0]);
                let twice_area = cross.length();
                if twice_area < 1e-16 {
                    return None;
                }
                normal = cross / twice_area;
                measure = twice_area / 2.;
                g[0] = normal.cross(p[2] - p[1]) / twice_area;
                g[1] = normal.cross(p[0] - p[2]) / twice_area;
                g[2] = normal.cross(p[1] - p[0]) / twice_area;
            }
            Dimension::Filament => {
                let d = p[1] - p[0];
                measure = d.length();
                if measure < 1e-10 {
                    return None;
                }
                normal = d / measure;
                g[1] = normal / measure;
                g[0] = -g[1];
            }
            Dimension::Droplet => {
                measure = 1.;
                normal = Vec3::ZERO;
            }
        }
        Some(Geometry {
            gradients: g,
            measure,
            normal,
        })
    }
    pub fn temperature(&self, nodes: &[Node]) -> f64 {
        self.ids()
            .iter()
            .map(|&i| nodes[i].temperature)
            .sum::<f64>()
            / self.ids().len() as f64
    }
    pub fn gradient(&self, geometry: Geometry, velocities: &[Vec3]) -> Mat3 {
        let mut l = Mat3::ZERO;
        for (a, &i) in self.ids().iter().enumerate() {
            l += outer(velocities[i], geometry.gradients[a]);
        }
        self.lift_gradient(geometry, l)
    }
    pub fn lift_gradient(&self, geometry: Geometry, mut l: Mat3) -> Mat3 {
        // Unresolved transverse compression is fixed by material incompressibility.
        match self.dimension {
            Dimension::Sheet => {
                l -= outer(geometry.normal, geometry.normal) * super::material::trace(l);
            }
            Dimension::Filament => {
                let n = geometry.normal;
                let rate = n.dot(l * n);
                let transverse = Mat3::IDENTITY - outer(n, n);
                let rotation = l * n - n * rate;
                l += outer(n, -rotation) - transverse * (0.5 * rate);
            }
            _ => {}
        }
        l
    }
    /// Adjoint of lift_gradient: stress and kinematics must use the same
    /// unresolved-thickness closure to preserve virtual work and solver symmetry.
    pub fn reduce_stress(&self, geometry: Geometry, stress: Mat3) -> Mat3 {
        let n = geometry.normal;
        match self.dimension {
            Dimension::Sheet => stress - Mat3::IDENTITY * n.dot(stress * n),
            Dimension::Filament => {
                let transverse = Mat3::IDENTITY - outer(n, n);
                stress
                    - outer(transverse * stress.transpose() * n, n)
                    - outer(n, n) * (0.5 * super::material::trace(stress * transverse))
            }
            _ => stress,
        }
    }
}
impl Mesh {
    pub fn slab(spacing: f64, tensile: bool) -> Self {
        let mut mesh = Self::default();
        let mut indices = BTreeMap::new();
        let r = if tensile { 0.065 } else { 0.108 };
        let count = (r / spacing).ceil() as i32;
        let height = 0.008;
        for z in 0..=2 {
            for y in -count..=count {
                for x in -count..=count {
                    let px = x as f64 * spacing;
                    let py = y as f64 * spacing;
                    let inside = if tensile {
                        px.abs() < r && py.abs() < 0.009 + 0.014 * (px.abs() / r).powi(2)
                    } else {
                        px * px + py * py < r * r
                    };
                    if !inside {
                        continue;
                    }
                    let p = Vec3::new(px, py, 0.00035 + z as f64 * height / 2.);
                    indices.insert((x, y, z), mesh.nodes.len());
                    mesh.nodes.push(Node {
                        position: p,
                        previous: p,
                        velocity: Vec3::ZERO,
                        mass: 0.,
                        temperature: 70.,
                        pinned: tensile && px.abs() > 0.045,
                    });
                }
            }
        }
        // Six consistently oriented tetrahedra around each cube's main diagonal.
        let corners = [
            (0, 0, 0),
            (1, 0, 0),
            (0, 1, 0),
            (1, 1, 0),
            (0, 0, 1),
            (1, 0, 1),
            (0, 1, 1),
            (1, 1, 1),
        ];
        let pattern = [
            [0, 1, 3, 7],
            [0, 3, 2, 7],
            [0, 2, 6, 7],
            [0, 6, 4, 7],
            [0, 4, 5, 7],
            [0, 5, 1, 7],
        ];
        for z in 0..2 {
            for y in -count..count {
                for x in -count..count {
                    let ids: Option<Vec<usize>> = corners
                        .iter()
                        .map(|&(a, b, c)| indices.get(&(x + a, y + b, z + c)).copied())
                        .collect();
                    let Some(ids) = ids else {
                        continue;
                    };
                    for pattern in pattern {
                        let mut nodes = pattern.map(|i| ids[i]);
                        let p = nodes.map(|i| mesh.nodes[i].position);
                        let det =
                            Mat3::from_cols(p[1] - p[0], p[2] - p[0], p[3] - p[0]).determinant();
                        if det < 0. {
                            nodes.swap(1, 2);
                        }
                        mesh.elements.push(Element {
                            nodes,
                            dimension: Dimension::Volume,
                            volume: det.abs() / 6.,
                            conformation: Conformation::default(),
                        });
                    }
                }
            }
        }
        if !tensile {
            let mut rim = std::collections::BTreeSet::new();
            for f in mesh.boundary() {
                let p = f.map(|i| mesh.nodes[i].position);
                let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
                if normal.z.abs() < 0.1 {
                    rim.extend(f);
                }
            }
            for i in rim {
                let p = &mut mesh.nodes[i].position;
                let d = p.truncate().length();
                if d > 0. {
                    p.x *= r / d;
                    p.y *= r / d;
                    mesh.nodes[i].previous = mesh.nodes[i].position;
                }
            }
            for e in &mut mesh.elements {
                if let Some(g) = e.geometry(&mesh.nodes) {
                    e.volume = g.measure;
                }
            }
        }
        mesh.rebuild_mass(1050.);
        mesh
    }
    pub fn rebuild_mass(&mut self, density: f64) {
        for n in &mut self.nodes {
            n.mass = 0.;
        }
        for e in &self.elements {
            for &i in e.ids() {
                self.nodes[i].mass += e.volume * density / e.ids().len() as f64;
            }
        }
    }
    pub fn total_volume(&self) -> f64 {
        self.elements.iter().map(|e| e.volume).sum()
    }
    pub fn momentum(&self) -> Vec3 {
        self.nodes.iter().map(|n| n.velocity * n.mass).sum()
    }
    pub fn kinetic_energy(&self) -> f64 {
        self.nodes
            .iter()
            .map(|n| 0.5 * n.mass * n.velocity.length_squared())
            .sum()
    }
    pub fn heat(&self, cp: f64) -> f64 {
        self.nodes.iter().map(|n| n.mass * cp * n.temperature).sum()
    }
    pub fn boundary(&self) -> Vec<[usize; 3]> {
        let mut faces: BTreeMap<[usize; 3], ([usize; 3], usize)> = BTreeMap::new();
        for e in &self.elements {
            if e.dimension != Dimension::Volume {
                continue;
            }
            for a in [[1, 2, 3], [0, 3, 2], [0, 1, 3], [0, 2, 1]] {
                let f = a.map(|i| e.nodes[i]);
                let mut key = f;
                key.sort_unstable();
                faces.entry(key).and_modify(|v| v.1 += 1).or_insert((f, 1));
            }
        }
        faces
            .into_values()
            .filter_map(|(face, count)| (count == 1).then_some(face))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thin_element_force_is_adjoint_to_its_thickness_closure() {
        let inner = |a: Mat3, b: Mat3| {
            a.to_cols_array()
                .iter()
                .zip(b.to_cols_array())
                .map(|(a, b)| a * b)
                .sum::<f64>()
        };
        let l = Mat3::from_cols(
            Vec3::new(0.3, -0.6, 0.8),
            Vec3::new(0.1, 0.9, -0.2),
            Vec3::new(0.7, 0.2, -0.3),
        );
        let stress = Mat3::from_cols(
            Vec3::new(2., 3., -1.),
            Vec3::new(4., 1., 0.5),
            Vec3::new(0.2, 0.8, -2.),
        );
        for dimension in [Dimension::Volume, Dimension::Sheet, Dimension::Filament] {
            let e = Element {
                nodes: [0; 4],
                dimension,
                volume: 1.,
                conformation: Conformation::default(),
            };
            let g = Geometry {
                gradients: [Vec3::ZERO; 4],
                measure: 1.,
                normal: Vec3::new(1., 2., 3.).normalize(),
            };
            assert!(
                (inner(stress, e.lift_gradient(g, l)) - inner(e.reduce_stress(g, stress), l)).abs()
                    < 1e-12
            );
            let a = e.lift_gradient(g, l);
            let dissipative = e.reduce_stress(g, a + a.transpose());
            assert!(inner(dissipative, l) >= -1e-12);
        }
    }
    #[test]
    fn affine_gradient_and_material_volume() {
        let mesh = Mesh::slab(0.012, true);
        let l = Mat3::from_cols(Vec3::new(1., 2., 0.), Vec3::new(0., -1., 0.), Vec3::ZERO);
        let v: Vec<_> = mesh
            .nodes
            .iter()
            .map(|n| l * n.position + Vec3::ONE)
            .collect();
        for e in &mesh.elements {
            let g = e.geometry(&mesh.nodes).unwrap();
            assert!((g.measure - e.volume).abs() < 1e-15);
            let actual = e.gradient(g, &v);
            assert!((actual - l).to_cols_array().iter().all(|x| x.abs() < 1e-10));
        }
        assert!(
            (mesh.nodes.iter().map(|n| n.mass).sum::<f64>() - 1050. * mesh.total_volume()).abs()
                < 1e-12
        );
    }
}
