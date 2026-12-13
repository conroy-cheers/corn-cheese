use super::contact::{Kernel, Spoon, closest_triangle};
use super::{
    linear::pcg,
    material::MozzarellaMaterial,
    mesh::{Dimension, Mesh},
};
#[derive(Clone, Copy, Debug)]
pub struct ThermalSettings {
    pub speed: f64,
    pub hold: bool,
    pub ambient: f64,
    pub convection: f64,
    pub emissivity: f64,
}
impl Default for ThermalSettings {
    fn default() -> Self {
        Self {
            speed: 1.,
            hold: false,
            ambient: 22.,
            convection: 10.,
            emissivity: 0.95,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Reservoir {
    pub temperature: f64,
    pub capacity: f64,
}
impl Default for Reservoir {
    fn default() -> Self {
        Self {
            temperature: 90.,
            capacity: 0.8 * 460.,
        }
    }
}

pub struct ThermalBodies<'a> {
    pub pan: &'a mut Reservoir,
    pub kernels: &'a mut [Kernel],
    pub spoon: &'a mut Spoon,
}

/// Backward Euler thermal network, with a positive edge conductance and explicit energy ledger.
/// Pair conductances preserve energy exactly; ambient terms are external heat transfer.
pub fn advance(
    mesh: &mut Mesh,
    material: &MozzarellaMaterial,
    settings: ThermalSettings,
    boundary: &[[usize; 3]],
    bodies: ThermalBodies<'_>,
    dt: f64,
) -> f64 {
    let ThermalBodies {
        pan,
        kernels,
        spoon,
    } = bodies;
    if settings.hold {
        return 0.;
    }
    let dt = dt * settings.speed;
    let n = mesh.nodes.len();
    let spoon_index = n + 1 + kernels.len();
    let count = spoon_index + 1;
    let mut capacity: Vec<_> = mesh
        .nodes
        .iter()
        .map(|v| (v.mass * material.heat_capacity).max(1e-12))
        .collect();
    capacity.push(pan.capacity);
    capacity.extend(kernels.iter().map(|k| k.mass * 3200.));
    capacity.push(0.03 * 500.);
    let mut old: Vec<_> = mesh.nodes.iter().map(|v| v.temperature).collect();
    old.push(pan.temperature);
    old.extend(kernels.iter().map(|k| k.temperature));
    old.push(spoon.temperature);
    let mut edges = Vec::new();
    for e in &mesh.elements {
        for a in 0..e.ids().len() {
            for b in a + 1..e.ids().len() {
                let i = e.nodes[a];
                let j = e.nodes[b];
                let d2 = mesh.nodes[i]
                    .position
                    .distance_squared(mesh.nodes[j].position)
                    .max(1e-12);
                let k = material.conductivity * e.volume / (d2 * e.ids().len() as f64);
                edges.push((i, j, k * dt));
            }
        }
    }
    let mut solid_areas: Vec<_> = kernels
        .iter()
        .map(|k| 4. * std::f64::consts::PI * k.radii.length_squared() / 3.)
        .collect();
    let mut spoon_covered = 0.;
    let mut covered = vec![0.; n];
    for f in boundary {
        let p = f.map(|i| mesh.nodes[i].position);
        let area = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
        for (j, kernel) in kernels.iter().enumerate() {
            let (point, weights) = closest_triangle(kernel.position, p[0], p[1], p[2]);
            let (distance, _) = kernel.surface(point);
            if distance.abs() < 0.0006 {
                let contact_area = area.min(0.000005);
                solid_areas[j] = (solid_areas[j] - contact_area).max(0.);
                for (&i, w) in f.iter().zip(weights) {
                    edges.push((i, n + 1 + j, dt * 250. * contact_area * w));
                    covered[i] += contact_area * w;
                }
            }
        }
        for &i in f {
            let node = &mesh.nodes[i];
            if spoon.contact(node.position, node.previous, 0.001).is_some() {
                edges.push((i, spoon_index, dt * 250. * area / 3.));
                covered[i] += area / 3.;
                spoon_covered += area / 3.;
            }
        }
    }
    let mut exposed = vec![0.; n];
    let mut floor = vec![0.; n];
    for f in boundary {
        let p = f.map(|i| mesh.nodes[i].position);
        let area = (p[1] - p[0]).cross(p[2] - p[0]).length() / 2.;
        for &i in f {
            if mesh.nodes[i].position.z < 0.0015 {
                floor[i] += area / 3.;
            } else {
                exposed[i] += area / 3.;
            }
        }
    }
    for e in &mesh.elements {
        let Some(g) = e.geometry(&mesh.nodes) else {
            continue;
        };
        let area = match e.dimension {
            Dimension::Sheet => 2. * g.measure,
            Dimension::Filament => 2. * (std::f64::consts::PI * e.volume * g.measure).sqrt(),
            Dimension::Droplet => {
                4. * std::f64::consts::PI
                    * (3. * e.volume / (4. * std::f64::consts::PI)).powf(2. / 3.)
            }
            Dimension::Volume => 0.,
        };
        for &i in e.ids() {
            exposed[i] += area / e.ids().len() as f64;
        }
    }
    let mut ambient = vec![0.; count];
    for i in 0..n {
        let t = old[i] + 273.15;
        let a = settings.ambient + 273.15;
        let radiation = settings.emissivity * 5.670374419e-8 * (t + a) * (t * t + a * a);
        ambient[i] = dt * (exposed[i] - covered[i]).max(0.) * (settings.convection + radiation);
        if floor[i] > 0. {
            edges.push((i, n, dt * floor[i] * 250.));
        }
    }
    ambient[n] = dt * 0.06 * settings.convection;
    for (j, area) in solid_areas.iter().enumerate() {
        ambient[n + 1 + j] = dt * area * settings.convection;
    }
    ambient[spoon_index] = dt * (0.004 - spoon_covered).max(0.) * settings.convection;
    let mut diagonal: Vec<_> = capacity.iter().zip(&ambient).map(|(c, a)| c + a).collect();
    for &(i, j, k) in &edges {
        diagonal[i] += k;
        diagonal[j] += k;
    }
    let rhs: Vec<_> = (0..count)
        .map(|i| capacity[i] * old[i] + ambient[i] * settings.ambient)
        .collect();
    let mut next = old.clone();
    pcg(&rhs, &diagonal, &mut next, 80, 1e-11, |x, out| {
        for i in 0..count {
            out[i] = (capacity[i] + ambient[i]) * x[i];
        }
        for &(i, j, k) in &edges {
            let heat = k * (x[i] - x[j]);
            out[i] += heat;
            out[j] -= heat;
        }
    });
    for (node, &t) in mesh.nodes.iter_mut().zip(&next) {
        node.temperature = t;
    }
    pan.temperature = next[n];
    for (j, kernel) in kernels.iter_mut().enumerate() {
        kernel.temperature = next[n + 1 + j];
    }
    spoon.temperature = next[spoon_index];
    ambient
        .iter()
        .zip(next)
        .map(|(a, t)| a * (settings.ambient - t))
        .sum()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insulated_exchange_conserves_energy() {
        let mut mesh = Mesh::slab(0.02, true);
        let boundary = mesh.boundary();
        let material = MozzarellaMaterial::default();
        let mut pan = Reservoir::default();
        for (i, n) in mesh.nodes.iter_mut().enumerate() {
            n.temperature = if i % 2 == 0 { 40. } else { 80. };
        }
        let mut spoon = Spoon::default();
        let before = spoon.temperature * 0.03 * 500.
            + mesh.heat(material.heat_capacity)
            + pan.temperature * pan.capacity;
        let settings = ThermalSettings {
            convection: 0.,
            emissivity: 0.,
            ..Default::default()
        };
        for _ in 0..10 {
            advance(
                &mut mesh,
                &material,
                settings,
                &boundary,
                ThermalBodies {
                    pan: &mut pan,
                    kernels: &mut [],
                    spoon: &mut spoon,
                },
                0.1,
            );
        }
        let after = spoon.temperature * 0.03 * 500.
            + mesh.heat(material.heat_capacity)
            + pan.temperature * pan.capacity;
        assert!((after - before).abs() < before.abs() * 1e-10);
        assert!(
            mesh.nodes
                .iter()
                .all(|n| n.temperature >= 40. && n.temperature <= 90.)
        );
    }
}
