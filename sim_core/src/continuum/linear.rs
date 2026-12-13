//! Matrix-free preconditioned conjugate gradients for positive semidefinite operators.
pub fn pcg(
    rhs: &[f64],
    diagonal: &[f64],
    x: &mut [f64],
    max_iterations: usize,
    tolerance: f64,
    apply: impl Fn(&[f64], &mut [f64]),
) -> (usize, f64) {
    let n = rhs.len();
    let mut ax = vec![0.; n];
    apply(x, &mut ax);
    let mut r: Vec<_> = rhs.iter().zip(ax).map(|(b, a)| b - a).collect();
    let mut z: Vec<_> = r
        .iter()
        .zip(diagonal)
        .map(|(r, d)| r / d.max(1e-30))
        .collect();
    let mut p = z.clone();
    let mut ap = vec![0.; n];
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let scale = dot(rhs, rhs).sqrt().max(1e-20);
    let mut rz = dot(&r, &z);
    for iteration in 0..max_iterations {
        let residual = dot(&r, &r).sqrt() / scale;
        if residual < tolerance {
            return (iteration, residual);
        }
        apply(&p, &mut ap);
        let denominator = dot(&p, &ap);
        if denominator <= 1e-40 {
            return (iteration, residual);
        }
        let alpha = rz / denominator;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
            z[i] = r[i] / diagonal[i].max(1e-30);
        }
        let next = dot(&r, &z);
        let beta = next / rz;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
        rz = next;
    }
    (max_iterations, dot(&r, &r).sqrt() / scale)
}
