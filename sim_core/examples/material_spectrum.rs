//! Export the actual pan preset's linear response for comparison with rheometry.
use sim_core::continuum::material::MozzarellaMaterial;
fn main() {
    let temperature: f64 = std::env::args()
        .nth(1)
        .map(|s| s.parse().expect("temperature in C"))
        .unwrap_or(70.);
    assert!(temperature.is_finite());
    let p = MozzarellaMaterial::default().at(temperature);
    println!("time_s,relaxation_Pa,omega_rad_s,storage_Pa,loss_Pa");
    for i in 0..=120 {
        let x = 10_f64.powf(-3. + i as f64 / 20.);
        let (gp, gpp) = p.dynamic_moduli(x);
        println!("{x},{},{x},{gp},{gpp}", p.relaxation_modulus(x));
    }
}
