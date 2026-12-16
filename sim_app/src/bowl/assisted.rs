//! Cursor-driven spoon targets. Contact, load and strand formation still
//! come entirely from the solver.
use super::{Camera, Gesture, Pose, approach};
use glam::Vec2;
use sim_core::bowl::{CLEAR_OF_RIM, GripRay, SKILLET_RIM, STIR_REACH as REACH, spoon_reach};

const DEPTH: f32 = 0.004;
const FOOD_SURFACE: f32 = 0.018;
const REST_PITCH: f32 = -0.40;
const TIP_PITCH: f32 = -0.76;
// Prefer hovering over the food. Only extend farther when the cursor
// cannot be reached at minimum hover height.
const HOVER_RADIUS: f32 = 0.058;
const MIN_HOVER: f32 = 0.062;
const MAX_HOVER: f32 = 0.110;
const RIM_START: f32 = REACH - 0.002;
const SCRAPE_DISTANCE: f32 = 0.004;
const YAW_RATE: f32 = 2.9;
// The handle points along local -Y. At 135° yaw it points upper right from above.
const RIGHT_HAND: f32 = 3. * std::f32::consts::FRAC_PI_4;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    Hover,
    Dipping,
    Stir,
    Scoop,
    Leveling,
    Lifting,
    Pour,
}

fn angle_delta(from: f32, to: f32) -> f32 {
    let d = to - from;
    d.sin().atan2(d.cos())
}

pub(super) struct Assisted {
    phase: Phase,
    aim: Vec2,
    ray: Option<Vec2>,
    yaw: f32,
    turn: f32,
    rim_travel: f32,
}

impl Assisted {
    pub fn new(pose: Pose) -> Self {
        Self {
            phase: Phase::Hover,
            aim: pose.center.truncate(),
            ray: None,
            yaw: pose.yaw,
            turn: 0.,
            rim_travel: 0.,
        }
    }

    pub fn can_pour(&self) -> bool {
        matches!(self.phase, Phase::Hover | Phase::Lifting | Phase::Pour)
    }

    pub fn hint(&self) -> (&'static str, &'static str) {
        match self.phase {
            Phase::Hover => ("Hovering", "Hold left to dip  ·  Hold right to pour"),
            Phase::Dipping => ("Dipping", "Keep holding to stir  ·  Release to cancel"),
            Phase::Stir => ("Stirring", "Drag to stir  ·  Release to scoop"),
            Phase::Scoop => ("Scooping", "Hold left to stir again"),
            Phase::Leveling => ("Leveling", "Hold left to stir again"),
            Phase::Lifting => ("Lifting", "Hold left to dip  ·  Hold right to pour"),
            Phase::Pour => ("Pouring", "Release right or press P to stop pouring"),
        }
    }

    pub fn pouring(&self) -> bool {
        self.phase == Phase::Pour
    }

    // Store the cursor ray as its intersection with the food and its XY
    // displacement per metre of height. Reuse it across physics ticks.
    // Limit foreshortening in the side view so the whole bowl stays steerable.
    pub fn point(&mut self, cursor: [f64; 2], mut camera: Camera, width: u32, height: u32) {
        let ndc = [
            2. * cursor[0] as f32 / width as f32 - 1.,
            1. - 2. * cursor[1] as f32 / height as f32,
        ];
        camera.tilt = camera.tilt.min(std::f32::consts::FRAC_PI_3);
        if let Some(p) = camera.pick(ndc, width as f32 / height as f32, FOOD_SURFACE.into()) {
            self.aim = p.as_vec3().truncate();
            self.ray = Some(-Vec2::from_angle(camera.yaw).perp() * camera.tilt.tan());
        }
    }

    pub fn grip(&self) -> Option<GripRay> {
        self.ray.map(|slope| GripRay {
            origin: self.aim - slope * FOOD_SURFACE,
            slope,
        })
    }

    fn pivot(&self, pose: Pose) -> Vec2 {
        self.grip().map_or(self.aim, |ray| ray.pivot(pose))
    }

    fn hover_height(&self, pose: Pose) -> f32 {
        // Stop where the cursor ray leaves the reachable cylinder. Keep
        // enough clearance for pouring even when aiming at the near rim.
        let ray = self.ray.unwrap_or_default();
        let slope = ray.length();
        if slope < 1e-5 {
            return MAX_HOVER;
        }
        // Use the resting angle so pouring doesn't raise the hand.
        let rest = Pose {
            pitch: REST_PITCH,
            ..pose
        };
        let aim = self.pivot(rest) + ray * (FOOD_SURFACE - rest.center.z);
        let axis = ray / slope;
        let side = aim.perp_dot(axis);
        let along = (HOVER_RADIUS * HOVER_RADIUS - side * side).max(0.).sqrt();
        (FOOD_SURFACE + (along - aim.dot(axis)) / slope).clamp(MIN_HOVER, MAX_HOVER)
    }

    pub fn dip(&mut self) {
        self.rim_travel = 0.;
        self.phase = Phase::Dipping;
    }

    pub fn hover(&mut self) {
        self.phase = Phase::Hover;
    }

    pub fn release(&mut self) {
        match self.phase {
            Phase::Dipping => self.hover(),
            Phase::Stir => self.phase = Phase::Scoop,
            _ => {}
        }
    }

    pub fn end_pour(&mut self) {
        if self.pouring() {
            self.hover();
        }
    }

    pub fn command(&mut self, action: Gesture) {
        match action {
            Gesture::Dip => self.hover(),
            Gesture::Lift | Gesture::Pour if self.pouring() => self.end_pour(),
            Gesture::Lift if matches!(self.phase, Phase::Hover | Phase::Dipping) => {
                // An explicit Scoop command performs the whole stroke.
                self.dip();
                self.phase = Phase::Scoop;
            }
            Gesture::Lift => self.release(),
            Gesture::Pour if self.can_pour() => self.phase = Phase::Pour,
            Gesture::Pour => {}
        }
    }

    fn scraping(&self) -> bool {
        self.rim_travel.abs() >= SCRAPE_DISTANCE
    }

    // Called only at stirring depth, where the previous pivot and the new
    // aim are on the same plane. Ignore chords that cut across the bowl.
    fn follow_rim(&mut self, pose: Pose) -> bool {
        let from = pose.center.truncate();
        let to = self.pivot(pose).clamp_length_max(REACH);
        let at_wall = |p: Vec2| p.length_squared() >= RIM_START * RIM_START;
        if !at_wall(from) || !at_wall(to) || !at_wall(from.midpoint(to)) {
            self.rim_travel = 0.;
            return false;
        }

        // Count signed travel so small back-and-forth motions cancel.
        // Once scraping, keep the same grip through pauses and reversals.
        let arc = from.perp_dot(to).atan2(from.dot(to));
        if !self.scraping() {
            self.rim_travel += arc * REACH;
            if !self.scraping() {
                return false;
            }
        }

        // Both tangents are valid. Turn toward the nearer one in proportion
        // to the stroke, with at most one 30 Hz cursor sample of follow-through.
        let mut error = angle_delta(self.yaw, to.y.atan2(to.x));
        if error.abs() > std::f32::consts::FRAC_PI_2 {
            error -= std::f32::consts::PI.copysign(error);
        }
        let step = 3. * arc.abs();
        self.yaw += error.clamp(-step, step);
        let lead = YAW_RATE / 30.;
        self.yaw = pose.yaw + (self.yaw - pose.yaw).clamp(-lead, lead);
        true
    }

    fn orient(&mut self, pose: &mut Pose, camera_yaw: f32, dt: f32) {
        use Phase::*;
        let step = YAW_RATE * dt;
        if matches!(self.phase, Hover | Dipping)
            || (self.phase == Stir && !self.follow_rim(*pose))
            || (self.phase == Lifting && pose.center.z >= CLEAR_OF_RIM)
        {
            let delta = angle_delta(pose.yaw, camera_yaw + RIGHT_HAND);
            self.yaw = pose.yaw + delta.clamp(-step, step);
        }
        if self.phase == Leveling {
            let step = self.turn.min(2.8 * dt);
            self.yaw += step;
            self.turn -= step;
        }
        approach(&mut pose.yaw, self.yaw, step);
    }

    pub fn step(&mut self, pose: &mut Pose, dt: f32, camera_yaw: f32) {
        use Phase::*;
        self.orient(pose, camera_yaw, dt);

        match self.phase {
            Dipping | Stir | Scoop => {
                // Tip in place, then ease into the shallower stirring angle
                // as the lip enters the bowl. Keep tracking XY throughout.
                let above_rim = pose.center.z > SKILLET_RIM;
                let tipping = above_rim && (pose.pitch - TIP_PITCH).abs() > 0.03;
                if above_rim {
                    approach(&mut pose.pitch, TIP_PITCH, 9. * dt);
                } else {
                    let forward = Vec2::from_angle(pose.yaw).perp();
                    let tip =
                        (self.pivot(*pose).clamp_length_max(REACH) + forward * 0.027).length();
                    let edge = ((tip - 0.053) / 0.016).clamp(0., 1.);
                    let pitch = if self.phase == Scoop { -0.43 } else { -0.53 };
                    approach(&mut pose.pitch, pitch * (1. - edge), 2. * dt);
                }
                if !tipping {
                    let speed = if pose.center.z > 0.020 { 0.15 } else { 0.085 };
                    approach(&mut pose.center.z, DEPTH, speed * dt);
                }
                if (pose.center.z - DEPTH).abs() < 1e-6 {
                    if self.phase == Dipping {
                        self.phase = Stir;
                    } else if self.phase == Scoop {
                        // Lift out of a scrape without sweeping through the wall.
                        self.turn = if self.scraping() { 0. } else { 0.65 };
                        self.yaw = pose.yaw;
                        self.phase = Leveling;
                    }
                }
            }
            Leveling => {
                // Roll the lip through the food around the cursor. Start
                // leveling partway through the turn, then lift.
                if self.turn < 0.25 {
                    approach(&mut pose.pitch, 0., 1.8 * dt);
                }
                if self.turn <= 0. && pose.pitch.abs() < 1e-5 {
                    self.phase = Lifting;
                }
            }
            Lifting | Hover | Pour => {
                let height = self.hover_height(*pose);
                // Keep the scoop level through pickup. Once raised, let the
                // load creep down the steel under gravity.
                let (pitch, rate) = match self.phase {
                    Pour if pose.center.z >= 0.060 => (-1.95, 2.),
                    Hover if pose.pitch < REST_PITCH => (REST_PITCH, 2.),
                    Hover => (REST_PITCH, 0.9),
                    _ => (0., 2.),
                };
                approach(&mut pose.pitch, pitch, rate * dt);
                let speed = if self.phase == Hover { 0.14 } else { 0.060 };
                approach(&mut pose.center.z, height, speed * dt);
                if self.phase == Lifting && (pose.center.z - height).abs() < 1e-6 {
                    self.hover();
                }
            }
        }

        // Retain the nominal pivot for rim steering. The GPU repeats
        // this projection with the actual motor pose during contact.
        let next = self
            .pivot(*pose)
            .clamp_length_max(spoon_reach(pose.center.z));
        pose.center.x = next.x;
        pose.center.y = next.y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::bowl::{AIR_REACH, handle_grip};

    fn tick(a: &mut Assisted, p: &mut Pose, count: u32, hz: u32, yaw: f32) {
        for _ in 0..count {
            a.step(p, 1. / hz as f32, yaw);
        }
    }

    fn hovering() -> (Assisted, Pose) {
        let mut p = Pose::default();
        let mut a = Assisted::new(p);
        a.aim = Vec2::ZERO;
        tick(&mut a, &mut p, 400, 400, 0.);
        (a, p)
    }

    #[test]
    fn every_phase_tracks_the_cursor_in_one_tick_without_a_release_offset() {
        use Phase::*;
        for hz in [60, 400, 1000] {
            let (mut a, mut p) = hovering();
            for phase in [Hover, Dipping, Stir, Scoop, Leveling, Lifting, Pour] {
                for x in [-0.04, 0.04, -0.04] {
                    a.phase = phase;
                    p.center.z = if matches!(phase, Stir | Scoop | Leveling) {
                        DEPTH
                    } else {
                        MIN_HOVER
                    };
                    a.aim = Vec2::new(x, 0.005);
                    a.step(&mut p, 1. / hz as f32, 0.);
                    assert_eq!(p.center.truncate(), a.aim, "{phase:?}");
                }
            }
        }
    }

    #[test]
    fn stationary_press_preserves_heading_at_different_hover_heights() {
        for hz in [60, 400, 1000] {
            for ray in [Vec2::ZERO, -Vec2::Y] {
                for aim in [
                    Vec2::ZERO,
                    Vec2::Y * 0.038,
                    Vec2::X * REACH,
                    Vec2::splat(0.032),
                ] {
                    let (mut a, mut p) = hovering();
                    a.ray = Some(ray);
                    a.aim = aim;
                    tick(&mut a, &mut p, hz, hz, 0.);
                    let yaw = p.yaw;
                    assert!(angle_delta(yaw, RIGHT_HAND).abs() < 1e-5);
                    a.dip();
                    for _ in 0..hz {
                        a.step(&mut p, 1. / hz as f32, 0.);
                        assert!(angle_delta(yaw, p.yaw).abs() < 1e-5, "{ray:?} {aim:?}");
                    }
                    assert_eq!(a.phase, Phase::Stir);
                }
            }
        }
    }

    #[test]
    fn click_tips_before_descending_even_at_the_rim() {
        let outward = Vec2::from_angle(RIGHT_HAND).perp();
        for hz in [60, 400, 1000] {
            for aim in [Vec2::ZERO, outward * 0.058] {
                let (mut a, mut p) = hovering();
                let height = p.center.z;
                a.aim = aim;
                a.dip();
                for _ in 0..hz / 10 {
                    let before = p.pitch;
                    a.step(&mut p, 1. / hz as f32, 0.);
                    assert!(p.pitch <= before);
                    if before > REST_PITCH + 0.9 * (TIP_PITCH - REST_PITCH) {
                        assert_eq!(p.center.z, height);
                    }
                }
                assert!(p.center.z < height && p.pitch == TIP_PITCH);
                tick(&mut a, &mut p, hz / 10, hz, 0.);
                assert!(p.pitch < -0.6);
            }
        }
    }

    #[test]
    #[ignore = "native GPU"]
    fn motor_nearly_finishes_tilting_before_the_first_drop() {
        use sim_core::bowl::{Bowl, Config, Controls};

        let (_, d, q) = pollster::block_on(sim_core::headless_device()).unwrap();
        let sim = Bowl::new(&d, Config::for_hz(400).unwrap());
        let (mut a, mut p) = hovering();
        let step = |pose| {
            sim.controls(
                &q,
                Controls {
                    pose,
                    direct_xy: true,
                    ..Default::default()
                },
            );
            let mut encoder = d.create_command_encoder(&Default::default());
            sim.tick(&mut encoder);
            q.submit(Some(encoder.finish()));
        };
        // The GPU starts with the seed spoon angle. Let it reach hover.
        for _ in 0..240 {
            step(p);
        }
        let (_, start) = sim.read(&d, &q).unwrap();
        assert!((start[2] - p.center.z).abs() < 1e-6);
        assert!((start[3] - REST_PITCH).abs() < 0.001);
        a.dip();
        for _ in 0..40 {
            a.step(&mut p, 1. / 400., 0.);
            step(p);
            let (_, motor) = sim.read(&d, &q).unwrap();
            if motor[2] < start[2] - 1e-6 {
                assert!(motor[3] <= REST_PITCH + 0.9 * (TIP_PITCH - REST_PITCH));
                return;
            }
        }
        panic!("spoon did not start descending within 100 ms");
    }

    #[test]
    fn early_release_at_any_point_in_the_dip_returns_to_hover() {
        for hz in [60, 400, 1000] {
            let (mut a, mut p) = hovering();
            let height = p.center.z;
            a.dip();
            let mut ticks = 0;
            while a.phase == Phase::Dipping {
                assert!(ticks < hz);
                let mut cancelled = Assisted { ..a };
                let mut q = p;
                cancelled.release();
                assert_eq!(cancelled.phase, Phase::Hover);
                let z = q.center.z;
                cancelled.step(&mut q, 1. / hz as f32, 0.);
                assert!(q.center.z >= z);
                tick(&mut cancelled, &mut q, hz * 4 / 5, hz, 0.);
                assert_eq!(q.center.z, height);
                assert_eq!(q.pitch, REST_PITCH);
                assert_eq!(q.center.truncate(), Vec2::ZERO);
                a.step(&mut p, 1. / hz as f32, 0.);
                ticks += 1;
                if ticks == hz / 10 {
                    assert!(p.pitch < -0.5 && p.center.z < height);
                }
            }
            assert_eq!(a.phase, Phase::Stir);
            assert_eq!(p.center.z, DEPTH);
            a.release();
            assert_eq!(a.phase, Phase::Scoop);
        }
    }

    #[test]
    fn cursor_tracks_handle_while_hovering_stirring_and_after_release() {
        let (mut a, mut p) = hovering();
        let (width, height) = (1360, 850);
        for (yaw, tilt, zoom) in [(0., 0., 1.), (0.67, 0.96, 1.92), (3.5, 0.6, 2.5)] {
            let camera = Camera { yaw, tilt, zoom };
            let stir = Pose {
                center: glam::Vec3::Z * DEPTH,
                pitch: -0.53,
                yaw: yaw + RIGHT_HAND,
            };
            let project = |p| camera.matrix(1.6).project_point3(p).truncate();
            let grip = |p: Pose| p.center + p.rotation() * handle_grip();
            let projected = project(grip(stir));
            let cursor = [
                (1. + projected.x as f64) * 680.,
                (1. - projected.y as f64) * 425.,
            ];
            a.point(cursor, camera, width, height);
            tick(&mut a, &mut p, 800, 400, yaw);
            let before = p;
            assert_eq!(a.phase, Phase::Hover);
            assert!((MIN_HOVER..=MAX_HOVER).contains(&p.center.z));
            assert!(project(grip(p)).distance(projected) < 1e-5);
            assert_eq!(p.pitch, REST_PITCH);
            let screen_right = Vec2::from_angle(yaw);
            let handle = -Vec2::from_angle(p.yaw).perp();
            let upper_right = (screen_right + screen_right.perp()).normalize();
            assert!(handle.distance(upper_right) < 1e-5);
            a.dip();
            tick(&mut a, &mut p, 400, 400, yaw);
            assert!(project(grip(p)).distance(projected) < 1e-5);
            assert_eq!(p.center.z, DEPTH);
            a.release();
            tick(&mut a, &mut p, 1200, 400, yaw);
            assert_eq!(a.phase, Phase::Hover);
            assert!(p.center.distance(before.center) < 1e-5);
            assert!(project(grip(p)).distance(projected) < 1e-5);
            assert_eq!(p.pitch, REST_PITCH);
            assert!((-Vec2::from_angle(p.yaw).perp()).distance(upper_right) < 1e-5);
        }
    }

    #[test]
    #[ignore = "native GPU"]
    fn motor_keeps_the_grip_under_the_pointer_through_a_drag() {
        use sim_core::bowl::{Bowl, Config, Controls, skillet_camera};
        let (_, d, q) = pollster::block_on(sim_core::headless_device()).unwrap();
        let sim = Bowl::new(&d, Config::default());
        let camera = skillet_camera();
        let mut p = Pose::default();
        let mut a = Assisted::new(p);
        let matrix = camera.matrix(1.6);
        let dt = std::time::Duration::from_nanos(16_666_667);
        let mut checked = 0;
        for frame in 0..315 {
            if frame == 85 {
                a.dip();
            }
            if frame == 183 {
                a.release();
            }
            let x = 690. + 50. * ((frame as f64 - 140.) * 0.09).sin();
            let cursor = [x, 240.];
            a.point(cursor, camera, 1200, 750);
            a.step(&mut p, dt.as_secs_f32(), camera.yaw);
            let ray = a.grip().unwrap();
            let mut e = d.create_command_encoder(&Default::default());
            sim.advance_frame(
                &q,
                &mut e,
                Controls {
                    pose: p,
                    direct_xy: true,
                    grip: Some(ray),
                    ..Default::default()
                },
                dt,
            );
            q.submit(Some(e.finish()));
            let (_, m) = sim.read(&d, &q).unwrap();
            assert_eq!(m[27].to_bits(), 0);
            let actual = Pose {
                center: glam::Vec3::from_slice(&m),
                pitch: m[3],
                yaw: m[12],
            };
            let grip = actual.center + actual.rotation() * handle_grip();
            let projected = matrix.project_point3(grip);
            let px = Vec2::new(600. * (1. + projected.x), 375. * (1. - projected.y));
            let error = px.distance(Vec2::new(x as f32, 240.));
            if ray.pivot(actual).length() < spoon_reach(p.center.z) - 0.001 {
                assert!(error < 4., "frame {frame}, {error} px, {actual:?}");
                checked += 1;
            }
            if frame == 170 {
                assert!(m[2] < 0.02);
            }
        }
        assert!(checked > 200, "{checked} frames in reach");
        assert_eq!(a.phase, Phase::Hover);
    }

    #[test]
    fn one_drag_then_release_levels_lifts_and_tracks_the_cursor_without_a_button() {
        for hz in [60, 400, 1000] {
            let (mut a, mut p) = hovering();
            a.dip();
            tick(&mut a, &mut p, hz, hz, 0.);
            let forward = Vec2::from_angle(RIGHT_HAND).perp();
            a.aim = forward * 0.025;
            tick(&mut a, &mut p, hz, hz, 0.);
            assert_eq!(a.phase, Phase::Stir);
            a.release();
            tick(&mut a, &mut p, hz / 2, hz, 0.);
            assert!(p.pitch.abs() < 1e-5);
            assert_eq!(p.center.truncate(), a.aim);
            a.aim = Vec2::new(-0.020, -0.018);
            tick(&mut a, &mut p, hz * 2, hz, 0.);
            assert_eq!(a.phase, Phase::Hover);
            assert_eq!(p.center.z, MAX_HOVER);
            assert!((REST_PITCH..0.).contains(&p.pitch));
            tick(&mut a, &mut p, hz / 2, hz, 0.);
            assert_eq!(p.pitch, REST_PITCH);
            assert!(p.center.truncate().distance(a.aim) < 1e-6);
            a.command(Gesture::Pour);
            tick(&mut a, &mut p, hz, hz, 0.);
            assert!(p.pitch < -1.9);
            a.end_pour();
            tick(&mut a, &mut p, hz, hz, 0.);
            assert_eq!(p.pitch, REST_PITCH);
            a.dip();
            tick(&mut a, &mut p, hz, hz, 0.);
            assert!(p.center.truncate().distance(a.aim) < 1e-6);
            assert_eq!(a.phase, Phase::Stir);
        }
    }

    #[test]
    fn approaching_the_wall_and_small_movements_do_not_steer() {
        for hz in [60, 400, 1000] {
            let (mut a, mut p) = hovering();
            a.dip();
            tick(&mut a, &mut p, hz, hz, 0.);
            for i in 0..hz {
                // Stir a circle just inside the edge, then push straight out.
                a.aim = Vec2::from_angle(i as f32 / hz as f32) * 0.039;
                a.step(&mut p, 1. / hz as f32, 0.);
                assert_eq!(p.yaw, RIGHT_HAND);
            }
            for i in 0..hz {
                let radius = 0.039 + 0.015 * i as f32 / hz as f32;
                a.aim = Vec2::from_angle(1.) * radius;
                a.step(&mut p, 1. / hz as f32, 0.);
                assert_eq!(p.yaw, RIGHT_HAND);
            }
            for i in 0..hz {
                a.aim = Vec2::from_angle(1. + 0.06 * (i as f32 * 0.2).sin()) * REACH;
                a.step(&mut p, 1. / hz as f32, 0.);
                assert_eq!(p.yaw, RIGHT_HAND);
            }
            a.aim = -Vec2::Y * REACH;
            tick(&mut a, &mut p, hz, hz, 0.);
            assert_eq!(p.yaw, RIGHT_HAND);
        }
    }

    #[test]
    fn scraping_follows_the_wall_in_both_directions_then_relaxes_inward() {
        for hz in [60, 400, 1000] {
            let (mut a, mut p) = hovering();
            a.dip();
            tick(&mut a, &mut p, hz, hz, 0.);
            a.aim = -Vec2::Y * REACH;
            tick(&mut a, &mut p, hz, hz, 0.);
            for (tick, i) in (0..hz * 4).chain((0..hz * 4).rev()).enumerate() {
                a.aim = Vec2::from_angle(2. * i as f32 / hz as f32).rotate(-Vec2::Y) * REACH;
                let yaw = p.yaw;
                a.step(&mut p, 1. / hz as f32, 0.);
                assert!((yaw - p.yaw).abs() <= 3. / hz as f32);
                if tick < hz as usize / 2 {
                    continue; // Allow time to turn into the first pass.
                }
                let fwd = Vec2::from_angle(p.yaw).perp();
                let radial = p.center.truncate().normalize();
                assert!(fwd.dot(radial).abs() < 1e-4);
                assert!(fwd.dot(radial.perp()) < -0.999);
            }
            a.aim = Vec2::ZERO;
            tick(&mut a, &mut p, hz * 2, hz, 0.);
            assert!(angle_delta(p.yaw, RIGHT_HAND).abs() < 1e-5);
        }
    }

    #[test]
    fn release_after_scraping_keeps_the_grip_for_pickup_then_returns_to_hover() {
        for side in [-1., 1.] {
            let (mut a, mut p) = hovering();
            a.aim = Vec2::from_angle(0.6) * (side * REACH);
            a.dip();
            tick(&mut a, &mut p, 400, 400, 0.);
            for i in (0..60).rev() {
                // Pointer samples arrive less often than physics ticks.
                a.aim = Vec2::from_angle(i as f32 * 0.01) * (side * REACH);
                tick(&mut a, &mut p, 6, 400, 0.);
            }
            // At either side the nearer tangent points down the screen.
            // The opposite radial directions exercise both tangents.
            assert!(angle_delta(p.yaw, std::f32::consts::PI).abs() < 1e-5);
            a.release();
            for _ in 0..300 {
                a.step(&mut p, 1. / 400., 0.);
                assert_eq!(p.center.truncate(), a.aim);
                assert!(angle_delta(p.yaw, std::f32::consts::PI).abs() < 1e-5);
            }
            assert_eq!(a.phase, Phase::Lifting);
            tick(&mut a, &mut p, 800, 400, 0.);
            assert_eq!(a.phase, Phase::Hover);
            assert!(angle_delta(p.yaw, RIGHT_HAND).abs() < 1e-5);
        }
    }

    #[test]
    fn side_view_is_bounded_and_release_mid_turn_still_lifts() {
        let (mut a, mut p) = hovering();
        let cam = Camera {
            yaw: 0.,
            tilt: 1.53,
            zoom: 1.,
        };
        a.point([330., 330.], cam, 660, 660);
        let start = a.aim;
        a.point([330., 329.], cam, 660, 660);
        assert!((a.aim.y - start.y - 0.001).abs() < 1e-6);
        a.dip();
        tick(&mut a, &mut p, 400, 400, 0.);
        // Aim beyond even the extended airborne reach.
        a.point([1., 1.], cam, 660, 660);
        tick(&mut a, &mut p, 80, 400, 0.);
        assert!(p.center.truncate().length() <= REACH + 1e-6);
        a.release();
        tick(&mut a, &mut p, 1600, 400, 0.);
        assert_eq!(a.phase, Phase::Hover);
        assert!(p.center.y > 0.057);
        assert!((p.center.truncate().length() - AIR_REACH).abs() < 1e-6);
    }

    #[test]
    fn hover_has_the_same_controls_before_and_after_a_scoop() {
        let (mut a, mut p) = hovering();
        let initial = p;
        for _ in 0..2 {
            assert_eq!(a.phase, Phase::Hover);
            assert!(a.can_pour());
            a.command(Gesture::Pour);
            assert!(a.pouring());
            tick(&mut a, &mut p, 400, 400, 0.);
            assert!(p.pitch < -1.9);
            a.command(Gesture::Pour);
            tick(&mut a, &mut p, 400, 400, 0.);
            assert_eq!(a.phase, Phase::Hover);
            assert_eq!(p.pitch, initial.pitch);
            assert_eq!(p.center, initial.center);
            a.command(Gesture::Lift);
            assert_eq!(a.phase, Phase::Scoop);
            assert!(!a.can_pour());
            tick(&mut a, &mut p, 1600, 400, 0.);
            assert_eq!(a.phase, Phase::Hover);
            assert_eq!(p.pitch, initial.pitch);
            assert_eq!(p.center, initial.center);
        }
    }

    #[test]
    fn explicit_scoop_still_works_and_a_new_press_can_reverse_the_lift() {
        let (mut a, mut p) = hovering();
        a.command(Gesture::Lift);
        // Interrupt on the way up once the spoon has cleared the rim.
        for _ in 0..1200 {
            a.step(&mut p, 1. / 400., 0.);
            if a.phase == Phase::Lifting && p.center.z >= CLEAR_OF_RIM {
                break;
            }
        }
        assert_eq!(a.phase, Phase::Lifting);
        let before = p.center.z;
        a.dip();
        tick(&mut a, &mut p, 40, 400, 0.);
        assert!(p.center.z < before && p.pitch < -0.4);
        a.release();
        tick(&mut a, &mut p, 400, 400, 0.);
        assert_eq!(a.phase, Phase::Hover);
    }
}
