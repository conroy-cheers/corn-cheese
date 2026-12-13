use super::mesh::Node;
use glam::{DMat3 as Mat3, DQuat as Quat, DVec3 as Vec3};

#[derive(Clone, Debug)]
pub struct Kernel {
    pub position: Vec3,
    pub rotation: Quat,
    pub velocity: Vec3,
    pub angular_velocity: Vec3,
    pub radii: Vec3,
    pub mass: f64,
    pub temperature: f64,
}
impl Kernel {
    pub fn new(position: Vec3, angle: f64) -> Self {
        Self {
            position,
            rotation: Quat::from_rotation_z(angle),
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            radii: Vec3::new(0.005, 0.0038, 0.0035),
            mass: 0.00032,
            temperature: 70.,
        }
    }
    pub fn inverse_inertia(&self) -> Mat3 {
        let r = self.radii * self.radii;
        let diagonal = Vec3::new(r.y + r.z, r.x + r.z, r.x + r.y) * self.mass / 5.;
        let q = Mat3::from_quat(self.rotation);
        q * Mat3::from_diagonal(diagonal.recip()) * q.transpose()
    }
    pub fn impulse(&mut self, point: Vec3, j: Vec3) {
        self.velocity += j / self.mass;
        self.angular_velocity += self.inverse_inertia() * (point - self.position).cross(j);
    }
    pub fn surface(&self, p: Vec3) -> (f64, Vec3) {
        let local = self.rotation.conjugate() * (p - self.position);
        let q = local / self.radii;
        let length = q.length();
        let n = (local / (self.radii * self.radii)).normalize_or_zero();
        let n = if n.length_squared() < 0.5 { Vec3::Z } else { n };
        // Implicit ellipsoid distance linearized along its normal, exact on the surface.
        ((length - 1.) / (n / self.radii).length(), self.rotation * n)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Spoon {
    pub target: Vec3,
    pub position: Vec3,
    pub previous: Vec3,
    pub velocity: Vec3,
    pub tilt: f64,
    pub previous_tilt: f64,
    pub target_tilt: f64,
    pub reaction: Vec3,
    pub temperature: f64,
}
impl Default for Spoon {
    fn default() -> Self {
        let position = Vec3::new(0.06, 0., 0.025);
        Self {
            target: position,
            position,
            previous: position,
            velocity: Vec3::ZERO,
            tilt: 0.,
            previous_tilt: 0.,
            target_tilt: 0.,
            reaction: Vec3::ZERO,
            temperature: 22.,
        }
    }
}
impl Spoon {
    pub const WIDTH: f64 = 0.018;
    pub const LENGTH: f64 = 0.027;
    pub const DEPTH: f64 = 0.010;
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_x(self.tilt)
    }
    pub fn bowl_point(&self, r: f64, angle: f64) -> Vec3 {
        self.position
            + self.rotation()
                * Vec3::new(
                    Self::WIDTH * r * angle.cos(),
                    Self::LENGTH * r * angle.sin(),
                    Self::DEPTH * r * r,
                )
    }
    pub fn advance(&mut self, dt: f64) {
        self.previous = self.position;
        self.previous_tilt = self.tilt;
        let acceleration =
            (self.target - self.position) * 1200. - self.velocity * 70. + self.reaction / 0.08;
        // The hand supplies a bounded motor force; food reaction still deflects the tool.
        self.velocity += (acceleration.clamp_length_max(30.)) * dt;
        self.velocity = self.velocity.clamp_length_max(0.25);
        self.position += self.velocity * dt;
        let y = (-self.tilt.sin() * Self::LENGTH.powi(2) / (2. * self.tilt.cos() * Self::DEPTH))
            .clamp(-Self::LENGTH, Self::LENGTH);
        let low = self.tilt.sin() * y + self.tilt.cos() * Self::DEPTH * (y / Self::LENGTH).powi(2);
        self.position.z = self.position.z.max(0.0006 - low);
        let r = self.position.truncate().length();
        if r > 0.088 {
            self.position.x *= 0.088 / r;
            self.position.y *= 0.088 / r;
        }
        self.velocity = (self.position - self.previous) / dt;
        self.tilt += (self.target_tilt - self.tilt).clamp(-1.5 * dt, 1.5 * dt);
        self.reaction = Vec3::ZERO;
    }
    pub fn point_velocity(&self, point: Vec3, dt: f64) -> Vec3 {
        self.velocity
            + (Vec3::X * ((self.tilt - self.previous_tilt) / dt)).cross(point - self.position)
    }
    pub fn wetting_surface(&self, point: Vec3) -> Option<(f64, Vec3)> {
        let p = self.rotation().conjugate() * (point - self.position);
        let r2 = (p.x / Self::WIDTH).powi(2) + (p.y / Self::LENGTH).powi(2);
        if r2 > 1. {
            return None;
        }
        let normal = Vec3::new(
            -2. * Self::DEPTH * p.x / Self::WIDTH.powi(2),
            -2. * Self::DEPTH * p.y / Self::LENGTH.powi(2),
            1.,
        )
        .normalize();
        let signed = (p.z - Self::DEPTH * r2) * normal.z;
        Some((signed.abs(), self.rotation() * normal * signed.signum()))
    }
    pub fn contact(&self, point: Vec3, previous: Vec3, radius: f64) -> Option<(Vec3, f64)> {
        let q = self.rotation().conjugate();
        let p = q * (point - self.position);
        let old =
            Quat::from_rotation_x(self.previous_tilt).conjugate() * (previous - self.previous);
        let r2 = (p.x / Self::WIDTH).powi(2) + (p.y / Self::LENGTH).powi(2);
        if r2 > 1.12 {
            return None;
        }
        let height = Self::DEPTH * r2;
        let normal = Vec3::new(
            -2. * Self::DEPTH * p.x / Self::WIDTH.powi(2),
            -2. * Self::DEPTH * p.y / Self::LENGTH.powi(2),
            1.,
        )
        .normalize();
        let distance = (p.z - height) * normal.z;
        let old_r2 = (old.x / Self::WIDTH).powi(2) + (old.y / Self::LENGTH).powi(2);
        let old_h = Self::DEPTH * old_r2;
        // Outside the rim there is no bowl. Extrapolating the paraboloid there
        // incorrectly assigns food entering over the lip to the underside.
        let above = if old_r2 > 1.12 {
            distance >= 0.
        } else {
            old.z >= old_h
        };
        let side = if above { 1. } else { -1. };
        let gap = side * distance - radius - 0.0004;
        // Swept crossing is handled even when the endpoint is already past the bowl.
        if gap < 0. {
            Some((self.rotation() * normal * side, -gap))
        } else {
            None
        }
    }
}
/// Floor and pan wall constraints; no frame-dependent velocity clipping.
pub fn pan_contact(position: &mut Vec3, velocity: &mut Vec3, radius: f64) {
    if position.z < radius {
        position.z = radius;
        velocity.z = velocity.z.max(0.);
    }
    let r = position.truncate().length();
    let limit = 0.12 - radius;
    if r > limit {
        let n = Vec3::new(position.x / r, position.y / r, 0.);
        *position -= n * (r - limit);
        *velocity -= n * velocity.dot(n).max(0.);
    }
}
pub fn node_contacts(node: &mut Node, kernels: &mut [Kernel], spoon: &mut Spoon, dt: f64) -> f64 {
    if node.pinned || node.mass < 1e-12 {
        return 0.;
    }
    let mut residual: f64 = 0.;
    pan_contact(&mut node.position, &mut node.velocity, 0.00035);
    if let Some((normal, depth)) = spoon.contact(node.position, node.previous, 0.00035) {
        residual = residual.max(depth);
        let tool_mass = 0.08;
        let fraction = tool_mass / (tool_mass + node.mass);
        // Finite contact compliance makes the impulse vanish with dt. A hard
        // position jump here otherwise defeats adaptive stepping at a thin neck.
        let inverse = 1. / node.mass + 1. / tool_mass + 1. / (2000. * dt * dt);
        let lambda = depth / inverse;
        node.position += normal * lambda / node.mass;
        spoon.position -= normal * lambda / tool_mass;
        let relative = node.velocity - spoon.point_velocity(node.position, dt);
        let vn = relative.dot(normal);
        let dv = normal * (-vn).max(0.) - (relative - normal * vn) * 0.25;
        node.velocity += dv * fraction;
        spoon.velocity -= dv * (1. - fraction);
        spoon.reaction -= dv * node.mass * fraction / dt;
    }
    for kernel in kernels {
        if node.position.distance_squared(kernel.position) > 0.00008 {
            continue;
        }
        let (distance, normal) = kernel.surface(node.position);
        if distance >= 0.00035 {
            continue;
        }
        let depth = 0.00035 - distance;
        residual = residual.max(depth);
        let arm = node.position - kernel.position;
        let relative = node.velocity - kernel.velocity - kernel.angular_velocity.cross(arm);
        let inv = 1. / node.mass
            + 1. / kernel.mass
            + arm
                .cross(normal)
                .dot(kernel.inverse_inertia() * arm.cross(normal));
        let impulse = normal * ((-relative.dot(normal)).max(0.) / inv);
        node.velocity += impulse / node.mass;
        kernel.impulse(node.position, -impulse);
        let fraction = kernel.mass / (node.mass + kernel.mass);
        node.position += normal * depth * fraction;
        kernel.position -= normal * depth * (1. - fraction);
    }
    residual
}

/// Closest point and barycentric weights on a triangle (including its edges and vertices).
pub fn closest_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0. && d2 <= 0. {
        return (a, [1., 0., 0.]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0. && d4 <= d3 {
        return (b, [0., 1., 0.]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0. && d1 >= 0. && d3 <= 0. {
        let t = d1 / (d1 - d3);
        return (a + ab * t, [1. - t, t, 0.]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0. && d5 <= d6 {
        return (c, [0., 0., 1.]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. {
        let t = d2 / (d2 - d6);
        return (a + ac * t, [1. - t, 0., t]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && d4 - d3 >= 0. && d5 - d6 >= 0. {
        let t = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * t, [0., 1. - t, t]);
    }
    let sum = va + vb + vc;
    if sum.abs() < 1e-30 {
        return (a, [1., 0., 0.]);
    }
    let v = vb / sum;
    let w = vc / sum;
    (a + ab * v + ac * w, [1. - v - w, v, w])
}
pub fn kernel_surface_contacts(nodes: &mut [Node], faces: &[[usize; 3]], kernels: &mut [Kernel]) {
    for kernel in kernels.iter_mut() {
        // Choose the closest point over the entire surface. Applying every triangle's
        // edge contact separately artificially ejects a kernel sideways from a flat slab.
        let mut best = None;
        let mut best_depth = 0.;
        for face in faces {
            let p = face.map(|i| nodes[i].position);
            let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let side = (kernel.position - p[0]).dot(normal);
            if !(-0.001..0.007).contains(&side) {
                continue;
            }
            let (point, weights) = closest_triangle(kernel.position, p[0], p[1], p[2]);
            let offset = kernel.position - point;
            let distance = offset.length();
            if distance > 0.007 {
                continue;
            }
            let n = if distance > 1e-10 {
                offset / distance
            } else {
                normal
            };
            let radius = (kernel.radii * (kernel.rotation.conjugate() * n)).length();
            let depth = radius - distance;
            if depth > best_depth {
                best_depth = depth;
                best = Some((*face, point, weights, n));
            }
        }
        if let Some((face, point, weights, n)) = best {
            let surface_velocity: Vec3 = face
                .iter()
                .zip(weights)
                .map(|(&i, w)| nodes[i].velocity * w)
                .sum();
            let arm = point - kernel.position;
            let inverse = 1. / kernel.mass
                + arm.cross(n).dot(kernel.inverse_inertia() * arm.cross(n))
                + face
                    .iter()
                    .zip(weights)
                    .map(|(&i, w)| {
                        if nodes[i].pinned {
                            0.
                        } else {
                            w * w / nodes[i].mass.max(1e-12)
                        }
                    })
                    .sum::<f64>();
            let relative = kernel.velocity + kernel.angular_velocity.cross(arm) - surface_velocity;
            let j = n * ((-relative.dot(n)).max(0.) / inverse);
            kernel.impulse(point, j);
            for (&i, w) in face.iter().zip(weights) {
                if !nodes[i].pinned && nodes[i].mass > 1e-12 {
                    nodes[i].velocity -= j * w / nodes[i].mass;
                }
            }
            kernel.position += n * best_depth;
        }
    }
    // Convex ellipsoid support along the separating center direction; angular impulses retained.
    for i in 0..kernels.len() {
        for j in i + 1..kernels.len() {
            let (left, right) = kernels.split_at_mut(j);
            let a = &mut left[i];
            let b = &mut right[0];
            let offset = b.position - a.position;
            let distance = offset.length();
            if !(1e-10..=0.011).contains(&distance) {
                continue;
            }
            let n = offset / distance;
            let ra = (a.radii * (a.rotation.conjugate() * n)).length();
            let rb = (b.radii * (b.rotation.conjugate() * n)).length();
            if distance >= ra + rb {
                continue;
            }
            let depth = ra + rb - distance;
            let point = (a.position + n * ra + b.position - n * rb) * 0.5;
            let va = a.velocity + a.angular_velocity.cross(point - a.position);
            let vb = b.velocity + b.angular_velocity.cross(point - b.position);
            let aa = (point - a.position).cross(n);
            let ab = (point - b.position).cross(n);
            let inv = 1. / a.mass
                + 1. / b.mass
                + aa.dot(a.inverse_inertia() * aa)
                + ab.dot(b.inverse_inertia() * ab);
            let impulse = n * ((va - vb).dot(n).max(0.) / inv);
            a.impulse(point, -impulse);
            b.impulse(point, impulse);
            a.position -= n * depth * b.mass / (a.mass + b.mass);
            b.position += n * depth * a.mass / (a.mass + b.mass);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotating_bowl_preserves_the_previous_contact_side() {
        let mut spoon = Spoon::default();
        let p = spoon.bowl_point(0.5, std::f64::consts::FRAC_PI_2) + Vec3::Z * 0.001;
        spoon.previous_tilt = 0.;
        spoon.tilt = 0.6;
        let (normal, depth) = spoon.contact(p, p, 0.00035).unwrap();
        assert!(normal.z > 0. && depth > 0.001);
        assert!(spoon.point_velocity(p, 0.1).length() > 0.01);
    }
}
