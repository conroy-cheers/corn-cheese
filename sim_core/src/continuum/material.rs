//! SI units. The preset is a phenomenological mozzarella approximation, not fitted data.
use glam::DMat3 as Mat3;

/// Fixed capacity keeps material state allocation-free and mode identity stable through remeshing.
pub const MODE_COUNT: usize = 4;

#[derive(Clone, Copy, Debug)]
pub struct Mode {
    pub modulus: f64,
    pub relaxation: f64,
    pub extensibility: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Properties {
    pub viscosity: f64,
    pub modes: [Mode; MODE_COUNT],
}
impl Properties {
    /// Small-strain relaxation modulus in Pa for t >= 0; excludes the solvent impulse.
    pub fn relaxation_modulus(&self, time: f64) -> f64 {
        self.modes
            .iter()
            .map(|m| m.modulus * (-time / m.relaxation).exp())
            .sum()
    }

    /// Linear storage and loss moduli (Pa), at angular frequency in rad/s.
    /// Shared by nonlinear families with this same infinitesimal Maxwell spectrum.
    pub fn dynamic_moduli(&self, omega: f64) -> (f64, f64) {
        self.modes
            .iter()
            .fold((0., self.viscosity * omega), |(gp, gpp), m| {
                let x = omega * m.relaxation;
                let storage = if x > 1. {
                    1. / (1. + (1. / x).powi(2))
                } else {
                    x * x / (1. + x * x)
                };
                let loss = if x > 1. {
                    (1. / x) / (1. + (1. / x).powi(2))
                } else {
                    x / (1. + x * x)
                };
                (gp + m.modulus * storage, gpp + m.modulus * loss)
            })
    }

    pub fn zero_shear_viscosity(&self) -> f64 {
        self.viscosity
            + self
                .modes
                .iter()
                .map(|m| m.modulus * m.relaxation)
                .sum::<f64>()
    }
}

#[derive(Clone, Debug)]
pub struct MozzarellaMaterial {
    pub density: f64,
    /// Finite bulk stabilization for volume modes unresolved by nodal pressure.
    pub bulk_modulus: f64,
    pub heat_capacity: f64,
    pub conductivity: f64,
    pub surface_tension: f64,
    /// Regularized interface energy and tangential traction coefficient (SI units).
    pub work_of_adhesion: f64,
    pub boundary_slip: f64,
    pub modes: [Mode; MODE_COUNT],
    pub viscosity: f64,
    /// (temperature C, viscosity factor, relaxation factor, modulus factor).
    pub temperature_table: Vec<[f64; 4]>,
}
impl Default for MozzarellaMaterial {
    fn default() -> Self {
        Self {
            density: 1050.,
            bulk_modulus: 20000.,
            heat_capacity: 3200.,
            conductivity: 0.4,
            surface_tension: 0.035,
            work_of_adhesion: 0.02,
            boundary_slip: 2000.,
            // A bounded positive Prony spectrum, not a fitted mozzarella law.
            // Preserve the previous sum(G)=1000 Pa and sum(G*tau)=656 Pa s
            // while spreading memory over more than two decades.
            modes: [
                Mode {
                    modulus: 400.,
                    relaxation: 0.02,
                    extensibility: 100.,
                },
                Mode {
                    modulus: 300.,
                    relaxation: 0.1,
                    extensibility: 100.,
                },
                Mode {
                    modulus: 200.,
                    relaxation: 0.5,
                    extensibility: 100.,
                },
                Mode {
                    modulus: 100.,
                    relaxation: 5.18,
                    extensibility: 100.,
                },
            ],
            viscosity: 20.,
            temperature_table: vec![
                [20., 100., 100., 3.],
                [40., 20., 30., 2.],
                [55., 4., 5., 1.4],
                [70., 1., 1., 1.],
                [85., 0.4, 0.4, 0.7],
            ],
        }
    }
}
impl MozzarellaMaterial {
    pub fn validate(&self) -> bool {
        [
            self.density,
            self.bulk_modulus,
            self.heat_capacity,
            self.conductivity,
            self.viscosity,
            self.surface_tension,
        ]
        .iter()
        .all(|v| v.is_finite() && *v > 0.)
            && self.work_of_adhesion.is_finite()
            && self.work_of_adhesion >= 0.
            && self.boundary_slip.is_finite()
            && self.boundary_slip >= 0.
            && self.modes.iter().all(|m| {
                m.modulus > 0.
                    && m.modulus.is_finite()
                    && m.relaxation > 0.
                    && m.relaxation.is_finite()
                    && m.extensibility > 3.
                    && m.extensibility.is_finite()
            })
            && !self.temperature_table.is_empty()
            && self
                .temperature_table
                .iter()
                .all(|v| v.iter().all(|x| x.is_finite()) && v[1..].iter().all(|x| *x > 0.))
            && self.temperature_table.windows(2).all(|w| w[0][0] < w[1][0])
    }
    pub fn at(&self, temperature: f64) -> Properties {
        let table = &self.temperature_table;
        let mut factors = table[0];
        if temperature >= table.last().unwrap()[0] {
            factors = *table.last().unwrap();
        } else {
            for w in table.windows(2) {
                if temperature >= w[0][0] && temperature <= w[1][0] {
                    let t = (temperature - w[0][0]) / (w[1][0] - w[0][0]);
                    let t = t * t * (3. - 2. * t);
                    for (j, f) in factors.iter_mut().enumerate().skip(1) {
                        *f = (w[0][j].ln() * (1. - t) + w[1][j].ln() * t).exp();
                    }
                    break;
                }
            }
        }
        Properties {
            viscosity: self.viscosity * factors[1],
            modes: self.modes.map(|m| Mode {
                modulus: m.modulus * factors[3],
                relaxation: m.relaxation * factors[2],
                ..m
            }),
        }
    }
}

pub fn trace(a: Mat3) -> f64 {
    a.x_axis.x + a.y_axis.y + a.z_axis.z
}
fn sym(a: Mat3) -> Mat3 {
    (a + a.transpose()) * 0.5
}

/// Jacobi eigensystem of a symmetric 3x3 matrix. Columns are eigenvectors.
pub fn eigen(a: Mat3) -> ([f64; 3], Mat3) {
    let mut a = sym(a).to_cols_array_2d();
    let mut v = Mat3::IDENTITY.to_cols_array_2d();
    for _ in 0..24 {
        let mut p = 0;
        let mut q = 1;
        for (i, j) in [(0, 2), (1, 2)] {
            if a[i][j].abs() > a[p][q].abs() {
                p = i;
                q = j;
            }
        }
        if a[p][q].abs() < 1e-14 * (1. + a[p][p].abs() + a[q][q].abs()) {
            break;
        }
        let theta = 0.5 * (2. * a[p][q]).atan2(a[q][q] - a[p][p]);
        let (s, c) = theta.sin_cos();
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        a[p][p] = c * c * app - 2. * s * c * apq + s * s * aqq;
        a[q][q] = s * s * app + 2. * s * c * apq + c * c * aqq;
        a[p][q] = 0.;
        a[q][p] = 0.;
        for k in 0..3 {
            if k != p && k != q {
                let kp = a[k][p];
                let kq = a[k][q];
                a[k][p] = c * kp - s * kq;
                a[p][k] = a[k][p];
                a[k][q] = s * kp + c * kq;
                a[q][k] = a[k][q];
            }
            let vp = v[p][k];
            let vq = v[q][k];
            v[p][k] = c * vp - s * vq;
            v[q][k] = s * vp + c * vq;
        }
    }
    ([a[0][0], a[1][1], a[2][2]], Mat3::from_cols_array_2d(&v))
}
fn spectral(a: Mat3, f: impl Fn(f64) -> f64) -> Option<Mat3> {
    let (l, v) = eigen(a);
    let l = l.map(f);
    if l.iter().any(|x| !x.is_finite()) {
        return None;
    }
    Some(sym(v
        * Mat3::from_diagonal(glam::DVec3::from_array(l))
        * v.transpose()))
}
pub fn exp_symmetric(a: Mat3) -> Option<Mat3> {
    spectral(a, f64::exp)
}
pub fn log_symmetric(a: Mat3) -> Option<Mat3> {
    spectral(a, f64::ln)
}

/// Scaling and squaring also handles the antisymmetric (rotation) part of L.
fn exp_general(a: Mat3) -> Option<Mat3> {
    let norm = a.to_cols_array().iter().fold(0_f64, |m, x| m.max(x.abs()));
    if !norm.is_finite() {
        return None;
    }
    let squarings = (norm / 0.25).max(1.).log2().ceil() as u32;
    if squarings > 20 {
        return None;
    }
    let a = a / (2_f64.powi(squarings as i32));
    let mut result = Mat3::IDENTITY;
    let mut term = Mat3::IDENTITY;
    for k in 1..=16 {
        term = term * a / (k as f64);
        result += term;
    }
    for _ in 0..squarings {
        result = result * result;
    }
    Some(result)
}

#[derive(Clone, Copy, Debug)]
pub struct Conformation {
    /// log(A) in world coordinates. Stress survives mesh changes and temperature changes.
    pub log_a: [Mat3; MODE_COUNT],
}
impl Default for Conformation {
    fn default() -> Self {
        Self {
            log_a: [Mat3::ZERO; MODE_COUNT],
        }
    }
}
impl Conformation {
    pub fn stress(&self, props: Properties) -> Option<Mat3> {
        let mut stress = Mat3::ZERO;
        for (log, m) in self.log_a.iter().zip(props.modes) {
            let a = exp_symmetric(*log)?;
            let t = trace(a);
            if t >= m.extensibility {
                return None;
            }
            let f = (m.extensibility - 3.) / (m.extensibility - t);
            stress += (a * f - Mat3::IDENTITY) * m.modulus;
        }
        Some(stress)
    }
    /// Isotropic scale estimate for the local FENE tangent in the semi-implicit predictor.
    pub fn tangent(&self, props: Properties) -> Option<f64> {
        let mut tangent = 0.;
        for (log, m) in self.log_a.iter().zip(props.modes) {
            let a = exp_symmetric(*log)?;
            let t = trace(a);
            let gap = m.extensibility - t;
            if gap <= 0. {
                return None;
            }
            let f = (m.extensibility - 3.) / gap;
            tangent += m.modulus * (f * t + f * t * t / gap) / 3.;
        }
        Some(tangent)
    }
    pub fn energy(&self, props: Properties) -> Option<f64> {
        let mut energy = 0.;
        for (log, m) in self.log_a.iter().zip(props.modes) {
            let a = exp_symmetric(*log)?;
            let gap = (m.extensibility - trace(a)) / (m.extensibility - 3.);
            if gap <= 0. {
                return None;
            }
            energy += 0.5 * m.modulus * (-(m.extensibility - 3.) * gap.ln() - trace(*log));
        }
        Some(energy.max(0.))
    }
    /// Objective affine deformation followed by backward-Euler relaxation.
    /// Failure leaves self untouched; the integrator must retry with a smaller dt.
    pub fn advanced(self, gradient: Mat3, dt: f64, props: Properties) -> Option<Self> {
        if dt <= 0. || !dt.is_finite() {
            return None;
        }
        let deformation = exp_general(gradient * dt)?;
        self.advanced_deformation(deformation, dt, props)
    }
    /// Transport with the actual mesh deformation, avoiding an exponential/Euler
    /// mismatch when a contact correction contains substantial simple shear.
    pub fn advanced_deformation(
        self,
        deformation: Mat3,
        dt: f64,
        props: Properties,
    ) -> Option<Self> {
        if dt <= 0. || !dt.is_finite() || deformation.determinant() <= 0. {
            return None;
        }
        let mut next = self;
        for k in 0..MODE_COUNT {
            let m = props.modes[k];
            let a = exp_symmetric(self.log_a[k])?;
            let trial = sym(deformation * a * deformation.transpose());
            let t = trace(trial);
            // The affine predictor is not a committed conformation. Implicit relaxation
            // must enforce the barrier on the final state, including when the predictor exceeds it.
            if !t.is_finite() {
                return None;
            }
            let q = dt / m.relaxation;
            let mut lo = 0.;
            let mut hi = m.extensibility;
            for _ in 0..55 {
                let s = (lo + hi) * 0.5;
                let residual =
                    s * (1. + q * (m.extensibility - 3.) / (m.extensibility - s)) - (t + 3. * q);
                if residual > 0. {
                    hi = s;
                } else {
                    lo = s;
                }
            }
            let s = (lo + hi) * 0.5;
            let f = (m.extensibility - 3.) / (m.extensibility - s);
            let relaxed = (trial + Mat3::IDENTITY * q) / (1. + q * f);
            if trace(relaxed) >= m.extensibility * (1. - 1e-12) {
                return None;
            }
            next.log_a[k] = log_symmetric(relaxed)?;
        }
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DQuat, DVec3};
    #[test]
    fn positive_bounded_spectrum_and_linear_limits() {
        let mut material = MozzarellaMaterial::default();
        let p = material.at(70.);
        assert!((p.relaxation_modulus(0.) - 1000.).abs() < 1e-10);
        assert!((p.zero_shear_viscosity() - 676.).abs() < 1e-10);
        assert!(p.relaxation_modulus(1000.) < 1e-70);
        let mut previous = f64::INFINITY;
        for t in [0., 0.01, 0.1, 1., 10., 100.] {
            let g = p.relaxation_modulus(t);
            assert!(g > 0. && g < previous);
            previous = g;
        }
        let (gp, gpp) = p.dynamic_moduli(1e-8);
        assert!(gp < 1e-10);
        assert!((gpp / 1e-8 - p.zero_shear_viscosity()).abs() < 1e-8);
        assert!((p.dynamic_moduli(1e8).0 - 1000.).abs() < 1e-8);
        for k in 0..MODE_COUNT {
            material.modes[k].modulus = -1.;
            assert!(!material.validate());
            material = MozzarellaMaterial::default();
        }
    }

    #[test]
    fn tensor_step_shear_matches_prony_relaxation() {
        let p = MozzarellaMaterial::default().at(70.);
        let strain = 1e-5;
        let f = Mat3::from_cols(DVec3::X, DVec3::Y + strain * DVec3::X, DVec3::Z);
        let mut c = Conformation {
            log_a: [log_symmetric(f * f.transpose()).unwrap(); MODE_COUNT],
        };
        let dt = 0.0002;
        for i in 0..=5000 {
            if [0, 50, 500, 5000].contains(&i) {
                let measured = c.stress(p).unwrap().y_axis.x / strain;
                let expected = p.relaxation_modulus(i as f64 * dt);
                assert!(
                    (measured / expected - 1.).abs() < 0.003,
                    "t={} measured={measured} expected={expected}",
                    i as f64 * dt
                );
            }
            c = c.advanced(Mat3::ZERO, dt, p).unwrap();
        }
    }

    #[test]
    fn startup_oscillatory_shear_matches_linear_spectrum() {
        let p = MozzarellaMaterial::default().at(70.);
        let amplitude = 1e-5;
        let dt = 0.0001;
        for omega in [1., 10., 100.] {
            let mut c = Conformation::default();
            for step in 1..=10000 {
                let time = step as f64 * dt;
                let increment = amplitude * ((omega * time).sin() - (omega * (time - dt)).sin());
                let f = Mat3::from_cols(DVec3::X, DVec3::Y + increment * DVec3::X, DVec3::Z);
                c = c.advanced_deformation(f, dt, p).unwrap();
                if step % 500 == 0 {
                    let expected: f64 = p
                        .modes
                        .iter()
                        .map(|m| {
                            let x = omega * m.relaxation;
                            amplitude
                                * m.modulus
                                * (x * x * (omega * time).sin() + x * (omega * time).cos()
                                    - x * (-time / m.relaxation).exp())
                                / (1. + x * x)
                        })
                        .sum();
                    let measured = c.stress(p).unwrap().y_axis.x;
                    assert!(
                        (measured - expected).abs() < 0.003 * amplitude * p.relaxation_modulus(0.)
                    );
                }
            }
        }
    }

    #[test]
    fn spectral_roundtrip_and_rotational_objectivity() {
        let q = Mat3::from_quat(DQuat::from_axis_angle(
            DVec3::new(1., 2., 3.).normalize(),
            1.2,
        ));
        let a = q * Mat3::from_diagonal(DVec3::new(0.2, 2., 4.)) * q.transpose();
        let b = exp_symmetric(log_symmetric(a).unwrap()).unwrap();
        assert!((a - b).to_cols_array().iter().all(|x| x.abs() < 1e-10));
        let p = MozzarellaMaterial::default().at(70.);
        let mut c = Conformation::default();
        let spin = Mat3::from_cols(DVec3::new(0., 3., 0.), DVec3::new(-3., 0., 0.), DVec3::ZERO);
        for _ in 0..300 {
            c = c.advanced(spin, 1. / 120., p).unwrap();
        }
        assert!(
            c.stress(p)
                .unwrap()
                .to_cols_array()
                .iter()
                .all(|x| x.abs() < 1e-8)
        );
    }
    #[test]
    fn relaxation_is_dissipative_and_cooling_retains_memory() {
        let m = MozzarellaMaterial::default();
        assert!(m.validate());
        let p = m.at(70.);
        let c = Conformation {
            log_a: [Mat3::from_diagonal(DVec3::new(1., -0.5, -0.5)); MODE_COUNT],
        };
        let hot = c.advanced(Mat3::ZERO, 0.1, p).unwrap();
        let cold = c.advanced(Mat3::ZERO, 0.1, m.at(40.)).unwrap();
        assert!(hot.energy(p).unwrap() < c.energy(p).unwrap());
        assert!(cold.energy(p).unwrap() > hot.energy(p).unwrap());
        let mut r = c;
        for _ in 0..100 {
            let next = r.advanced(Mat3::ZERO, 0.05, p).unwrap();
            assert!(next.energy(p).unwrap() <= r.energy(p).unwrap() + 1e-9);
            r = next;
        }
    }
    #[test]
    fn extension_hardens_and_invalid_trial_does_not_mutate() {
        let p = MozzarellaMaterial::default().at(70.);
        let mut c = Conformation::default();
        let l = Mat3::from_diagonal(DVec3::new(2., -1., -1.));
        for _ in 0..30 {
            c = c.advanced(l, 0.01, p).unwrap();
        }
        let stress = c.stress(p).unwrap();
        assert!(stress.x_axis.x > stress.y_axis.y + 100.);
        assert!(c.advanced(l, 100., p).is_none());
        assert!(c.energy(p).unwrap().is_finite());
    }
}
