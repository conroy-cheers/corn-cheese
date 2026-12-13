use sim_core::continuum::Simulation;
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let spacing = args.get(1).map(|x| x.parse().unwrap()).unwrap_or(0.012);
    let steps: usize = args.get(2).map(|x| x.parse().unwrap()).unwrap_or(120);
    let tensile = args.iter().any(|x| x == "tensile");
    let mut sim = Simulation::new(spacing, if tensile { 0 } else { 40 }, tensile);
    let start = std::time::Instant::now();
    println!(
        "nodes={} elements={}",
        sim.mesh.nodes.len(),
        sim.mesh.elements.len()
    );
    for i in 0..steps {
        if tensile {
            sim.grip_extension = (sim.diagnostics.time - 0.2).max(0.) * 0.003;
        }
        match sim.advance(1. / 120.) {
            Ok(_) => {}
            Err(e) => {
                println!("FAILED at {i}: {e}");
                std::process::exit(1);
            }
        }
        if i % 30 == 0 {
            println!("{i}: {:?}", sim.diagnostics);
        }
    }
    println!(
        "wall_ms/step={:.3} final={:?}",
        start.elapsed().as_secs_f64() * 1000. / steps as f64,
        sim.diagnostics
    );
}
