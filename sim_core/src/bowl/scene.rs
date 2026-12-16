//! Shared SI scene and replay input. Z up, spoon tip along local +Y.
use super::Particle;
use glam::{Quat, Vec2, Vec3};
use std::time::Duration;

/// Protect the solver from near-zero input during resize and long gaps
/// after a suspended tab. No unconsumed interval carries to another frame.
pub fn frame_duration(elapsed: Duration) -> Duration {
    elapsed.clamp(Duration::from_micros(250), Duration::from_nanos(33_333_333))
}

/// Top of the cast lip above the cooking surface, in metres.
pub const SKILLET_RIM: f32 = 0.023;
pub const LIP_WIDTH: f32 = 0.225; // sine of the pouring lip's half angle
pub const LIP_REACH: f32 = 0.0051;
/// Countertop below the skillet base and the cork trivet.
pub const COUNTER_Z: f32 = -0.0121;

pub fn skillet_camera() -> crate::continuum::render::Camera {
    crate::continuum::render::Camera {
        tilt: 0.96,
        yaw: 0.67,
        zoom: 1.92,
    }
}

pub const STIR_REACH: f32 = 0.042;
pub const AIR_REACH: f32 = 0.160;
pub const CLEAR_OF_RIM: f32 = 0.052;

pub fn spoon_reach(z: f32) -> f32 {
    let clearance = ((z - SKILLET_RIM) / (CLEAR_OF_RIM - SKILLET_RIM)).clamp(0., 1.);
    STIR_REACH + (AIR_REACH - STIR_REACH) * clearance
}

/// Orthographic pointer ray. XY at world height z is origin + slope * z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GripRay {
    pub origin: Vec2,
    pub slope: Vec2,
}

impl GripRay {
    pub fn pivot(self, pose: Pose) -> Vec2 {
        let grip = pose.rotation() * super::handle_grip();
        self.origin + self.slope * (pose.center.z + grip.z) - grip.truncate()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub center: Vec3,
    pub pitch: f32,
    pub yaw: f32,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            center: Vec3::new(0., -0.031, 0.052),
            pitch: -0.48,
            yaw: 0.,
        }
    }
}
impl Pose {
    pub fn rotation(self) -> Quat {
        Quat::from_rotation_z(self.yaw) * Quat::from_rotation_x(self.pitch)
    }
    pub fn interpolate(self, b: Self, t: f32) -> Self {
        Self {
            center: self.center.lerp(b.center, t),
            pitch: self.pitch + (b.pitch - self.pitch) * t,
            yaw: self.yaw + (b.yaw - self.yaw) * t,
        }
    }
    pub fn local(self, p: Vec3) -> Vec3 {
        self.rotation().conjugate() * (p - self.center)
    }
    pub fn inside(self, p: Vec3) -> bool {
        let q = self.local(p);
        let r = (q.x / 0.018).powi(2) + (q.y / 0.026).powi(2);
        r < 1. && q.z >= 0.010 * r - 0.0003 && q.z < 0.019
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub seed: u32,
    pub spacing: f32,
    pub kernels: u32,
    pub dry: bool,
    /// Fixed ticks per simulated second. Each tick includes all substeps.
    pub hz: u32,
    pub substeps: u32,
    pub iterations: u32,
    pub tensile: bool,
    pub mobile: bool,
}
impl Default for Config {
    fn default() -> Self {
        let substeps = 4;
        Self {
            seed: 1,
            spacing: 0.003,
            kernels: 330,
            dry: false,
            hz: 60,
            substeps,
            iterations: Self::iterations_for_substeps(substeps),
            tensile: false,
            mobile: false,
        }
    }
}
impl Config {
    pub fn mobile() -> Self {
        Self {
            mobile: true,
            spacing: 0.0035,
            kernels: 240,
            iterations: 3,
            ..Self::default()
        }
    }

    pub fn frame_limit(self) -> Duration {
        if self.mobile {
            Duration::from_nanos(16_666_667)
        } else {
            Duration::MAX
        }
    }

    pub(crate) const MAX_KERNELS: u32 = 400;

    /// Shorter steps allow fewer iterations per tick. The three presets
    /// project pressure 960, 1200 and 1000 times per simulated second.
    pub fn for_hz(hz: u32) -> anyhow::Result<Self> {
        match hz {
            60 => Ok(Self::default()),
            400 => Ok(Self {
                hz,
                substeps: 1,
                iterations: 3,
                ..Self::default()
            }),
            1000 => Ok(Self {
                hz,
                substeps: 1,
                iterations: 1,
                ..Self::default()
            }),
            _ => anyhow::bail!("choose --hz 60, 400 or 1000"),
        }
    }

    /// Choose the solver schedule for a new spacing, including when the
    /// user switches back to the standard bowl in the Ingredients panel.
    pub fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing;
        if self.hz == 60 {
            // Shorter predictions limit compression relative to a fine parcel.
            // Shorter predictions let the fine bed support the load with
            // less pressure carried over from the previous substep.
            self.substeps = if spacing < 0.0025 { 7 } else { 4 };
            self.iterations = Self::iterations_for_substeps(self.substeps);
        }
        self
    }

    /// Three bits in the motion vector hold the reconstruction interval.
    pub(super) fn motion_ticks(self) -> u32 {
        if self.hz >= 400 { 8 } else { 2 }
    }

    /// Keep at least sixteen coupled passes per tick. With longer steps
    /// each pass must resolve a larger predicted displacement under gravity.
    pub fn iterations_for_substeps(substeps: u32) -> u32 {
        16u32.div_ceil(substeps.clamp(2, 8)).max(3)
    }

    pub fn valid(self) -> bool {
        (0.002..=0.0035).contains(&self.spacing)
            && self.kernels <= Self::MAX_KERNELS
            && matches!((self.hz, self.substeps), (60, 2..=8) | (400 | 1000, 1))
            && ((2..=10).contains(&self.iterations) || (self.hz == 1000 && self.iterations == 1))
    }
}

/// Optional physical render dimensions shared by the window and the bench.
pub fn render_size(args: &[String]) -> anyhow::Result<Option<(u32, u32)>> {
    let Some(i) = args.iter().position(|a| a == "--size") else {
        return Ok(None);
    };
    let (w, h) = args
        .get(i + 1)
        .and_then(|s| s.split_once('x'))
        .ok_or_else(|| anyhow::anyhow!("use --size WIDTHxHEIGHT"))?;
    let (w, h) = (w.parse::<u32>()?, h.parse::<u32>()?);
    anyhow::ensure!(
        w.min(h) > 0 && w.max(h) <= wgpu::Limits::default().max_texture_dimension_2d,
        "invalid render size"
    );
    Ok(Some((w, h)))
}

/// Half-second observations of the handle neck, in a 320 × 180 view of
/// Seonkyoung Longest's first pull (121.0–126.5 s). See docs/bowl.md.
/// Use relative screen motion only. Depth, tilt and scale are estimates.
fn cheese_pull(t: f32) -> Pose {
    const NECK: [[f32; 2]; 12] = [
        [105., 120.],
        [108., 102.],
        [103., 81.],
        [99., 67.],
        [96., 55.],
        [95., 46.],
        [95., 47.],
        [96., 52.],
        [97., 61.],
        [99., 64.],
        [98., 62.],
        [100., 59.],
    ];
    let t = t.rem_euclid(12.);
    let start = 3.05;
    if t <= start {
        return trace("scoop", t);
    }
    let elapsed = t - start;
    let pose = |i: usize| {
        let [x, y] = NECK[i];
        Pose {
            center: Vec3::new(
                0.,
                0.012 + (x - 105.) * 0.00077,
                0.003 + (120. - y) * 0.0008,
            ),
            pitch: 0.,
            yaw: 0.,
        }
    };
    let last = NECK.len() - 1;
    let sample = elapsed * 2.;
    if sample < last as f32 {
        let i = sample as usize;
        let f = sample.fract();
        let p = pose(i);
        let q = pose(i + 1);
        // Cubic Hermite interpolation avoids a kick on every video sample.
        let a = (q.center - pose(i.saturating_sub(1)).center) * 0.5;
        let b = (pose((i + 2).min(last)).center - p.center) * 0.5;
        let mut target = p.interpolate(q, f * f * (3. - 2. * f));
        target.center += f * (1. - f) * ((1. - f) * a - f * b);
        return target;
    }
    // Finish with a pour and reset beyond the observed lift.
    let mut p = pose(last);
    let mut begin = start + last as f32 * 0.5;
    for (end, q) in [
        (9.55, Pose { pitch: -1.95, ..p }),
        (10.4, Pose { pitch: -1.95, ..p }),
        (12., Pose::default()),
    ] {
        if t <= end {
            let f = (t - begin) / (end - begin);
            return p.interpolate(q, f * f * (3. - 2. * f));
        }
        begin = end;
        p = q;
    }
    Pose::default()
}

/// Framing for the low lift. The user can still orbit and zoom during replay.
pub fn pull_camera() -> crate::continuum::render::Camera {
    crate::continuum::render::Camera {
        tilt: 1.04,
        yaw: 0.98,
        zoom: 3.12,
    }
}

pub fn trace(scene: &str, t: f32) -> Pose {
    if scene == "pull" {
        return cheese_pull(t);
    }
    if scene == "soak" {
        let part = (t / 10.) as usize % 4;
        return trace(
            ["scoop", "stir", "alternate", "scrape"][part],
            t.rem_euclid(10.),
        );
    }
    let t = if scene == "stir" {
        t
    } else {
        t.rem_euclid(10.)
    };
    let mut a = Pose::default();
    if scene == "rest" || scene == "tensile" {
        return a;
    }
    if scene == "stir" || scene == "scrape" {
        let w = if scene == "scrape" {
            (t * 3.).sin() * 1.55
        } else {
            t * 2.
        };
        return Pose {
            center: Vec3::new(0.037 * w.sin(), -0.037 * w.cos(), 0.004),
            pitch: -0.43,
            yaw: w,
        };
    }
    let dx = if scene == "alternate" { 0.012 } else { 0. };
    let mut start = 0.;
    for (end, y, z, pitch) in [
        (0.75, -31., 52., -0.48),
        (1.65, -32., 6., -0.59),
        (2.65, 5., 3., -0.41),
        (3.05, 12., 3., 0.),
        (4.9, 10., 110., 0.),
        (6., 10., 110., 0.),
        (7., 10., 108., -1.95),
        (8., 10., 108., -1.95),
        (9., 5., 50., -0.35),
        (10., -31., 52., -0.48),
    ] {
        let b = Pose {
            center: Vec3::new(if end >= 9. { 0. } else { dx }, y * 0.001, z * 0.001),
            pitch,
            yaw: 0.,
        };
        if t <= end {
            return a.interpolate(b, (t - start) / (end - start));
        }
        a = b;
        start = end;
    }
    a
}
pub(crate) fn seed(c: Config) -> (Vec<Particle>, u32) {
    let mut state = c.seed;
    let mut rand = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / 16777216.
    };
    let mut corn = Vec::new();
    if c.tensile {
        let mut p = vec![];
        for i in -8..=8 {
            p.push(Particle::new(
                Vec3::new(i as f32 * c.spacing, 0., 0.075),
                c.spacing * 0.45,
            ));
        }
        return (p, 17);
    }
    // Randomized order within each layer so different fill fractions do not bias the scoop.
    for layer in 0..4 {
        let mut sites = Vec::new();
        for y in -7..=7 {
            for x in -6..=6 {
                let pos = Vec3::new(
                    (x as f32 + 0.5 * (y & 1) as f32) * 0.011,
                    (y as f32) * 0.0087,
                    0.004 + layer as f32 * 0.008,
                );
                if pos.truncate().length() < 0.056 + layer as f32 * 0.003 {
                    sites.push((rand(), pos))
                }
            }
        }
        sites.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, p) in sites {
            if corn.len() >= 2 * c.kernels as usize {
                break;
            }
            let angle = (rand() - 0.5) * 1.2;
            let d = Vec3::new(angle.cos(), angle.sin(), 0.) * 0.00155;
            for q in [p - d, p + d] {
                corn.push(Particle::new(q, 0.00355));
            }
        }
    }
    let mut cheese = Vec::new();
    if !c.dry {
        let n = (0.00015 / c.spacing.powi(3)).round() as usize;
        let side = (0.07 / c.spacing).ceil() as i32;
        for z in 0..32 {
            let mut layer = vec![];
            for x in -side..=side {
                for y in -side..=side {
                    let p = Vec3::new(
                        x as f32 + rand() * 0.12,
                        y as f32 + rand() * 0.12,
                        z as f32 + 0.5,
                    ) * c.spacing;
                    let r = p.truncate().length();
                    if r > 0.068
                        || Vec3::new((r - 0.053).max(0.), (0.017 - p.z).max(0.), 0.).length()
                            > 0.017 - 0.5 * c.spacing
                    {
                        continue;
                    }
                    if corn
                        .iter()
                        .any(|k| k.pos().distance_squared(p) < (0.00355 + 0.39 * c.spacing).powi(2))
                    {
                        continue;
                    }
                    layer.push((rand(), Particle::new(p, c.spacing * 0.45)));
                }
            }
            layer.sort_by(|a, b| a.0.total_cmp(&b.0));
            cheese.extend(layer.into_iter().take(n - cheese.len()).map(|x| x.1));
            if cheese.len() == n {
                break;
            }
        }
        assert_eq!(cheese.len(), n);
    }
    let n = cheese.len() as u32;
    cheese.extend(corn);
    (cheese, n)
}

/// Motor target used by both fixed-rate and frame-timed input traces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceSample {
    pub pose: Pose,
    pub grip: Option<GripRay>,
    pub direct_xy: bool,
}

pub fn save_trace(path: &std::path::Path, poses: &[Pose]) -> std::io::Result<()> {
    save_trace_at(path, poses, 60)
}

pub fn save_trace_at(path: &std::path::Path, poses: &[Pose], hz: u32) -> std::io::Result<()> {
    let samples = poses.iter().map(|&pose| TraceSample {
        grip: None,
        pose,
        direct_xy: false,
    });
    write_trace(path, samples.map(|s| (s, None)), Some(hz), false, false)
}

pub fn save_input_trace_at(
    path: &std::path::Path,
    samples: &[TraceSample],
    hz: u32,
) -> std::io::Result<()> {
    write_trace(
        path,
        samples.iter().map(|&s| (s, None)),
        Some(hz),
        samples.iter().any(|s| s.direct_xy),
        samples.iter().any(|s| s.grip.is_some()),
    )
}

/// Interactive samples retain their actual simulation interval when replayed.
pub fn save_frame_trace(
    path: &std::path::Path,
    samples: &[(TraceSample, Duration)],
) -> std::io::Result<()> {
    write_trace(
        path,
        samples.iter().map(|&(s, dt)| (s, Some(dt))),
        None,
        true,
        samples.iter().any(|(s, _)| s.grip.is_some()),
    )
}

fn write_trace(
    path: &std::path::Path,
    samples: impl Iterator<Item = (TraceSample, Option<Duration>)>,
    hz: Option<u32>,
    with_xy: bool,
    with_grip: bool,
) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::io::BufWriter::new(
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?,
    );
    let extra = if with_xy { ",direct_xy" } else { "" };
    let grip = if with_grip {
        ",grip_x,grip_y,ray_x,ray_y"
    } else {
        ""
    };
    if let Some(hz) = hz {
        writeln!(file, "tick{hz},x_m,y_m,z_m,pitch_rad,yaw_rad{extra}{grip}")?;
    } else {
        writeln!(
            file,
            "frame,x_m,y_m,z_m,pitch_rad,yaw_rad,direct_xy{grip},dt_ns"
        )?;
    }
    for (k, (sample, delta)) in samples.enumerate() {
        let p = sample.pose;
        write!(
            file,
            "{k},{},{},{},{},{}",
            p.center.x, p.center.y, p.center.z, p.pitch, p.yaw
        )?;
        if with_xy {
            write!(file, ",{}", u8::from(sample.direct_xy))?;
        }
        if with_grip {
            if let Some(ray) = sample.grip {
                write!(
                    file,
                    ",{},{},{},{}",
                    ray.origin.x, ray.origin.y, ray.slope.x, ray.slope.y
                )?;
            } else {
                write!(file, ",,,,")?;
            }
        }
        if let Some(dt) = delta {
            write!(file, ",{}", dt.as_nanos())?;
        }
        writeln!(file)?;
    }
    file.flush()
}
pub fn load_trace(path: &std::path::Path) -> anyhow::Result<Vec<Pose>> {
    load_trace_at(path, 60)
}

pub fn load_trace_at(path: &std::path::Path, hz: u32) -> anyhow::Result<Vec<Pose>> {
    Ok(load_input_trace_at(path, hz)?
        .into_iter()
        .map(|sample| sample.pose)
        .collect())
}

pub fn load_input_trace_at(path: &std::path::Path, hz: u32) -> anyhow::Result<Vec<TraceSample>> {
    let samples = load_replay(path, hz)?;
    anyhow::ensure!(samples[0].1.is_none(), "expected a fixed-rate trace");
    Ok(samples.into_iter().map(|(sample, _)| sample).collect())
}

pub fn load_replay(
    path: &std::path::Path,
    hz: u32,
) -> anyhow::Result<Vec<(TraceSample, Option<Duration>)>> {
    use anyhow::ensure;
    let text = std::fs::read_to_string(path)?;
    let mut lines = text.lines();
    let header = lines.next().unwrap_or_default();
    let timed = header.ends_with(",dt_ns");
    let header = header.strip_suffix(",dt_ns").unwrap_or(header);
    let grip_header = header.strip_suffix(",grip_x,grip_y,ray_x,ray_y");
    let header = grip_header.unwrap_or(header);
    // Previous versions recorded direct input only during hover.
    let base = header
        .strip_suffix(",direct_xy")
        .or_else(|| header.strip_suffix(",direct_hover"));
    let with_xy = timed || base.is_some();
    ensure!(
        if timed {
            header == "frame,x_m,y_m,z_m,pitch_rad,yaw_rad,direct_xy"
        } else {
            base.unwrap_or(header) == format!("tick{hz},x_m,y_m,z_m,pitch_rad,yaw_rad")
        },
        "expected a {hz} Hz bowl trace"
    );
    let mut poses = vec![];
    for (i, line) in lines.enumerate() {
        let mut parts = line.split(',');
        ensure!(
            parts.next() == Some(i.to_string().as_str()),
            "missing sample {i}"
        );
        let delta = if timed {
            let nanos = parts.next_back().unwrap_or_default().parse()?;
            let dt = Duration::from_nanos(nanos);
            ensure!(dt == frame_duration(dt), "bad duration at frame {i}");
            Some(dt)
        } else {
            None
        };
        let mut grip = None;
        if grip_header.is_some() {
            let mut values = [""; 4];
            for field in values.iter_mut().rev() {
                *field = parts
                    .next_back()
                    .ok_or_else(|| anyhow::anyhow!("missing grip at {i}"))?;
            }
            if values != [""; 4] {
                let origin = Vec2::new(values[0].parse()?, values[1].parse()?);
                let slope = Vec2::new(values[2].parse()?, values[3].parse()?);
                ensure!(
                    origin.is_finite() && slope.length() <= 2.,
                    "bad grip at {i}"
                );
                grip = Some(GripRay { origin, slope });
            }
        }
        let a: Vec<f32> = parts.map(str::parse).collect::<Result<_, _>>()?;
        ensure!(
            a.len() == 5 + usize::from(with_xy)
                && (!with_xy || a[5] == 0. || a[5] == 1.)
                && a.iter().all(|v| v.is_finite())
                && a[..3].iter().all(|v| v.abs() <= 0.2)
                && a[3].abs() <= 3.2
                && a[4].abs() <= 1000.,
            "bad pose at tick {i}"
        );
        poses.push((
            TraceSample {
                grip,
                pose: Pose {
                    center: Vec3::from_slice(&a),
                    pitch: a[3],
                    yaw: a[4],
                },
                direct_xy: with_xy && a[5] == 1.,
            },
            delta,
        ));
    }
    ensure!(!poses.is_empty(), "empty trace");
    Ok(poses)
}
