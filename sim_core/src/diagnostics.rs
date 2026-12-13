//! Explicit CPU diagnostics, outside the interactive frame and benchmark timing.
//! Density error is measured against the solver's rest density, not particle count.
use crate::{Config, Particle, Tool};
use glam::Vec3;
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Diagnostics {
    pub compression_p95: f32,
    pub compression_max: f32,
    pub compressed_fraction: f32,
    pub contact_p95: f32,
    pub contact_max: f32,
    pub tool_penetration_max: f32,
    pub floor_penetration_max: f32,
    pub max_speed: f32,
}
fn percentile(values: &mut [f32], q: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f32::total_cmp);
    values[((values.len() - 1) as f32 * q) as usize]
}
pub fn measure(
    particles: &[Particle],
    cheese_count: u32,
    config: Config,
    tool: Tool,
) -> Diagnostics {
    let h = config.spacing * 2.1;
    let cell = |v: Vec3| (v / h).floor().as_ivec3().to_array();
    let mut cells: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
    for (i, a) in particles.iter().enumerate() {
        cells
            .entry(cell(Vec3::from_slice(&a.position)))
            .or_default()
            .push(i);
    }
    let mut normalization = 0.0;
    for z in -3..=3 {
        for y in -3..=3 {
            for x in -3..=3 {
                normalization += (1.0
                    - Vec3::new(x as f32, y as f32, z as f32).length_squared() / 2.1_f32.powi(2))
                .max(0.0)
                .powi(3);
            }
        }
    }
    let mut result = Diagnostics::default();
    let mut compression = Vec::new();
    let mut contacts = Vec::new();
    for (i, a) in particles.iter().enumerate() {
        let pos = Vec3::from_slice(&a.position);
        let c = cell(pos);
        let mut density = 0.0;
        result.max_speed = result.max_speed.max(Vec3::from_slice(&a.velocity).length());
        result.floor_penetration_max = result
            .floor_penetration_max
            .max((a.position[3] - pos.z).max(0.0));
        if tool.active && config.scene != crate::Scene::Tensile {
            let closest = tool.position
                + Vec3::new(
                    (pos.x - tool.position.x).clamp(-tool.radius * 0.55, tool.radius * 0.55),
                    0.0,
                    0.0,
                );
            result.tool_penetration_max = result
                .tool_penetration_max
                .max((tool.radius * 0.58 + a.position[3] - pos.distance(closest)).max(0.0));
        }
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    if let Some(indices) = cells.get(&[c[0] + x, c[1] + y, c[2] + z]) {
                        for &j in indices {
                            let b = &particles[j];
                            let d = pos.distance(Vec3::from_slice(&b.position));
                            density += (1.0 - d * d / (h * h)).max(0.0).powi(3)
                                * if j < cheese_count as usize {
                                    1.0
                                } else {
                                    1.3 * (0.02 / config.spacing).powi(3)
                                };
                            if j <= i || (i < cheese_count as usize && j < cheese_count as usize) {
                                continue;
                            }
                            if i >= cheese_count as usize
                                && (i - cheese_count as usize) / 4
                                    == (j - cheese_count as usize) / 4
                            {
                                continue;
                            }
                            let distance = a.position[3] + b.position[3];
                            if d < distance {
                                contacts.push((distance - d) / config.spacing);
                            }
                        }
                    }
                }
            }
        }
        if i < cheese_count as usize {
            compression.push((density / normalization - 1.0).max(0.0));
        }
    }
    result.compressed_fraction =
        compression.iter().filter(|&&c| c > 0.1).count() as f32 / compression.len().max(1) as f32;
    result.compression_p95 = percentile(&mut compression, 0.95);
    result.compression_max = percentile(&mut compression, 1.0);
    result.contact_p95 = percentile(&mut contacts, 0.95);
    result.contact_max = percentile(&mut contacts, 1.0);
    result
}

#[derive(Debug, Clone, Default)]
pub struct MaterialDiagnostics {
    pub mature_bonds: usize,
    pub pending_bonds: usize,
    pub grips_connected: bool,
    /// Particle-volume-per-bin-width estimate in the central +/-0.15 m of the tensile fixture.
    /// A resolution-dependent cross-section proxy, not a reconstructed surface measurement.
    pub neck_area: f32,
    pub right_grip_force: f32,
}
