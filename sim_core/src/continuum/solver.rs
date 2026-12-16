use super::{
    contact::{Kernel, Spoon, node_contacts, pan_contact},
    linear::pcg,
    material::{MozzarellaMaterial, trace},
    mesh::{Dimension, Geometry, Mesh},
    thermal::{self, Reservoir, ThermalSettings},
};
use glam::DVec3 as Vec3;

#[derive(Clone, Copy, Debug, Default)]
pub struct Diagnostics {
    pub time: f64,
    pub step: f64,
    pub retries: u64,
    pub volume_error: f64,
    pub pressure_residual: f64,
    pub viscosity_residual: f64,
    pub max_contact: f64,
    pub external_heat: f64,
    pub max_stress: f64,
    pub local_volume_rms: f64,
    pub local_volume_max: f64,
    pub max_height: f64,
    pub grip_force_n: f64,
    pub topology_changes: u64,
    pub accepted_steps: u64,
    pub coalescences: u64,
}
#[derive(Clone, Debug)]
pub struct Simulation {
    pub mesh: Mesh,
    pub material: MozzarellaMaterial,
    pub thermal: ThermalSettings,
    pub pan: Reservoir,
    pub spoon: Spoon,
    pub kernels: Vec<Kernel>,
    pub diagnostics: Diagnostics,
    pub tensile: bool,
    /// Requested separation per grip; actual motion is rate bounded.
    pub grip_extension: f64,
    pub grip_position: f64,
    pub spacing: f64,
    pub gravity: Vec3,
    boundary: Vec<[usize; 3]>,
    reference: Vec<Vec3>,
}
impl Simulation {
    pub fn new(spacing: f64, kernels: usize, tensile: bool) -> Self {
        let mesh = Mesh::slab(spacing, tensile);
        let boundary = mesh.boundary();
        let reference = mesh.nodes.iter().map(|n| n.position).collect();
        let mut corn = Vec::new();
        if !tensile {
            for i in 0..kernels {
                let angle = i as f64 * 2.399963229728653;
                let r = 0.1 * ((i as f64 + 0.5) / kernels as f64).sqrt();
                corn.push(Kernel::new(
                    Vec3::new(r * angle.cos(), r * angle.sin(), 0.012),
                    angle,
                ));
            }
        }
        Self {
            mesh,
            material: MozzarellaMaterial::default(),
            thermal: ThermalSettings::default(),
            pan: Reservoir::default(),
            spoon: Spoon::default(),
            kernels: corn,
            diagnostics: Diagnostics::default(),
            tensile,
            grip_extension: 0.,
            grip_position: 0.,
            spacing,
            gravity: Vec3::new(0., 0., -9.81),
            boundary,
            reference,
        }
    }
    pub fn boundary(&self) -> &[[usize; 3]] {
        &self.boundary
    }
    /// Resolution-dependent material-volume slice estimate and material connectivity.
    pub fn tensile_measurement(&self) -> (bool, f64) {
        let mut parent: Vec<_> = (0..self.mesh.nodes.len()).collect();
        fn root(p: &mut [usize], i: usize) -> usize {
            if p[i] != i {
                p[i] = root(p, p[i]);
            }
            p[i]
        }
        for e in &self.mesh.elements {
            let a = root(&mut parent, e.nodes[0]);
            for &i in e.ids() {
                let b = root(&mut parent, i);
                parent[b] = a;
            }
        }
        let mut left = std::collections::BTreeSet::new();
        for (i, n) in self.mesh.nodes.iter().enumerate() {
            if n.pinned && self.reference[i].x < 0. {
                left.insert(root(&mut parent, i));
            }
        }
        let connected = self.mesh.nodes.iter().enumerate().any(|(i, n)| {
            n.pinned && self.reference[i].x > 0. && left.contains(&root(&mut parent, i))
        });
        let extent = 0.04 + self.grip_position;
        let width = extent * 2. / 20.;
        let mut bins = [0_f64; 20];
        for e in &self.mesh.elements {
            let min = e
                .ids()
                .iter()
                .map(|&i| self.mesh.nodes[i].position.x)
                .fold(f64::INFINITY, f64::min);
            let max = e
                .ids()
                .iter()
                .map(|&i| self.mesh.nodes[i].position.x)
                .fold(f64::NEG_INFINITY, f64::max);
            for (b, area) in bins.iter_mut().enumerate() {
                let a = -extent + b as f64 * width;
                let z = a + width;
                if max - min > 1e-10 {
                    *area += e.volume * (max.min(z) - min.max(a)).max(0.) / (max - min) / width;
                } else if min >= a && min < z {
                    *area += e.volume / width;
                }
            }
        }
        (connected, bins.into_iter().fold(f64::INFINITY, f64::min))
    }
    pub fn reset(&mut self) {
        let material = self.material.clone();
        let thermal = self.thermal;
        *self = Self::new(self.spacing, self.kernels.len(), self.tensile);
        self.material = material;
        self.mesh.rebuild_mass(self.material.density);
        self.thermal = thermal;
    }
    /// Returns actual elapsed simulation time. A failed attempt never commits partial state.
    pub fn advance(&mut self, requested: f64) -> Result<f64, String> {
        if !self.material.validate()
            || !requested.is_finite()
            || requested <= 0.
            || !self.thermal.speed.is_finite()
            || !(1.0..=20.0).contains(&self.thermal.speed)
            || !self.thermal.ambient.is_finite()
            || !(-20.0..=100.0).contains(&self.thermal.ambient)
            || !self.thermal.convection.is_finite()
            || self.thermal.convection < 0.
            || !self.thermal.emissivity.is_finite()
            || !(0.0..=1.0).contains(&self.thermal.emissivity)
        {
            return Err("invalid material or timestep".into());
        }
        let mut dt = requested.min(1. / 120.);
        let max_speed = self
            .mesh
            .nodes
            .iter()
            .filter(|n| n.mass > 1e-12)
            .map(|n| n.velocity.length())
            .fold(0_f64, f64::max)
            .max(self.spoon.velocity.length());
        if max_speed > 1e-8 {
            dt = dt.min(self.spacing * 0.2 / max_speed);
        }
        // Partition the requested interval evenly. A CFL-limited first step
        // must not leave a microscopic frame remainder on which positional
        // contact residuals turn into enormous reconstructed velocities.
        dt = requested / (requested / dt).ceil();
        if dt < 1e-7 {
            return Err("required timestep below numerical floor; state retained".into());
        }
        let backup = self.clone();
        for retry in 0..9 {
            if retry > 0 {
                *self = backup.clone();
            }
            if self.try_step(dt) {
                self.diagnostics.retries += retry;
                let report = super::topology::adapt(&mut self.mesh, &self.material, self.spacing);
                if report.splits + report.collapses + report.ruptures > 0 {
                    self.boundary = self.mesh.boundary();
                    while self.reference.len() < self.mesh.nodes.len() {
                        self.reference
                            .push(self.mesh.nodes[self.reference.len()].position);
                    }
                    self.diagnostics.topology_changes +=
                        (report.splits + report.collapses + report.ruptures) as u64;
                }
                self.diagnostics.accepted_steps += 1;
                if self.diagnostics.accepted_steps.is_multiple_of(8)
                    && super::topology::coalesce(&mut self.mesh, &self.material).is_some()
                {
                    self.boundary = self.mesh.boundary();
                    self.diagnostics.coalescences += 1;
                }
                self.diagnostics.step = dt;
                self.diagnostics.time += dt;
                self.diagnostics.external_heat += thermal::advance(
                    &mut self.mesh,
                    &self.material,
                    self.thermal,
                    &self.boundary,
                    thermal::ThermalBodies {
                        pan: &mut self.pan,
                        kernels: &mut self.kernels,
                        spoon: &mut self.spoon,
                    },
                    dt,
                );
                return Ok(dt);
            }
            dt *= 0.5;
        }
        *self = backup;
        Err("continuum step failed after eight timestep subdivisions; state retained".into())
    }
    fn try_step(&mut self, dt: f64) -> bool {
        self.grip_position +=
            (self.grip_extension - self.grip_position).clamp(-0.02 * dt, 0.02 * dt);
        let nodes = &self.mesh.nodes;
        let n = nodes.len();
        let geometries: Option<Vec<Geometry>> = self
            .mesh
            .elements
            .iter()
            .map(|e| e.geometry(nodes))
            .collect();
        let Some(geometries) = geometries else {
            if std::env::var_os("CORN_DEBUG").is_some() {
                eprintln!("step rejected at {} dt={dt}", line!());
            }
            return false;
        };
        let props: Vec<_> = self
            .mesh
            .elements
            .iter()
            .map(|e| self.material.at(e.temperature(nodes)))
            .collect();
        let mut force = vec![Vec3::ZERO; n];
        let mut max_stress = 0_f64;
        // Include implicit relaxation in the force predictor. Using the old
        // singular FENE stress explicitly can accelerate a nearly extended cell
        // without bound even though the end-of-step relaxation is well behaved.
        let relaxed: Option<Vec<_>> = self
            .mesh
            .elements
            .iter()
            .zip(&props)
            .map(|(e, p)| {
                e.conformation
                    .advanced_deformation(glam::DMat3::IDENTITY, dt, *p)
            })
            .collect();
        let Some(relaxed) = relaxed else {
            if std::env::var_os("CORN_DEBUG").is_some() {
                eprintln!("relaxation predictor rejected dt={dt}");
            }
            return false;
        };
        for (((e, g), p), c) in self
            .mesh
            .elements
            .iter()
            .zip(&geometries)
            .zip(&props)
            .zip(&relaxed)
        {
            let Some(mut stress) = c.stress(*p) else {
                if std::env::var_os("CORN_DEBUG").is_some() {
                    eprintln!("step rejected at {} dt={dt}", line!());
                }
                return false;
            };
            if e.dimension == Dimension::Volume {
                let j = g.measure / e.volume;
                stress += glam::DMat3::IDENTITY * (self.material.bulk_modulus * (j - 1.) * j);
            }
            max_stress = max_stress.max(
                stress
                    .to_cols_array()
                    .iter()
                    .fold(0_f64, |m, s| m.max(s.abs())),
            );
            stress = e.reduce_stress(*g, stress);
            for (a, &i) in e.ids().iter().enumerate() {
                force[i] -= stress * g.gradients[a] * e.volume;
            }
        }
        // Variational surface area force on the actual boundary, not attraction between neighbours.
        for f in &self.boundary {
            let p = f.map(|i| nodes[i].position);
            let cross = (p[1] - p[0]).cross(p[2] - p[0]);
            let normal = cross.normalize_or_zero();
            for a in 0..3 {
                force[f[a]] -= normal.cross(p[(a + 2) % 3] - p[(a + 1) % 3])
                    * 0.5
                    * self.material.surface_tension;
            }
        }
        for (e, g) in self.mesh.elements.iter().zip(&geometries) {
            if e.dimension == Dimension::Sheet {
                let p = e.nodes.map(|i| nodes[i].position);
                for a in 0..3 {
                    force[e.nodes[a]] -= g.normal.cross(p[(a + 2) % 3] - p[(a + 1) % 3])
                        * self.material.surface_tension;
                }
            }
            if e.dimension == Dimension::Filament {
                let radius = (e.volume / (std::f64::consts::PI * g.measure)).sqrt();
                let f = g.normal * (std::f64::consts::PI * radius * self.material.surface_tension);
                force[e.nodes[0]] += f;
                force[e.nodes[1]] -= f;
            }
        }
        if !self.tensile {
            let mut area = vec![0.; n];
            for f in &self.boundary {
                let p = f.map(|i| nodes[i].position);
                let a = (p[1] - p[0]).cross(p[2] - p[0]).length() / 6.;
                for &i in f {
                    area[i] += a;
                }
            }
            for (i, node) in nodes.iter().enumerate() {
                let Some((distance, normal)) = self.spoon.wetting_surface(node.position) else {
                    continue;
                };
                let range = 0.0008;
                if distance > range || node.mass < 1e-12 {
                    continue;
                }
                let fraction = (1. - distance / range).max(0.);
                let attraction =
                    -normal * (2. * self.material.work_of_adhesion * area[i] / range * fraction);
                let relative = node.velocity - self.spoon.velocity;
                let tangential = relative - normal * relative.dot(normal);
                // Backward-Euler local slip drag; its impulse cannot reverse the relative motion.
                let beta = self.material.boundary_slip * area[i] * fraction;
                let drag = -tangential * (beta / (1. + beta * dt / node.mass));
                force[i] += attraction + drag;
                self.spoon.reaction -= attraction + drag;
            }
        }
        let mobile: Vec<_> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                if n.pinned || n.mass < 1e-12 {
                    Vec3::ZERO
                } else if n.position.z <= 0.000351 && force[i].z <= -n.mass * self.gravity.z {
                    Vec3::new(1., 1., 0.)
                } else {
                    Vec3::ONE
                }
            })
            .collect();
        let mass: Vec<_> = nodes.iter().map(|n| n.mass.max(1e-12)).collect();
        let inverse: Vec<_> = mass.iter().zip(&mobile).map(|(m, v)| *v / *m).collect();
        let fixed: Vec<_> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                if n.pinned {
                    (self.reference[i]
                        + Vec3::X * self.reference[i].x.signum() * self.grip_position
                        - n.position)
                        / dt
                } else {
                    Vec3::ZERO
                }
            })
            .collect();
        let velocity: Vec<_> = nodes.iter().map(|n| n.velocity).collect();
        let mut rhs = vec![0.; n * 3];
        let mut solution = vec![0.; n * 3];
        let mut diagonal = vec![0.; n * 3];
        for i in 0..n {
            let acceleration = (force[i] / mass[i] + self.gravity) * mobile[i];
            for a in 0..3 {
                solution[i * 3 + a] = velocity[i][a] * mobile[i][a];
                rhs[i * 3 + a] = mass[i] * (velocity[i][a] + acceleration[a] * dt);
                diagonal[i * 3 + a] = mass[i];
            }
        }
        // Consistent FEM viscosity plus linearly implicit elastic force:
        // f(x + dt*v) ~= f(x) - dt*K*v. The tangent belongs only on
        // the left-hand side; adding K*v_old to the RHS creates an explicit
        // spring update with insufficient damping near the extension barrier.
        let tangent: Vec<_> = relaxed
            .iter()
            .zip(&props)
            .map(|(c, p)| c.tangent(*p).unwrap_or(f64::INFINITY))
            .collect();
        let weights: Vec<_> = self
            .mesh
            .elements
            .iter()
            .zip(&props)
            .zip(&tangent)
            .map(|((e, p), t)| e.volume * dt * (p.viscosity + dt * t))
            .collect();
        for ((e, g), &w) in self.mesh.elements.iter().zip(&geometries).zip(&weights) {
            for (a, &i) in e.ids().iter().enumerate() {
                for c in 0..3 {
                    diagonal[3 * i + c] += 4. * w * g.gradients[a].length_squared();
                    if e.dimension == Dimension::Volume {
                        diagonal[3 * i + c] += self.material.bulk_modulus
                            * dt
                            * dt
                            * g.measure
                            * g.gradients[a][c].powi(2);
                    }
                }
            }
        }
        let apply = |x: &[f64], out: &mut [f64]| {
            for i in 0..n {
                for c in 0..3 {
                    out[3 * i + c] = mass[i] * x[3 * i + c];
                }
            }
            for ((e, g), &w) in self.mesh.elements.iter().zip(&geometries).zip(&weights) {
                let mut l = glam::DMat3::ZERO;
                for (a, &i) in e.ids().iter().enumerate() {
                    l += super::mesh::outer(
                        Vec3::new(x[3 * i], x[3 * i + 1], x[3 * i + 2]) * mobile[i],
                        g.gradients[a],
                    );
                }
                let l = e.lift_gradient(*g, l);
                let mut stress = (l + l.transpose()) * w;
                if e.dimension == Dimension::Volume {
                    stress += glam::DMat3::IDENTITY
                        * (self.material.bulk_modulus * dt * dt * g.measure * trace(l));
                }
                let stress = e.reduce_stress(*g, stress);
                for (a, &i) in e.ids().iter().enumerate() {
                    let f = stress * g.gradients[a];
                    for c in 0..3 {
                        out[3 * i + c] += f[c] * mobile[i][c];
                    }
                }
            }
        };
        for ((e, g), &w) in self.mesh.elements.iter().zip(&geometries).zip(&weights) {
            let l = e.gradient(*g, &fixed);
            let mut stress = (l + l.transpose()) * w;
            if e.dimension == Dimension::Volume {
                stress += glam::DMat3::IDENTITY
                    * (self.material.bulk_modulus * dt * dt * g.measure * trace(l));
            }
            let stress = e.reduce_stress(*g, stress);
            for (a, &i) in e.ids().iter().enumerate() {
                let f = stress * g.gradients[a];
                for c in 0..3 {
                    rhs[3 * i + c] -= f[c];
                }
            }
        }
        for i in 0..n {
            for c in 0..3 {
                if mobile[i][c] == 0. {
                    rhs[3 * i + c] = 0.;
                    diagonal[3 * i + c] = mass[i];
                }
            }
        }
        let (_, viscosity_residual) = pcg(&rhs, &diagonal, &mut solution, 80, 1e-6, apply);
        if !viscosity_residual.is_finite() || viscosity_residual > 0.01 {
            if std::env::var_os("CORN_DEBUG").is_some() {
                eprintln!("step rejected at {} dt={dt}", line!());
            }
            return false;
        }
        let mut v: Vec<_> = solution
            .as_chunks::<3>()
            .0
            .iter()
            .map(|s| Vec3::new(s[0], s[1], s[2]))
            .collect();
        for i in 0..n {
            v[i] = v[i] * mobile[i] + fixed[i];
        }
        // Nodal, volume-averaged divergence. Pressure is zero at exposed volume boundary nodes.
        // This uses a shared nodal pressure field rather than one locking P0 pressure per tet.
        let mut free = vec![false; n];
        for f in &self.boundary {
            for &i in f {
                free[i] = nodes[i].position.z > 0.000351;
            }
        }
        let mut b = vec![0.; n];
        let mut pdiag = vec![1e-20; n];
        let mut nodal_volume = vec![0.; n];
        for (e, g) in self.mesh.elements.iter().zip(&geometries) {
            if e.dimension != Dimension::Volume {
                continue;
            }
            let divergence = e
                .ids()
                .iter()
                .enumerate()
                .map(|(a, &i)| g.gradients[a].dot(v[i]))
                .sum::<f64>();
            let correction = ((g.measure - e.volume) / e.volume) / dt;
            let w = e.volume / 4.;
            let diagonal = g
                .gradients
                .iter()
                .zip(e.nodes)
                .map(|(g, i)| g.dot(*g * inverse[i]))
                .sum::<f64>()
                * w
                * w;
            for &i in e.ids() {
                b[i] += w * (divergence + correction * 0.02);
                pdiag[i] += diagonal;
                nodal_volume[i] += w;
            }
        }
        for i in 0..n {
            if free[i] {
                b[i] = 0.;
                pdiag[i] = 1.;
            }
        }
        let mut pressure = vec![0.; n];
        let gradient = |p: &[f64]| {
            let mut result = vec![Vec3::ZERO; n];
            for (e, g) in self.mesh.elements.iter().zip(&geometries) {
                if e.dimension != Dimension::Volume {
                    continue;
                }
                let mean = e
                    .ids()
                    .iter()
                    .map(|&i| if free[i] { 0. } else { p[i] })
                    .sum::<f64>()
                    * e.volume
                    / 4.;
                for (a, &i) in e.ids().iter().enumerate() {
                    result[i] += g.gradients[a] * mean;
                }
            }
            result
        };
        let (_, pressure_residual) = pcg(&b, &pdiag, &mut pressure, 100, 1e-5, |p, out| {
            let grad = gradient(p);
            out.fill(0.);
            for (e, g) in self.mesh.elements.iter().zip(&geometries) {
                if e.dimension != Dimension::Volume {
                    continue;
                }
                let div = e
                    .ids()
                    .iter()
                    .enumerate()
                    .map(|(a, &i)| g.gradients[a].dot(grad[i] * inverse[i]))
                    .sum::<f64>()
                    * e.volume
                    / 4.;
                for &i in e.ids() {
                    if !free[i] {
                        out[i] += div;
                    }
                }
            }
            for i in 0..n {
                if free[i] {
                    out[i] = p[i];
                } else {
                    out[i] += p[i] * pdiag[i] * 1e-8;
                }
            }
        });
        if !pressure_residual.is_finite() {
            if std::env::var_os("CORN_DEBUG").is_some() {
                eprintln!("step rejected at {} dt={dt}", line!());
            }
            return false;
        }
        let grad = gradient(&pressure);
        for i in 0..n {
            v[i] -= grad[i] * inverse[i];
        }
        self.spoon.advance(dt);
        for kernel in &mut self.kernels {
            kernel.velocity += self.gravity * dt;
            kernel.position += kernel.velocity * dt;
            kernel.rotation = (glam::DQuat::from_scaled_axis(kernel.angular_velocity * dt)
                * kernel.rotation)
                .normalize();
            pan_contact(&mut kernel.position, &mut kernel.velocity, kernel.radii.z);
            if let Some((normal, depth)) = self.spoon.contact(
                kernel.position,
                kernel.position - kernel.velocity * dt,
                kernel.radii.z,
            ) {
                kernel.position += normal * depth;
                let impulse = normal
                    * ((self.spoon.point_velocity(kernel.position, dt) - kernel.velocity)
                        .dot(normal))
                    .max(0.)
                    * kernel.mass;
                kernel.impulse(kernel.position - normal * kernel.radii.z, impulse);
                self.spoon.reaction -= impulse / dt;
            }
        }
        let mut contact = 0_f64;
        for (i, node) in self.mesh.nodes.iter_mut().enumerate() {
            node.previous = node.position;
            if node.pinned {
                let goal =
                    self.reference[i] + Vec3::X * self.reference[i].x.signum() * self.grip_position;
                node.velocity = (goal - node.position) / dt;
                node.position = goal;
            } else if node.mass > 1e-12 {
                node.velocity = v[i];
                node.position += node.velocity * dt;
                if !self.tensile {
                    contact = contact.max(node_contacts(node, &mut [], &mut self.spoon, dt));
                } else {
                    pan_contact(&mut node.position, &mut node.velocity, 0.00035);
                }
            }
        }
        contact = contact.max(super::self_contact::surfaces(
            &mut self.mesh,
            &self.boundary,
            dt,
        ));
        super::self_contact::filaments_against_kernels(&mut self.mesh, &mut self.kernels);
        self.spoon.velocity = (self.spoon.position - self.spoon.previous) / dt;
        // Correct the free-surface volume drift of the linear pressure projection.
        // This is one global pressure mode, not independent locking tetrahedron constraints.
        for _ in 0..4 {
            // Alternate contact and volume constraints: a volume correction must
            // not silently push the material back through the moving bowl.
            if !self.tensile {
                for node in &mut self.mesh.nodes {
                    if node.pinned || node.mass < 1e-12 {
                        continue;
                    }
                    if let Some((normal, depth)) =
                        self.spoon.contact(node.position, node.previous, 0.00035)
                    {
                        let inverse = 1. / node.mass + 1. / 0.08 + 1. / (2000. * dt * dt);
                        let lambda = depth / inverse;
                        node.position += normal * lambda / node.mass;
                        self.spoon.position -= normal * lambda / 0.08;
                    }
                }
            }
            // An inactive volume band leaves ordinary flow to the nodal pressure solve.
            // Only severely distorted cells activate this anti-collapse barrier.
            for _ in 0..2 {
                for e in &self.mesh.elements {
                    if e.dimension != Dimension::Volume {
                        continue;
                    }
                    // Signed-volume gradients remain defined through a trial
                    // inversion, allowing contact-induced slivers to recover.
                    let p = e.nodes.map(|i| self.mesh.nodes[i].position);
                    let a = p[1] - p[0];
                    let b = p[2] - p[0];
                    let c = p[3] - p[0];
                    let measure = a.dot(b.cross(c)) / 6.;
                    let j = measure / e.volume;
                    let violation = measure - e.volume * j.clamp(0.8, 1.2);
                    if violation.abs() < e.volume * 1e-6 {
                        continue;
                    }
                    let mut gradients = [
                        Vec3::ZERO,
                        b.cross(c) / 6.,
                        c.cross(a) / 6.,
                        a.cross(b) / 6.,
                    ];
                    gradients[0] = -gradients[1] - gradients[2] - gradients[3];
                    let denominator: f64 = gradients
                        .iter()
                        .zip(e.nodes)
                        .map(|(g, i)| g.dot(*g * inverse[i]))
                        .sum();
                    if denominator < 1e-25 {
                        continue;
                    }
                    let lambda = -violation / denominator;
                    for (a, &i) in e.ids().iter().enumerate() {
                        self.mesh.nodes[i].position += gradients[a] * inverse[i] * lambda;
                    }
                }
            }
            let mut grad = vec![Vec3::ZERO; n];
            let mut error = 0.;
            for e in &self.mesh.elements {
                if e.dimension != Dimension::Volume {
                    continue;
                }
                let Some(g) = e.geometry(&self.mesh.nodes) else {
                    if std::env::var_os("CORN_DEBUG").is_some() {
                        eprintln!("trial volume inverted dt={dt}");
                    }
                    return false;
                };
                error += g.measure - e.volume;
                for (a, &i) in e.ids().iter().enumerate() {
                    grad[i] += g.gradients[a] * g.measure;
                }
            }
            let denominator: f64 = grad.iter().zip(&inverse).map(|(g, w)| g.dot(*g * *w)).sum();
            if denominator < 1e-24 {
                break;
            }
            let lambda = -error / denominator;
            for i in 0..n {
                self.mesh.nodes[i].position += grad[i] * inverse[i] * lambda;
            }
        }
        // Use actual displacement (including constraints) to update stress memory.
        let actual: Vec<_> = self
            .mesh
            .nodes
            .iter()
            .map(|n| (n.position - n.previous) / dt)
            .collect();
        if self.tensile {
            let mut internal = force.clone();
            for (((e, g), p), t) in self
                .mesh
                .elements
                .iter()
                .zip(&geometries)
                .zip(&props)
                .zip(&tangent)
            {
                let new_l = e.gradient(*g, &actual);
                let mut stress = (new_l + new_l.transpose()) * p.viscosity
                    + (new_l + new_l.transpose()) * (dt * t);
                if e.dimension == Dimension::Volume {
                    stress += glam::DMat3::IDENTITY
                        * (self.material.bulk_modulus * dt * trace(new_l) * g.measure / e.volume);
                }
                let stress = e.reduce_stress(*g, stress);
                for (a, &i) in e.ids().iter().enumerate() {
                    internal[i] -= stress * g.gradients[a] * e.volume;
                }
            }
            self.diagnostics.grip_force_n = 0.;
            for (i, node) in self.mesh.nodes.iter().enumerate() {
                if node.pinned && self.reference[i].x > 0. {
                    let reaction = (actual[i] - velocity[i]) * node.mass / dt - internal[i]
                        + grad[i] / dt
                        - self.gravity * node.mass;
                    self.diagnostics.grip_force_n += reaction.x;
                }
            }
        }
        for ((e, g), p) in self.mesh.elements.iter_mut().zip(&geometries).zip(&props) {
            let l = e.gradient(*g, &actual);
            if e.dimension != Dimension::Volume && trace(l).abs() * dt > 0.4 {
                if std::env::var_os("CORN_DEBUG").is_some() {
                    eprintln!("step rejected at {} dt={dt}", line!());
                }
                return false;
            }
            let next = if e.dimension == Dimension::Volume {
                let f = glam::DMat3::IDENTITY + l * dt;
                let j = f.determinant();
                if j <= 0. {
                    if std::env::var_os("CORN_DEBUG").is_some() {
                        eprintln!("affine deformation inverted dt={dt}");
                    }
                    return false;
                }
                e.conformation.advanced_deformation(f / j.cbrt(), dt, *p)
            } else {
                e.conformation.advanced(l, dt, *p)
            };
            let Some(next) = next else {
                if std::env::var_os("CORN_DEBUG").is_some() {
                    eprintln!("step rejected at {} dt={dt}", line!());
                }
                return false;
            };
            if e.geometry(&self.mesh.nodes).is_none() {
                if std::env::var_os("CORN_DEBUG").is_some() {
                    eprintln!("step rejected at {} dt={dt}", line!());
                }
                return false;
            }
            e.conformation = next;
        }
        for (i, node) in self.mesh.nodes.iter_mut().enumerate() {
            if !node.pinned {
                node.velocity = actual[i];
            }
        }
        if self.mesh.nodes.iter().any(|n| {
            !n.position.is_finite()
                || !n.velocity.is_finite()
                || (n.mass > 1e-12 && (n.velocity.length() > 5. || n.position.z > 0.35))
        }) {
            if std::env::var_os("CORN_DEBUG").is_some() {
                eprintln!("step rejected at {} dt={dt}", line!());
            }
            return false;
        }
        super::contact::kernel_surface_contacts(
            &mut self.mesh.nodes,
            &self.boundary,
            &mut self.kernels,
        );
        let mut squared = 0.;
        let mut max_error = 0_f64;
        for e in &self.mesh.elements {
            if e.dimension != Dimension::Volume {
                continue;
            }
            let ratio = e.geometry(&self.mesh.nodes).unwrap().measure / e.volume - 1.;
            squared += e.volume * ratio * ratio;
            max_error = max_error.max(ratio.abs());
        }
        self.diagnostics.local_volume_rms = (squared / self.mesh.total_volume()).sqrt();
        self.diagnostics.local_volume_max = max_error;
        self.diagnostics.max_height = self
            .mesh
            .nodes
            .iter()
            .map(|n| n.position.z)
            .fold(0_f64, f64::max);
        let geometric: f64 = self
            .mesh
            .elements
            .iter()
            .map(|e| {
                if e.dimension == Dimension::Volume {
                    e.geometry(&self.mesh.nodes).unwrap().measure
                } else {
                    e.volume
                }
            })
            .sum();
        self.diagnostics.volume_error = geometric / self.mesh.total_volume() - 1.;
        self.diagnostics.pressure_residual = pressure_residual;
        self.diagnostics.viscosity_residual = viscosity_residual;
        self.diagnostics.max_contact = contact;
        self.diagnostics.max_stress = max_stress;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unforced_stretched_sheet_relaxes_without_an_energy_burst() {
        use super::super::{
            material::Conformation,
            mesh::{Element, Node},
        };
        let mut sim = Simulation::new(0.025, 0, false);
        sim.mesh = Mesh::default();
        sim.boundary.clear();
        sim.gravity = Vec3::ZERO;
        sim.thermal.hold = true;
        sim.spoon.position = Vec3::Z * 0.3;
        sim.spoon.target = sim.spoon.position;
        for offset in [Vec3::ZERO, Vec3::X * 0.01, Vec3::Y * 0.01] {
            let position = offset + Vec3::Z * 0.04;
            sim.mesh.nodes.push(Node {
                position,
                previous: position,
                velocity: Vec3::ZERO,
                mass: 0.,
                temperature: 70.,
                pinned: false,
            });
        }
        sim.mesh.elements.push(Element {
            nodes: [0, 1, 2, 2],
            dimension: Dimension::Sheet,
            volume: 1e-8,
            conformation: Conformation {
                log_a: [glam::DMat3::from_diagonal(Vec3::new(1., -0.5, -0.5));
                    crate::continuum::material::MODE_COUNT],
            },
        });
        sim.mesh.rebuild_mass(sim.material.density);
        let energy = |s: &Simulation| {
            s.mesh.kinetic_energy()
                + s.mesh
                    .elements
                    .iter()
                    .map(|e| {
                        e.volume
                            * e.conformation
                                .energy(s.material.at(e.temperature(&s.mesh.nodes)))
                                .unwrap()
                            + if e.dimension == Dimension::Sheet {
                                2. * s.material.surface_tension
                                    * e.geometry(&s.mesh.nodes).unwrap().measure
                            } else {
                                0.
                            }
                    })
                    .sum::<f64>()
        };
        let initial = energy(&sim);
        for _ in 0..100 {
            sim.advance(1. / 240.).unwrap();
            assert!(
                energy(&sim) <= initial * 1.05,
                "unforced material gained energy"
            );
        }
        assert!(energy(&sim) < initial);
    }
    #[test]
    fn internal_forces_preserve_free_translation_momentum() {
        let mut sim = Simulation::new(0.025, 0, false);
        sim.gravity = Vec3::ZERO;
        sim.thermal.hold = true;
        sim.spoon.position = Vec3::new(0., 0., 0.25);
        sim.spoon.previous = sim.spoon.position;
        sim.spoon.target = sim.spoon.position;
        for n in &mut sim.mesh.nodes {
            n.position.z += 0.08;
            n.previous = n.position;
            n.velocity = Vec3::new(0.003, 0.002, 0.001);
        }
        let initial = sim.mesh.momentum();
        let volume = sim.mesh.total_volume();
        for _ in 0..30 {
            sim.advance(1. / 120.).unwrap();
        }
        assert!((sim.mesh.momentum() - initial).length() < initial.length() * 1e-4 + 1e-10);
        assert!((sim.mesh.total_volume() - volume).abs() < 1e-14);
        assert!(sim.diagnostics.volume_error.abs() < 0.01);
    }
    #[test]
    fn invalid_input_keeps_the_complete_state() {
        let mut sim = Simulation::new(0.025, 0, false);
        let initial = sim.mesh.nodes[0].position;
        sim.thermal.speed = f64::NAN;
        assert!(sim.advance(1. / 120.).is_err());
        assert_eq!(sim.mesh.nodes[0].position, initial);
        assert_eq!(sim.diagnostics.time, 0.);
    }
}
