//! The native interaction thread never waits for a nonlinear mechanics solve.
use super::{Simulation, contact::Spoon, material::MozzarellaMaterial, thermal::ThermalSettings};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
#[derive(Clone)]
struct Controls {
    material: MozzarellaMaterial,
    thermal: ThermalSettings,
    spoon: Spoon,
    grip: f64,
    paused: bool,
    generation: u64,
    tensile: bool,
    spacing: f64,
    kernels: usize,
}
impl Controls {
    fn from_sim(sim: &Simulation, paused: bool, generation: u64) -> Self {
        Self {
            material: sim.material.clone(),
            thermal: sim.thermal,
            spoon: sim.spoon,
            grip: sim.grip_extension,
            paused,
            generation,
            tensile: sim.tensile,
            spacing: sim.spacing,
            kernels: sim.kernels.len(),
        }
    }
    fn apply(&self, sim: &mut Simulation) {
        sim.material = self.material.clone();
        sim.thermal = self.thermal;
        sim.spoon.target = self.spoon.target;
        sim.spoon.target_tilt = self.spoon.target_tilt;
        sim.grip_extension = self.grip;
    }
}
#[derive(Clone)]
pub struct Snapshot {
    pub simulation: Arc<Simulation>,
    pub generation: u64,
    pub published: Instant,
    pub real_time_fraction: f64,
    pub error: Option<String>,
}
struct Shared {
    controls: Controls,
    snapshot: Snapshot,
}
pub struct SimulationWorker {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl SimulationWorker {
    pub fn new(mut sim: Simulation) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            controls: Controls::from_sim(&sim, false, 0),
            snapshot: Snapshot {
                simulation: Arc::new(sim.clone()),
                generation: 0,
                published: Instant::now(),
                real_time_fraction: 1.,
                error: None,
            },
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_shared = shared.clone();
        let worker_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("mozzarella mechanics".into())
            .spawn(move || {
                let mut generation = 0;
                let mut last = Instant::now();
                let mut published = last;
                let mut advanced = 0.;
                let mut accumulator = 0.;
                let mut error = None;
                let mut rate = 1.;
                while !worker_stop.load(Ordering::Relaxed) {
                    let controls = worker_shared.lock().unwrap().controls.clone();
                    if controls.generation != generation {
                        sim = Simulation::new(controls.spacing, controls.kernels, controls.tensile);
                        generation = controls.generation;
                        error = None;
                        accumulator = 0.;
                        advanced = 0.;
                        last = Instant::now();
                    }
                    controls.apply(&mut sim);
                    let now = Instant::now();
                    let elapsed = (now - last).as_secs_f64();
                    last = now;
                    if controls.paused || error.is_some() {
                        accumulator = 0.;
                    } else {
                        accumulator = (accumulator + elapsed).min(0.1);
                    }
                    if accumulator >= 1. / 120. && !controls.paused && error.is_none() {
                        match sim.advance(accumulator.min(1. / 120.)) {
                            Ok(dt) => {
                                accumulator -= dt;
                                advanced += dt;
                            }
                            Err(e) => error = Some(e),
                        }
                    } else {
                        thread::sleep(Duration::from_millis(2));
                    }
                    let now = Instant::now();
                    let elapsed = (now - published).as_secs_f64();
                    if elapsed >= 1. / 60. {
                        rate = rate * 0.85 + (advanced / elapsed) * 0.15;
                        let snapshot = Snapshot {
                            simulation: Arc::new(sim.clone()),
                            generation,
                            published: now,
                            real_time_fraction: rate,
                            error: error.clone(),
                        };
                        worker_shared.lock().unwrap().snapshot = snapshot;
                        published = now;
                        advanced = 0.;
                    }
                }
            })
            .expect("start simulation worker");
        Self {
            shared,
            stop,
            thread: Some(thread),
        }
    }
    /// Coalesces inputs: the worker always takes the newest target, never a stale command queue.
    pub fn configure(&self, sim: &Simulation, paused: bool) {
        let mut shared = self.shared.lock().unwrap();
        let generation = shared.controls.generation;
        shared.controls = Controls::from_sim(sim, paused, generation);
    }
    pub fn reset(&self, sim: &Simulation, paused: bool) -> u64 {
        let mut shared = self.shared.lock().unwrap();
        let generation = shared.controls.generation + 1;
        shared.controls = Controls::from_sim(sim, paused, generation);
        generation
    }
    pub fn snapshot(&self) -> Snapshot {
        self.shared.lock().unwrap().snapshot.clone()
    }
}
impl Drop for SimulationWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reset_generations_and_pause_are_observed_without_blocking_ui() {
        let mut sim = Simulation::new(0.025, 0, true);
        let worker = SimulationWorker::new(sim.clone());
        worker.configure(&sim, true);
        sim.thermal.speed = 7.;
        let generation = worker.reset(&sim, true);
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let snapshot = worker.snapshot();
            if snapshot.generation == generation {
                assert_eq!(snapshot.simulation.diagnostics.time, 0.);
                assert_eq!(snapshot.simulation.thermal.speed, 7.);
                assert!(snapshot.error.is_none());
                break;
            }
            assert!(Instant::now() < deadline, "worker did not publish reset");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
