//! Conservative local mesh operations. Material volume belongs to elements, not triangles drawn on screen.
use super::{
    material::MozzarellaMaterial,
    mesh::{Dimension, Mesh, Node},
};
use glam::DVec3 as Vec3;
#[derive(Clone, Copy, Debug, Default)]
pub struct TransferReport {
    pub splits: usize,
    pub collapses: usize,
    pub ruptures: usize,
    pub rejected: usize,
    pub momentum_error: f64,
    pub angular_momentum_error: f64,
    pub heat_error: f64,
    pub dissipated_energy: f64,
}
fn angular(mesh: &Mesh) -> Vec3 {
    mesh.nodes
        .iter()
        .map(|n| n.position.cross(n.velocity * n.mass))
        .sum()
}
/// Restore the conserved extensive quantities after a connectivity change.
/// Operations may dissipate kinetic energy, but may not create it.
fn finish(
    before: &Mesh,
    after: &mut Mesh,
    material: &MozzarellaMaterial,
) -> Option<TransferReport> {
    after.rebuild_mass(material.density);
    if after
        .elements
        .iter()
        .any(|e| e.geometry(&after.nodes).is_none())
    {
        return None;
    }
    let bulk_energy = |mesh: &Mesh| {
        mesh.elements
            .iter()
            .filter(|e| e.dimension == Dimension::Volume)
            .map(|e| {
                let j = e.geometry(&mesh.nodes).unwrap().measure / e.volume;
                0.5 * material.bulk_modulus * e.volume * (j - 1.).powi(2)
            })
            .sum::<f64>()
    };
    if bulk_energy(after) > bulk_energy(before) + 1e-9 {
        return None;
    }
    let mass = after.nodes.iter().map(|n| n.mass).sum::<f64>();
    let momentum = before.momentum();
    let free_mass = after
        .nodes
        .iter()
        .filter(|n| !n.pinned)
        .map(|n| n.mass)
        .sum::<f64>();
    if free_mass < 1e-15 {
        return None;
    }
    let dv = (momentum - after.momentum()) / free_mass;
    for n in &mut after.nodes {
        if !n.pinned {
            n.velocity += dv;
        }
    }
    let free_momentum: Vec3 = after
        .nodes
        .iter()
        .filter(|n| !n.pinned)
        .map(|n| n.velocity * n.mass)
        .sum();
    let mean = free_momentum / free_mass;
    let center: Vec3 = after
        .nodes
        .iter()
        .filter(|n| !n.pinned)
        .map(|n| n.position * n.mass)
        .sum::<Vec3>()
        / free_mass;
    let mut inertia = glam::DMat3::ZERO;
    for n in after.nodes.iter().filter(|n| !n.pinned) {
        let r = n.position - center;
        inertia += (glam::DMat3::IDENTITY * r.length_squared() - super::mesh::outer(r, r)) * n.mass;
    }
    let (values, axes) = super::material::eigen(inertia);
    let scale = values.iter().copied().fold(0_f64, f64::max);
    let inverse =
        axes * glam::DMat3::from_diagonal(Vec3::from_array(
            values.map(|v| if v > scale * 1e-12 { 1. / v } else { 0. }),
        )) * axes.transpose();
    let correction = inverse * (angular(before) - angular(after));
    for n in &mut after.nodes {
        if !n.pinned {
            n.velocity += correction.cross(n.position - center);
        }
    }
    let free_angular: Vec3 = after
        .nodes
        .iter()
        .filter(|n| !n.pinned)
        .map(|n| (n.position - center).cross(n.velocity * n.mass))
        .sum();
    let omega = inverse * free_angular;
    let pinned_energy = after
        .nodes
        .iter()
        .filter(|n| n.pinned)
        .map(|n| 0.5 * n.mass * n.velocity.length_squared())
        .sum::<f64>();
    let minimum =
        pinned_energy + 0.5 * free_mass * mean.length_squared() + 0.5 * omega.dot(inertia * omega);
    let energy_before = before.kinetic_energy();
    let energy_after = after.kinetic_energy();
    if energy_after > energy_before + 1e-12 {
        if minimum > energy_before + 1e-12 {
            return None;
        }
        let scale = ((energy_before - minimum).max(0.) / (energy_after - minimum).max(1e-30))
            .sqrt()
            .min(1.);
        for n in &mut after.nodes {
            if !n.pinned {
                let rigid = mean + omega.cross(n.position - center);
                n.velocity = rigid + (n.velocity - rigid) * scale;
            }
        }
    }
    let before_heat = before.heat(material.heat_capacity);
    let correction =
        (before_heat - after.heat(material.heat_capacity)) / (mass * material.heat_capacity);
    for n in &mut after.nodes {
        n.temperature += correction;
    }
    let momentum_error = (momentum - after.momentum()).length();
    let angular_momentum_error = (angular(before) - angular(after)).length();
    let angular_scale = before
        .nodes
        .iter()
        .map(|n| n.mass * n.position.length() * n.velocity.length())
        .sum::<f64>();
    if angular_momentum_error > 1e-8 + angular_scale * 0.01 {
        return None;
    }
    Some(TransferReport {
        momentum_error,
        angular_momentum_error,
        heat_error: (after.heat(material.heat_capacity) - before_heat).abs(),
        dissipated_energy: (energy_before - after.kinetic_energy()).max(0.),
        ..Default::default()
    })
}
pub fn split_edge(
    mesh: &mut Mesh,
    edge: [usize; 2],
    material: &MozzarellaMaterial,
) -> Option<TransferReport> {
    if edge[0] == edge[1] {
        return None;
    }
    let before = mesh.clone();
    let [a, b] = edge;
    let i = mesh.nodes.len();
    let p = (mesh.nodes[a].position + mesh.nodes[b].position) * 0.5;
    mesh.nodes.push(Node {
        position: p,
        previous: (mesh.nodes[a].previous + mesh.nodes[b].previous) * 0.5,
        velocity: (mesh.nodes[a].velocity + mesh.nodes[b].velocity) * 0.5,
        temperature: (mesh.nodes[a].temperature + mesh.nodes[b].temperature) * 0.5,
        mass: 0.,
        pinned: mesh.nodes[a].pinned && mesh.nodes[b].pinned,
    });
    let mut appended = Vec::new();
    for e in &mut mesh.elements {
        if e.ids().contains(&a) && e.ids().contains(&b) {
            let mut second = e.clone();
            e.volume *= 0.5;
            second.volume *= 0.5;
            for n in &mut e.nodes {
                if *n == b {
                    *n = i;
                }
            }
            for n in &mut second.nodes {
                if *n == a {
                    *n = i;
                }
            }
            appended.push(second);
        }
    }
    if appended.is_empty() {
        *mesh = before;
        return None;
    }
    mesh.elements.extend(appended);
    if let Some(mut report) = finish(&before, mesh, material) {
        report.splits = 1;
        Some(report)
    } else {
        *mesh = before;
        None
    }
}
pub fn collapse_edge(
    mesh: &mut Mesh,
    edge: [usize; 2],
    material: &MozzarellaMaterial,
) -> Option<TransferReport> {
    let [a, b] = edge;
    if a == b || mesh.nodes[a].pinned || mesh.nodes[b].pinned {
        return None;
    }
    if mesh
        .elements
        .iter()
        .any(|e| e.dimension == Dimension::Volume && (e.ids().contains(&a) || e.ids().contains(&b)))
    {
        return None;
    }
    let before = mesh.clone();
    let ma = mesh.nodes[a].mass;
    let mb = mesh.nodes[b].mass;
    let total = ma + mb;
    if total < 1e-15 {
        return None;
    }
    mesh.nodes[a].position = (mesh.nodes[a].position * ma + mesh.nodes[b].position * mb) / total;
    mesh.nodes[a].previous = (mesh.nodes[a].previous * ma + mesh.nodes[b].previous * mb) / total;
    mesh.nodes[a].velocity = (mesh.nodes[a].velocity * ma + mesh.nodes[b].velocity * mb) / total;
    mesh.nodes[a].temperature =
        (mesh.nodes[a].temperature * ma + mesh.nodes[b].temperature * mb) / total;
    for e in &mut mesh.elements {
        let mut unique = Vec::new();
        for &i in e.ids() {
            let i = if i == b { a } else { i };
            if !unique.contains(&i) {
                unique.push(i);
            }
        }
        e.dimension = match unique.len() {
            4 => Dimension::Volume,
            3 => Dimension::Sheet,
            2 => Dimension::Filament,
            _ => Dimension::Droplet,
        };
        for i in 0..4 {
            e.nodes[i] = unique[i.min(unique.len() - 1)];
        }
    }
    if let Some(mut report) = finish(&before, mesh, material) {
        report.collapses = 1;
        Some(report)
    } else {
        *mesh = before;
        None
    }
}
/// Re-resolve thickness after compression. Original vertices remain connected;
/// added vertices carry redistributed material, never extra mass or fresh stress.
pub fn inflate(
    mesh: &mut Mesh,
    index: usize,
    material: &MozzarellaMaterial,
) -> Option<TransferReport> {
    let e = mesh.elements.get(index)?.clone();
    if !matches!(e.dimension, Dimension::Sheet | Dimension::Filament)
        || e.ids().iter().any(|&i| mesh.nodes[i].pinned)
    {
        return None;
    }
    let g = e.geometry(&mesh.nodes)?;
    let p = e.nodes.map(|i| mesh.nodes[i].position);
    let (axis, extent, dimension) = if e.dimension == Dimension::Sheet {
        let length = p[0]
            .distance(p[1])
            .max(p[1].distance(p[2]))
            .max(p[2].distance(p[0]));
        let thickness = e.volume / g.measure;
        if thickness < 0.0012 || thickness < 0.5 * (2. * g.measure / length) {
            return None;
        }
        (g.normal, 1.5 * thickness, Dimension::Volume)
    } else {
        let radius = (e.volume / (std::f64::consts::PI * g.measure)).sqrt();
        if radius < 0.0012 || g.measure > 6. * radius {
            return None;
        }
        (
            g.normal.any_orthonormal_vector(),
            radius * 2.,
            Dimension::Sheet,
        )
    };
    if mesh.elements.iter().any(|other| {
        other.dimension == Dimension::Volume && other.ids().iter().any(|i| e.ids().contains(i))
    }) {
        return None;
    }
    let before = mesh.clone();
    let count = e.ids().len() as f64;
    let center = e
        .ids()
        .iter()
        .map(|&i| mesh.nodes[i].position)
        .sum::<Vec3>()
        / count;
    let velocity = e
        .ids()
        .iter()
        .map(|&i| mesh.nodes[i].velocity)
        .sum::<Vec3>()
        / count;
    let temperature = e
        .ids()
        .iter()
        .map(|&i| mesh.nodes[i].temperature)
        .sum::<f64>()
        / count;
    let mut children = Vec::new();
    for sign in [-1., 1.] {
        let position = center + axis * (extent * sign);
        if position.z < 0.00035 || position.truncate().length() > 0.119 {
            *mesh = before;
            return None;
        }
        let id = mesh.nodes.len();
        mesh.nodes.push(Node {
            position,
            previous: position,
            velocity,
            temperature,
            mass: 0.,
            pinned: false,
        });
        let mut child = e.clone();
        child.dimension = dimension;
        child.volume *= 0.5;
        child.nodes = if dimension == Dimension::Volume {
            [e.nodes[0], e.nodes[1], e.nodes[2], id]
        } else {
            [e.nodes[0], e.nodes[1], id, id]
        };
        if dimension == Dimension::Volume && child.geometry(&mesh.nodes).is_none() {
            child.nodes.swap(0, 1);
        }
        children.push(child);
    }
    mesh.elements[index] = children.remove(0);
    mesh.elements.extend(children);
    if let Some(mut report) = finish(&before, mesh, material) {
        report.splits = 1;
        Some(report)
    } else {
        *mesh = before;
        None
    }
}
pub fn adapt(mesh: &mut Mesh, material: &MozzarellaMaterial, spacing: f64) -> TransferReport {
    let mut report = TransferReport::default();
    // Hysteresis against the 0.6 mm dimensional-collapse threshold.
    let mut inflated = 0;
    for index in 0..mesh.elements.len() {
        if let Some(r) = inflate(mesh, index, material) {
            report.splits += r.splits;
            report.dissipated_energy += r.dissipated_energy;
            inflated += 1;
            if inflated == 2 {
                break;
            }
        }
    }
    // A flattened tetrahedron need not have a short edge (slivers are the common case).
    // Transfer its material to its largest face before its altitude becomes unresolved.
    let mut flatten = Vec::new();
    for (index, e) in mesh.elements.iter().enumerate() {
        if e.dimension != Dimension::Volume || e.ids().iter().all(|&i| mesh.nodes[i].pinned) {
            continue;
        }
        let Some(g) = e.geometry(&mesh.nodes) else {
            continue;
        };
        let mut best = [0, 1, 2];
        let mut area = 0_f64;
        for f in [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]] {
            if (0..4).any(|i| mesh.nodes[e.nodes[i]].pinned && !f.contains(&i)) {
                continue;
            }
            let p = f.map(|i| mesh.nodes[e.nodes[i]].position);
            let a = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
            if a > area {
                area = a;
                best = f;
            }
        }
        if 3. * g.measure / area.max(1e-20) < 0.0006 {
            flatten.push((index, best));
        }
    }
    for (index, face) in flatten.into_iter().take(8) {
        let before = mesh.clone();
        let e = &mut mesh.elements[index];
        let ids = face.map(|i| e.nodes[i]);
        e.nodes = [ids[0], ids[1], ids[2], ids[2]];
        e.dimension = Dimension::Sheet;
        if let Some(r) = finish(&before, mesh, material) {
            report.collapses += 1;
            report.dissipated_energy += r.dissipated_energy;
            report.angular_momentum_error =
                report.angular_momentum_error.max(r.angular_momentum_error);
        } else {
            *mesh = before;
            report.rejected += 1;
        }
    }
    let mut narrow = Vec::new();
    for (index, e) in mesh.elements.iter().enumerate() {
        if e.dimension != Dimension::Sheet || e.ids().iter().all(|&i| mesh.nodes[i].pinned) {
            continue;
        }
        let Some(g) = e.geometry(&mesh.nodes) else {
            continue;
        };
        let mut best = [0, 1];
        let mut length = 0.;
        for pair in [[0, 1], [0, 2], [1, 2]] {
            if (0..3).any(|i| mesh.nodes[e.nodes[i]].pinned && !pair.contains(&i)) {
                continue;
            }
            let d = mesh.nodes[e.nodes[pair[0]]]
                .position
                .distance(mesh.nodes[e.nodes[pair[1]]].position);
            if d > length {
                length = d;
                best = pair;
            }
        }
        if 2. * g.measure / length.max(1e-10) < 0.0006 {
            narrow.push((index, best));
        }
    }
    for (index, pair) in narrow.into_iter().take(8) {
        let before = mesh.clone();
        let e = &mut mesh.elements[index];
        let ids = pair.map(|i| e.nodes[i]);
        e.nodes = [ids[0], ids[1], ids[1], ids[1]];
        e.dimension = Dimension::Filament;
        if let Some(r) = finish(&before, mesh, material) {
            report.collapses += 1;
            report.dissipated_energy += r.dissipated_energy;
        } else {
            *mesh = before;
            report.rejected += 1;
        }
    }
    // Bound topology work per accepted step. This is a numerical-resolution budget, not material loss.
    let mut bulk_nodes = vec![false; mesh.nodes.len()];
    for e in &mesh.elements {
        if e.dimension == Dimension::Volume {
            for &i in e.ids() {
                bulk_nodes[i] = true;
            }
        }
    }
    for _ in 0..2 {
        let mut shortest = None;
        let mut longest = None;
        let mut min = 0.001_f64.min(spacing * 0.2);
        let mut max = spacing * 1.8;
        for e in &mesh.elements {
            for a in 0..e.ids().len() {
                for b in a + 1..e.ids().len() {
                    let edge = [e.nodes[a], e.nodes[b]];
                    if mesh.nodes[edge[0]].pinned && mesh.nodes[edge[1]].pinned {
                        continue;
                    }
                    let length = mesh.nodes[edge[0]]
                        .position
                        .distance(mesh.nodes[edge[1]].position);
                    if length < min
                        && !mesh.nodes[edge[0]].pinned
                        && !mesh.nodes[edge[1]].pinned
                        && !bulk_nodes.get(edge[0]).copied().unwrap_or(true)
                        && !bulk_nodes.get(edge[1]).copied().unwrap_or(true)
                    {
                        min = length;
                        shortest = Some(edge);
                    }
                    if length > max {
                        max = length;
                        longest = Some(edge);
                    }
                }
            }
        }
        let operation = if let Some(edge) = shortest {
            collapse_edge(mesh, edge, material)
        } else if let Some(edge) = longest {
            if mesh.nodes.len() < 12000 {
                split_edge(mesh, edge, material)
            } else {
                None
            }
        } else {
            break;
        };
        if let Some(r) = operation {
            report.splits += r.splits;
            report.collapses += r.collapses;
            report.momentum_error = report.momentum_error.max(r.momentum_error);
            report.angular_momentum_error =
                report.angular_momentum_error.max(r.angular_momentum_error);
            report.heat_error = report.heat_error.max(r.heat_error);
            report.dissipated_energy += r.dissipated_energy;
        } else {
            report.rejected += 1;
            break;
        }
    }
    let mut drops = Vec::new();
    for e in &mut mesh.elements {
        if e.dimension != Dimension::Filament {
            continue;
        }
        let Some(g) = e.geometry(&mesh.nodes) else {
            continue;
        };
        if (e.volume / (std::f64::consts::PI * g.measure)).sqrt() < 0.0001 {
            let mut other = e.clone();
            e.dimension = Dimension::Droplet;
            other.dimension = Dimension::Droplet;
            e.volume *= 0.5;
            other.volume *= 0.5;
            other.nodes = [e.nodes[1]; 4];
            e.nodes = [e.nodes[0]; 4];
            drops.push(other);
            report.ruptures += 1;
        }
    }
    if !drops.is_empty() {
        mesh.elements.extend(drops);
        mesh.rebuild_mass(material.density);
    }
    report
}
/// Join a resolved thin feature to an actually contacted bulk face. The contacted
/// tetrahedron is subdivided around the contact point; no mass-bearing edge is invented.
pub fn join_face(
    mesh: &mut Mesh,
    source: usize,
    face: [usize; 3],
    material: &MozzarellaMaterial,
) -> Option<TransferReport> {
    if mesh.nodes[source].pinned || face.contains(&source) {
        return None;
    }
    let index = mesh.elements.iter().position(|e| {
        e.dimension == Dimension::Volume && face.iter().all(|i| e.ids().contains(i))
    })?;
    if mesh.elements[index].ids().contains(&source) {
        return None;
    }
    let old = mesh.elements[index].clone();
    let opposite = *old.ids().iter().find(|i| !face.contains(i))?;
    let p = face.map(|i| mesh.nodes[i].position);
    let (point, weights) =
        super::contact::closest_triangle(mesh.nodes[source].position, p[0], p[1], p[2]);
    if weights.iter().any(|w| *w < 1e-5) {
        return None;
    }
    let before = mesh.clone();
    mesh.nodes[source].position = point;
    let mut children = Vec::new();
    for (a, b, w) in [(0, 1, weights[2]), (1, 2, weights[0]), (2, 0, weights[1])] {
        let mut e = old.clone();
        e.nodes = [face[a], face[b], source, opposite];
        e.volume = old.volume * w;
        if e.geometry(&mesh.nodes).is_none() {
            e.nodes.swap(0, 1);
        }
        children.push(e);
    }
    mesh.elements.swap_remove(index);
    mesh.elements.extend(children);
    if let Some(mut report) = finish(&before, mesh, material) {
        report.splits = 1;
        Some(report)
    } else {
        *mesh = before;
        None
    }
}
pub fn coalesce(mesh: &mut Mesh, material: &MozzarellaMaterial) -> Option<TransferReport> {
    let mut parent: Vec<_> = (0..mesh.nodes.len()).collect();
    fn root(parent: &mut [usize], i: usize) -> usize {
        if parent[i] != i {
            parent[i] = root(parent, parent[i]);
        }
        parent[i]
    }
    let mut extent = vec![0_f64; mesh.nodes.len()];
    for e in &mesh.elements {
        let a = root(&mut parent, e.nodes[0]);
        for &i in e.ids() {
            let b = root(&mut parent, i);
            parent[b] = a;
        }
        let Some(g) = e.geometry(&mesh.nodes) else {
            continue;
        };
        let radius = match e.dimension {
            Dimension::Volume => 0.,
            Dimension::Sheet => e.volume / g.measure / 2.,
            Dimension::Filament => (e.volume / (std::f64::consts::PI * g.measure)).sqrt(),
            Dimension::Droplet => (3. * e.volume / (4. * std::f64::consts::PI)).cbrt(),
        };
        for &i in e.ids() {
            extent[i] = extent[i].max(radius);
        }
    }
    let boundary = mesh.boundary();
    for (i, &radius) in extent.iter().enumerate() {
        if radius <= 0. || radius > 0.003 || mesh.nodes[i].pinned || mesh.nodes[i].mass < 1e-12 {
            continue;
        }
        for &f in &boundary {
            if root(&mut parent, i) == root(&mut parent, f[0]) {
                continue;
            }
            let p = f.map(|i| mesh.nodes[i].position);
            let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let side = (mesh.nodes[i].position - p[0]).dot(normal);
            if side < 0. || side > radius {
                continue;
            }
            let (point, w) =
                super::contact::closest_triangle(mesh.nodes[i].position, p[0], p[1], p[2]);
            if point.distance(mesh.nodes[i].position) > radius {
                continue;
            }
            let surface: Vec3 = f
                .iter()
                .zip(w)
                .map(|(&i, w)| mesh.nodes[i].velocity * w)
                .sum();
            if (mesh.nodes[i].velocity - surface).dot(normal) > 0.005 {
                continue;
            }
            if let Some(report) = join_face(mesh, i, f, material) {
                return Some(report);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::continuum::material::Conformation;
    use crate::continuum::mesh::Element;
    #[test]
    fn compressed_sheet_recovers_bulk_without_creating_mass_or_energy() {
        let material = MozzarellaMaterial::default();
        let mut mesh = Mesh::default();
        for p in [Vec3::ZERO, Vec3::X * 0.01, Vec3::Y * 0.01] {
            let position = p + Vec3::Z * 0.04;
            mesh.nodes.push(Node {
                position,
                previous: position,
                velocity: Vec3::X * 0.01,
                temperature: 65.,
                mass: 0.,
                pinned: false,
            });
        }
        mesh.elements.push(Element {
            nodes: [0, 1, 2, 2],
            dimension: Dimension::Sheet,
            volume: 5e-7,
            conformation: Conformation::default(),
        });
        mesh.rebuild_mass(material.density);
        let momentum = mesh.momentum();
        let heat = mesh.heat(material.heat_capacity);
        let energy = mesh.kinetic_energy();
        inflate(&mut mesh, 0, &material).unwrap();
        assert!(
            mesh.elements
                .iter()
                .all(|e| e.dimension == Dimension::Volume)
        );
        assert!((mesh.total_volume() - 5e-7).abs() < 1e-18);
        assert!((mesh.momentum() - momentum).length() < 1e-12);
        assert!((mesh.heat(material.heat_capacity) - heat).abs() < 1e-9);
        assert!(mesh.kinetic_energy() <= energy + 1e-12);
        for e in &mesh.elements {
            assert!((e.geometry(&mesh.nodes).unwrap().measure / e.volume - 1.).abs() < 1e-12);
        }
    }
    #[test]
    fn refinement_preserves_mass_momentum_heat_and_stress() {
        let m = MozzarellaMaterial::default();
        let mut mesh = Mesh::slab(0.02, false);
        for n in &mut mesh.nodes {
            n.velocity = Vec3::new(0.1, 0.2, 0.3);
            n.temperature = 50. + n.position.x * 10.;
        }
        // Distinct nonzero histories catch a lost or aliased slow mode during transfer.
        let history = std::array::from_fn(|k| {
            let strain = (k + 1) as f64 * 0.1;
            glam::DMat3::from_diagonal(Vec3::new(strain, -strain / 2., -strain / 2.))
        });
        for e in &mut mesh.elements {
            e.conformation.log_a = history;
        }
        let volume = mesh.total_volume();
        let momentum = mesh.momentum();
        let heat = mesh.heat(m.heat_capacity);
        let edge = [mesh.elements[0].nodes[0], mesh.elements[0].nodes[1]];
        let report = split_edge(&mut mesh, edge, &m).unwrap();
        assert_eq!(report.splits, 1);
        assert!(
            mesh.elements
                .iter()
                .all(|e| e.conformation.log_a == history)
        );
        assert!((mesh.total_volume() - volume).abs() < 1e-15);
        assert!((mesh.momentum() - momentum).length() < 1e-12);
        assert!((mesh.heat(m.heat_capacity) - heat).abs() < 1e-8);
        assert!(report.dissipated_energy < 1e-12);
    }
    #[test]
    fn collapsing_volume_creates_mass_bearing_sheet() {
        let m = MozzarellaMaterial::default();
        let mut mesh = Mesh::default();
        for p in [Vec3::ZERO, Vec3::X * 0.01, Vec3::Y * 0.01, Vec3::Z * 0.0001] {
            mesh.nodes.push(Node {
                position: p,
                previous: p,
                velocity: Vec3::ZERO,
                mass: 0.,
                temperature: 70.,
                pinned: false,
            });
        }
        mesh.elements.push(Element {
            nodes: [0, 1, 2, 3],
            dimension: Dimension::Volume,
            volume: 1e-8,
            conformation: Conformation::default(),
        });
        mesh.rebuild_mass(m.density);
        let report = adapt(&mut mesh, &m, 0.012);
        assert!(report.collapses > 0);
        assert_eq!(mesh.elements[0].dimension, Dimension::Sheet);
        assert_eq!(mesh.total_volume(), 1e-8);
        assert!((mesh.nodes.iter().map(|n| n.mass).sum::<f64>() - 1e-8 * m.density).abs() < 1e-15);
    }
    #[test]
    fn a_droplet_joins_only_after_actual_surface_contact() {
        let m = MozzarellaMaterial::default();
        let mut mesh = Mesh::slab(0.02, false);
        let face = mesh
            .boundary()
            .into_iter()
            .find(|f| {
                let p = f.map(|i| mesh.nodes[i].position);
                (p[1] - p[0]).cross(p[2] - p[0]).normalize().z > 0.9
            })
            .unwrap();
        let center: Vec3 = face.iter().map(|&i| mesh.nodes[i].position).sum::<Vec3>() / 3.;
        let i = mesh.nodes.len();
        mesh.nodes.push(Node {
            position: center + Vec3::Z * 0.003,
            previous: center + Vec3::Z * 0.003,
            velocity: Vec3::ZERO,
            mass: 0.,
            temperature: 40.,
            pinned: false,
        });
        mesh.elements.push(Element {
            nodes: [i; 4],
            dimension: Dimension::Droplet,
            volume: 1e-10,
            conformation: Conformation::default(),
        });
        mesh.rebuild_mass(m.density);
        assert!(coalesce(&mut mesh, &m).is_none());
        mesh.nodes[i].position = center + Vec3::Z * 0.00005;
        let volume = mesh.total_volume();
        let heat = mesh.heat(m.heat_capacity);
        assert!(coalesce(&mut mesh, &m).is_some());
        assert!((mesh.total_volume() - volume).abs() < 1e-15);
        assert!((mesh.heat(m.heat_capacity) - heat).abs() < 1e-8);
        assert!(
            mesh.elements
                .iter()
                .any(|e| e.dimension == Dimension::Volume && e.ids().contains(&i))
        );
    }
}
