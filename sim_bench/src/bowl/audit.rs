use sim_core::bowl::{LIP_REACH, LIP_WIDTH, Particle, Pose, SKILLET_RIM};
// Distance to the finite spoon shell and handle, in the spoon frame.
// Use the vertical residual as a scalar unknown for the unconstrained
// closest point. If outside the ellipse, minimize along its rim instead.
fn tool_distance(a: glam::Vec3) -> f32 {
    use glam::{vec2, vec3};
    let b = a - vec3(0., -0.026, 0.010);
    let shaft = vec3(0., -0.088, 0.064);
    let grip =
        (b - shaft * (b.dot(shaft) / shaft.length_squared()).clamp(0., 1.)).length() - 0.0024;
    if a.x.abs() > 0.026 || a.y.abs() > 0.034 || a.z.abs() > 0.018 {
        return grip;
    }
    let size = vec2(0.018, 0.026);
    let curvature = 0.02 / (size * size);
    let mut h = 0.;
    for _ in 0..7 {
        let inv = (1. - curvature * h).recip();
        let x = a.truncate() * inv;
        let y = (x / size).length_squared() * 0.01;
        let slope = curvature * x;
        h = (h + (a.z - h - y) / (1. + (slope * slope).dot(inv))).clamp(-0.02, 0.009);
    }
    let x = a.truncate() / (1. - curvature * h);
    let d = if (x / size).length_squared() <= 1. {
        a.distance(x.extend((x / size).length_squared() * 0.01))
    } else {
        let mut t = (a.y / size.y).atan2(a.x / size.x);
        for _ in 0..5 {
            let (s, c) = t.sin_cos();
            let r = size * vec2(c, s);
            let v = size * vec2(-s, c);
            let delta = r - a.truncate();
            t -= delta.dot(v) / (v.length_squared() - delta.dot(r)).max(0.0001);
        }
        a.distance((size * vec2(t.cos(), t.sin())).extend(0.010))
    };
    grip.min(d - 0.00065)
}

/// Carrying requires contact with the upper surface or with food already
/// connected to it. Restrict the graph to the spoon so a hanging thread or
/// the bed under a low spoon cannot count as a supporting path.
pub(super) fn supported(p: &[Particle], cheese: usize, pose: Pose, spacing: f32) -> Vec<bool> {
    let mut result = vec![false; (p.len() - cheese) / 2];
    let mut loose = Vec::new();
    let mut stack = Vec::new();
    let tolerance = 0.1 * spacing;
    for (i, f) in p.iter().enumerate() {
        let center = if i < cheese {
            f.pos()
        } else {
            (f.pos() + p[cheese + ((i - cheese) ^ 1)].pos()) * 0.5
        };
        if !pose.inside(center) {
            continue;
        }
        let local = pose.local(f.pos());
        if local.z >= 0. && tool_distance(local) <= f.position[3] + tolerance {
            stack.push(i);
        } else {
            loose.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        if i >= cheese {
            result[(i - cheese) / 2] = true;
        }
        loose.retain(|&j| {
            let reach = p[i].position[3] + p[j].position[3] + tolerance;
            if p[i].pos().distance_squared(p[j].pos()) <= reach * reach {
                stack.push(j);
                false
            } else {
                true
            }
        });
    }
    result
}

// Distance to the skillet mid-surface in a radial cross section. Both
// flat base and quarter-circle meet a 4 mm thick wall with a round rim.
fn skillet_distance(x: glam::Vec3) -> f32 {
    let r = x.truncate().length();
    let d = if r < 0.053 {
        (x.z + 0.002).abs()
    } else if x.z <= 0.017 {
        ((r - 0.053).hypot(x.z - 0.017) - 0.019).abs()
    } else {
        let lip = LIP_REACH * (1. - (x.x / (r * LIP_WIDTH)).powi(2)).max(0.).powi(3);
        let cap = SKILLET_RIM - 0.002;
        if x.z >= cap {
            (r - r.clamp(0.072, 0.072 + lip)).hypot(x.z - cap)
        } else if r > 0.072 {
            let t = ((x.z - 0.016) / (cap - 0.016)).clamp(0., 1.);
            r - 0.072 - lip * t * t * (3. - 2. * t)
        } else {
            0.072 - r
        }
    };
    d - 0.002
}

/// Rebuild bins from final positions independently of the GPU spatial index.
/// Keep overlapping pairs only, excluding a kernel's two internal proxies.
#[derive(Default)]
pub(super) struct Residuals {
    pub spoon: f32,
    pub spoon_max: f32,
    pub skillet: f32,
    pub skillet_max: f32,
    pub p99: f32,
    pub max: f32,
    pub corn: f32,
    pub mixed: f32,
    pub compression: f32,
    pub peak: f32,
}
fn percentile(v: &mut [f32], pct: usize) -> f32 {
    if v.is_empty() {
        return 0.;
    }
    *v.select_nth_unstable_by(v.len() * pct / 100, f32::total_cmp)
        .1
}
impl Residuals {
    pub fn sample(&mut self, p: &[Particle], cheese: usize, h: f32, pose: Pose) {
        let mut tool = vec![];
        let mut wall = vec![];
        let mut mixed = vec![];
        let mut solid = vec![];
        let mut rho: Vec<_> = p[..cheese].iter().map(|f| f.previous[3]).collect();
        // A 9 mm cell covers even a kernel's density support at maximum
        // spacing (3.55 + 1.5 * 3.5 mm). Clamp into the interior to leave a
        // one-cell sentinel border. Always check distance in world space.
        let mut head = vec![usize::MAX; 32 * 32 * 28];
        let mut next = vec![usize::MAX; p.len()];
        let weight = |q2: f32| (1. - q2).max(0.).powi(3);
        for (i, f) in p.iter().enumerate() {
            let gap = f.position[3] - tool_distance(pose.local(f.pos()));
            if gap > 0. {
                tool.push(gap);
                self.spoon_max = self.spoon_max.max(gap);
            }
            let gap = f.position[3] - skillet_distance(f.pos());
            if gap > 0. {
                wall.push(gap);
                self.skillet_max = self.skillet_max.max(gap);
            }
            let [x, y, z] = ((f.pos() / 0.009).floor().as_ivec3() + glam::ivec3(16, 16, 3))
                .clamp(glam::IVec3::ONE, glam::ivec3(30, 30, 26))
                .as_uvec3()
                .to_array();
            let bin = (x + 32 * (y + 32 * z)) as usize;
            for dz in [0, 32 * 32, 2 * 32 * 32] {
                for dy in [0, 32, 64] {
                    for dx in 0..3 {
                        let mut j = head[bin - (1 + 32 + 32 * 32) + dx + dy + dz];
                        while j != usize::MAX {
                            let g = &p[j];
                            let d2 = f.pos().distance_squared(g.pos());
                            if d2 < 0.009f32.powi(2) {
                                if i < cheese {
                                    let w = weight(d2 / (4. * h * h));
                                    rho[i] += g.previous[3] * w;
                                    rho[j] += f.previous[3] * w;
                                } else if j < cheese {
                                    let d = d2.sqrt();
                                    rho[j] += 1.05
                                        * weight(((d - f.position[3]).max(0.) / (1.5 * h)).powi(2));
                                    let gap = f.position[3] + g.position[3] - d;
                                    if gap > 0. {
                                        mixed.push(gap);
                                    }
                                } else if (i - cheese) / 2 != (j - cheese) / 2 {
                                    let gap = f.position[3] + g.position[3] - d2.sqrt();
                                    if gap > 0. {
                                        solid.push(gap);
                                    }
                                }
                            }
                            j = next[j];
                        }
                    }
                }
            }
            next[i] = head[bin];
            head[bin] = i;
        }
        self.spoon = self.spoon.max(percentile(&mut tool, 99));
        self.skillet = self.skillet.max(percentile(&mut wall, 99));
        self.corn = self.corn.max(percentile(&mut solid, 99));
        self.mixed = self.mixed.max(percentile(&mut mixed, 99));
        mixed.extend(solid);
        self.max = mixed.iter().copied().fold(self.max, f32::max);
        self.p99 = self.p99.max(percentile(&mut mixed, 99));
        rho.retain(|r| *r >= 4.);
        self.compression = self.compression.max(percentile(&mut rho, 95) / 5.1 - 1.);
        self.peak = rho
            .into_iter()
            .map(|r| r / 5.1 - 1.)
            .fold(self.peak, f32::max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn particle(x_mm: f32, r_mm: f32) -> Particle {
        Particle {
            position: [x_mm * 0.001, 0., 0., r_mm * 0.001],
            previous: [0., 0., 0., 1.],
            velocity: [0.; 4],
            wet: [0.; 4],
        }
    }
    #[test]
    fn audit_distinguishes_external_contacts_across_bins() {
        // First kernel straddles zero. Its own 4 mm overlap must be ignored.
        let p = [
            particle(-5.8, 1.35),
            particle(-1.5, 3.55),
            particle(1.6, 3.55),
            particle(8.5, 3.55),
            particle(11.6, 3.55),
        ];
        let mut r = Residuals::default();
        r.sample(&p, 1, 0.003, Pose::default());
        assert!((r.mixed - 0.0006).abs() < 1e-8);
        assert!((r.corn - 0.0002).abs() < 1e-8);
        assert_eq!(r.max, r.mixed);
        assert_eq!(r.p99, r.mixed);
    }
    #[test]
    fn audit_respects_strand_debits_in_dense_cheese() {
        let mut p = [particle(0., 1.35); 6];
        p[0].previous[3] = 0.7;
        let mut r = Residuals::default();
        r.sample(&p, 6, 0.003, Pose::default());
        assert!((r.compression - (5.7 / 5.1 - 1.)).abs() < 1e-6);
        assert_eq!(r.peak, r.compression);
        assert_eq!(r.p99, 0.);
    }

    #[test]
    fn finite_spoon_and_skillet_distances() {
        use glam::vec3;
        for (x, expected) in [
            (vec3(0., 0., 0.003), 0.00235),
            (vec3(0., 0.029, 0.01), 0.00235),
            (vec3(0., -0.114, 0.074), -0.0024),
        ] {
            assert!((tool_distance(x) - expected).abs() < 1e-7);
        }
        for x in [
            vec3(0., 0., 0.002),
            vec3(0.068, 0., 0.017),
            vec3(0.072, 0., SKILLET_RIM + 0.002),
            vec3(0., -0.076, SKILLET_RIM + 0.002),
        ] {
            assert!((skillet_distance(x) - 0.002).abs() < 1e-7);
        }
    }

    #[test]
    fn airborne_kernels_need_a_contact_path() {
        let pose = Pose::default();
        let mut p = vec![];
        for z in [0.0043, 0.0114] {
            for x in [-0.00155, 0.00155] {
                let mut f = particle(0., 3.55);
                f.position = (pose.center + pose.rotation() * glam::vec3(x, 0., z))
                    .extend(0.00355)
                    .to_array();
                p.push(f);
            }
        }
        assert_eq!(supported(&p, 0, pose, 0.003), [true, true]);
        assert_eq!(supported(&p[2..], 0, pose, 0.003), [false]);
    }
}
