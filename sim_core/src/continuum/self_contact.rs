//! Surface and filament contact, separate from material connectivity/coalescence.
use super::{
    contact::{Kernel, closest_triangle},
    mesh::{Dimension, Mesh},
};
use glam::DVec3 as Vec3;
use std::collections::HashMap;
#[derive(Clone, Copy)]
struct Face {
    ids: [usize; 3],
    half_thickness: f64,
}
fn cell(p: Vec3) -> [i32; 3] {
    (p / 0.012).floor().as_ivec3().to_array()
}

pub fn surfaces(mesh: &mut Mesh, boundary: &[[usize; 3]], dt: f64) -> f64 {
    let mut faces: Vec<_> = boundary
        .iter()
        .map(|&ids| Face {
            ids,
            half_thickness: 0.,
        })
        .collect();
    let mut normal = vec![Vec3::ZERO; mesh.nodes.len()];
    let mut skin = vec![0.0002_f64; mesh.nodes.len()];
    let mut neighbors = vec![Vec::new(); mesh.nodes.len()];
    for e in &mesh.elements {
        for &a in e.ids() {
            neighbors[a].extend_from_slice(e.ids());
        }
        if e.dimension == Dimension::Sheet
            && let Some(g) = e.geometry(&mesh.nodes)
        {
            let thickness = e.volume / g.measure / 2.;
            faces.push(Face {
                ids: [e.nodes[0], e.nodes[1], e.nodes[2]],
                half_thickness: thickness,
            });
            for &i in e.ids() {
                skin[i] = skin[i].max(thickness);
            }
        }
    }
    for list in &mut neighbors {
        list.sort_unstable();
        list.dedup();
    }
    let max_skin = skin.iter().copied().fold(0_f64, f64::max);
    let mut grid: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
    let mut large = Vec::new();
    for (j, face) in faces.iter().enumerate() {
        let p = face.ids.map(|i| mesh.nodes[i].position);
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        for &i in &face.ids {
            normal[i] += n;
        }
        let mut lo = p[0];
        let mut hi = p[0];
        for &i in &face.ids {
            lo = lo.min(mesh.nodes[i].position).min(mesh.nodes[i].previous);
            hi = hi.max(mesh.nodes[i].position).max(mesh.nodes[i].previous);
        }
        let margin = Vec3::splat(face.half_thickness + max_skin);
        let lo = cell(lo - margin);
        let hi = cell(hi + margin);
        let count =
            (hi[0] - lo[0] + 1) as i64 * (hi[1] - lo[1] + 1) as i64 * (hi[2] - lo[2] + 1) as i64;
        if count > 512 {
            large.push(j);
            continue;
        }
        for z in lo[2]..=hi[2] {
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    grid.entry([x, y, z]).or_default().push(j);
                }
            }
        }
    }
    let mut visited = vec![usize::MAX; faces.len()];
    let mut residual = 0_f64;
    for i in 0..mesh.nodes.len() {
        if normal[i].length_squared() < 1e-24 || mesh.nodes[i].mass < 1e-12 || mesh.nodes[i].pinned
        {
            continue;
        }
        let c = cell(mesh.nodes[i].position);
        let mut candidates = large.clone();
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    if let Some(list) = grid.get(&[c[0] + x, c[1] + y, c[2] + z]) {
                        candidates.extend(list);
                    }
                }
            }
        }
        let mut best = None;
        let mut best_depth = 0.;
        for j in candidates {
            if visited[j] == i {
                continue;
            }
            visited[j] = i;
            let face = faces[j];
            if face
                .ids
                .iter()
                .any(|v| neighbors[i].binary_search(v).is_ok())
            {
                continue;
            }
            let p = face.ids.map(|v| mesh.nodes[v].position);
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            if n.length_squared() < 0.5 {
                continue;
            }
            // Parallel, outward-facing parts of the same surface are not a contact pair.
            if normal[i].normalize_or_zero().dot(n) > 0.5 {
                continue;
            }
            let old = face.ids.map(|v| mesh.nodes[v].previous);
            let old_normal = (old[1] - old[0]).cross(old[2] - old[0]).normalize_or_zero();
            let old_side = (mesh.nodes[i].previous - old[0]).dot(old_normal);
            let sign = if old_side >= 0. { 1. } else { -1. };
            let n = n * sign;
            let signed = (mesh.nodes[i].position - p[0]).dot(n);
            let margin = skin[i] + face.half_thickness;
            if signed >= margin {
                continue;
            }
            let projected = mesh.nodes[i].position - n * signed;
            let (point, weights) = closest_triangle(projected, p[0], p[1], p[2]);
            if point.distance_squared(projected) > margin * margin {
                continue;
            }
            if old_side.abs() > 0.03 || signed < -0.012 {
                continue;
            }
            let depth = margin - signed;
            if depth > best_depth {
                best_depth = depth;
                best = Some((face.ids, weights, n));
            }
        }
        if let Some((face, w, n)) = best {
            residual = residual.max(best_depth);
            let inverse = 1. / (2000. * dt * dt)
                + 1. / mesh.nodes[i].mass
                + face
                    .iter()
                    .zip(w)
                    .map(|(&j, w)| {
                        if mesh.nodes[j].pinned {
                            0.
                        } else {
                            w * w / mesh.nodes[j].mass.max(1e-12)
                        }
                    })
                    .sum::<f64>();
            let lambda = best_depth / inverse;
            let mass = mesh.nodes[i].mass;
            mesh.nodes[i].position += n * (lambda / mass);
            for (&j, w) in face.iter().zip(w) {
                if !mesh.nodes[j].pinned {
                    let mass = mesh.nodes[j].mass.max(1e-12);
                    mesh.nodes[j].position -= n * (lambda * w / mass);
                }
            }
        }
    }
    residual
}

pub fn filaments_against_kernels(mesh: &mut Mesh, kernels: &mut [Kernel]) {
    for e in &mesh.elements {
        if e.dimension != Dimension::Filament {
            continue;
        }
        let [a, b, _, _] = e.nodes;
        let pa = mesh.nodes[a].position;
        let pb = mesh.nodes[b].position;
        let d = pb - pa;
        let length = d.length();
        if length < 1e-10 {
            continue;
        }
        let radius = (e.volume / (std::f64::consts::PI * length)).sqrt();
        for k in kernels.iter_mut() {
            let t = ((k.position - pa).dot(d) / d.length_squared()).clamp(0., 1.);
            let point = pa + d * t;
            if point.distance_squared(k.position) > (0.006 + radius).powi(2) {
                continue;
            }
            let (distance, normal) = k.surface(point);
            if distance >= radius {
                continue;
            }
            let inv_a = if mesh.nodes[a].pinned {
                0.
            } else {
                1. / mesh.nodes[a].mass.max(1e-12)
            };
            let inv_b = if mesh.nodes[b].pinned {
                0.
            } else {
                1. / mesh.nodes[b].mass.max(1e-12)
            };
            let arm = point - k.position;
            let inv = inv_a * (1. - t).powi(2)
                + inv_b * t * t
                + 1. / k.mass
                + arm
                    .cross(normal)
                    .dot(k.inverse_inertia() * arm.cross(normal));
            let relative = mesh.nodes[a].velocity * (1. - t) + mesh.nodes[b].velocity * t
                - k.velocity
                - k.angular_velocity.cross(arm);
            let impulse = normal * ((-relative.dot(normal)).max(0.) / inv);
            mesh.nodes[a].velocity += impulse * (inv_a * (1. - t));
            mesh.nodes[b].velocity += impulse * (inv_b * t);
            k.impulse(point, -impulse);
            let correction = normal * ((radius - distance) / inv);
            mesh.nodes[a].position += correction * (inv_a * (1. - t));
            mesh.nodes[b].position += correction * (inv_b * t);
            k.position -= correction / k.mass;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::continuum::{
        material::Conformation,
        mesh::{Element, Node},
    };
    #[test]
    fn segment_interior_contact_exchanges_equal_opposite_momentum() {
        let mut mesh = Mesh::default();
        for x in [-0.01, 0.01] {
            let p = Vec3::new(x, 0., 0.022);
            mesh.nodes.push(Node {
                position: p,
                previous: p,
                velocity: -Vec3::Z * 0.01,
                mass: 0.,
                temperature: 70.,
                pinned: false,
            });
        }
        mesh.elements.push(Element {
            nodes: [0, 1, 1, 1],
            dimension: Dimension::Filament,
            volume: 1e-8,
            conformation: Conformation::default(),
        });
        mesh.rebuild_mass(1050.);
        let mut kernels = [Kernel::new(Vec3::new(0., 0., 0.02), 0.)];
        let before = mesh.momentum() + kernels[0].velocity * kernels[0].mass;
        let height = mesh.nodes[0].position.z;
        filaments_against_kernels(&mut mesh, &mut kernels);
        assert!(mesh.nodes[0].position.z > height);
        assert!(
            (mesh.momentum() + kernels[0].velocity * kernels[0].mass - before).length() < 1e-14
        );
    }
}
