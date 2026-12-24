//! How a sheet moves: the hand that lifts it, its weight, and the air under it.

use super::sheet::Pose;

/// Longest step of the simulation, in seconds. Fine enough to be the same at any frame rate.
const STEP: f32 = 1.0 / 480.0;
/// How far the edge runs ahead while a hand pulls it.
const PULLED: f32 = 0.46;
/// How far it trails once the sheet falls through the air.
const FALLING: f32 = -0.20;
/// A flick at this speed, in turns per second, decides where the sheet goes.
const FLICK: f32 = 0.55;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    Paper,
    /// Paper that does not bend, for those who prefer it.
    Card,
    /// A cover: heavy and rigid.
    Board,
}

/// The point of the sheet between the fingers, and where they are.
#[derive(Debug, Clone, Copy)]
struct Grip {
    /// From the spine, 0 to 1.
    s: f32,
    x: f32,
    /// From the top of the page, 0 to 1.
    y: f32,
}

/// A sheet between the two sides of the book.
#[derive(Debug, Clone)]
pub struct Flight {
    pose: Pose,
    speed: f32,
    bend_speed: f32,
    twist_speed: f32,
    material: Material,
    /// Whether it goes to the left.
    leftwards: bool,
    grip: Option<Grip>,
    /// No two sheets are turned in exactly the same way.
    habit: f32,
}

impl Flight {
    /// A sheet that turns by itself. `habit`, from -1 to 1, varies the movement a little.
    pub fn turning(material: Material, leftwards: bool, habit: f32) -> Self {
        let mut flight = Self {
            pose: Pose { progress: if leftwards { 0.0 } else { 1.0 }, bend: 0.0, twist: 0.0 },
            speed: 0.0,
            bend_speed: 0.0,
            twist_speed: 0.0,
            material,
            leftwards,
            grip: None,
            habit: habit.clamp(-1.0, 1.0),
        };
        // Lying flat, its curl does not show yet.
        (flight.pose.bend, flight.pose.twist) = flight.held_shape(1.0);
        flight
    }

    /// A sheet that lies on a side, and is not about to leave it.
    pub fn landed(material: Material, left: bool) -> Self {
        let mut flight = Self::turning(material, left, 0.0);
        flight.pose.progress = if left { 1.0 } else { 0.0 };
        flight
    }

    /// Takes the sheet at a point, `x` page widths from the spine and `y` down the page.
    pub fn grab(&mut self, x: f32, y: f32) {
        // Close to the spine there is nothing to hold.
        self.grip = Some(Grip { s: x.abs().clamp(0.55, 1.0), x, y: y.clamp(0.0, 1.0) });
    }

    pub fn pull(&mut self, x: f32, y: f32) {
        if let Some(grip) = &mut self.grip {
            (grip.x, grip.y) = (x, y.clamp(0.0, 1.0));
        }
    }

    /// Lets go. A flick decides, otherwise the sheet falls on the nearest side.
    pub fn release(&mut self) {
        if self.grip.take().is_some() {
            self.leftwards =
                if self.speed.abs() > FLICK { self.speed > 0.0 } else { self.pose.progress > 0.5 };
        }
    }

    /// Sends the sheet to a side.
    pub fn send(&mut self, leftwards: bool) {
        self.grip = None;
        self.leftwards = leftwards;
    }

    pub fn pose(&self) -> Pose {
        self.pose
    }

    pub fn leftwards(&self) -> bool {
        self.leftwards
    }

    pub fn is_held(&self) -> bool {
        self.grip.is_some()
    }

    pub fn has_landed(&self) -> bool {
        self.grip.is_none() && self.pose.progress == if self.leftwards { 1.0 } else { 0.0 }
    }

    /// Whether waiting would change nothing.
    pub fn is_still(&self) -> bool {
        let still = self.speed.abs() + self.bend_speed.abs() + self.twist_speed.abs() < 1e-3;
        self.has_landed() || (self.is_held() && still)
    }

    /// Keeps the sheet between two others, which it cannot go through.
    pub fn confine(&mut self, low: f32, high: f32) {
        let free = self.pose.progress;
        self.pose.progress = free.clamp(low, high.max(low));
        if self.pose.progress != free {
            self.speed *= 0.5;
        }
    }

    pub fn advance(&mut self, seconds: f32) {
        // A cover is heavier than a sheet.
        let slow = self.material == Material::Board && self.grip.is_none();
        let seconds = if slow { seconds * 0.85 } else { seconds };
        let steps = (seconds / STEP).ceil().max(1.0);
        let dt = seconds / steps;
        // The pointer only moves between frames.
        let wanted = self.grip.map(|grip| self.pose.reaching(grip.s, grip.y, grip.x));
        for _ in 0..steps as usize {
            match wanted {
                Some(wanted) => self.follow(wanted, dt),
                None => self.fall(dt),
            }
            if self.has_landed() {
                break;
            }
        }
    }

    /// Bend and twist given by a hand that pulls the sheet leftwards (1) or rightwards (-1).
    fn held_shape(&self, side: f32) -> (f32, f32) {
        if self.material != Material::Paper {
            return (0.0, 0.0);
        }
        // The corner nearest to the hand comes first. Without one, that is the bottom one.
        let lead = self.grip.map_or(0.72 + 0.28 * self.habit, |grip| (grip.y - 0.5) * 2.0);
        let side = if self.leftwards { side } else { -side };
        (side * PULLED, side * 0.17 * lead)
    }

    fn follow(&mut self, wanted: f32, dt: f32) {
        spring(&mut self.pose.progress, &mut self.speed, wanted, 30.0, dt);
        self.pose.progress = self.pose.progress.clamp(0.0, 1.0);
        let (bend, twist) = self.held_shape(1.0);
        spring(&mut self.pose.bend, &mut self.bend_speed, bend, 12.0, dt);
        spring(&mut self.pose.twist, &mut self.twist_speed, twist, 9.0, dt);
    }

    fn fall(&mut self, dt: f32) {
        let side = if self.leftwards { 1.0 } else { -1.0 };
        // From here on, 0 is where it comes from and 1 where it goes.
        let done = if self.leftwards { self.pose.progress } else { 1.0 - self.pose.progress };
        let speed = self.speed * side;

        // The hand lets go once the sheet falls by itself.
        let hand = 12.0 * (1.0 - smooth((done - 0.35) / 0.4)) + 1.5;
        // Lying down pulls it back, past the top pulls it on.
        let weight = -6.0 * (std::f32::consts::PI * done).cos();
        // Air resists, and most of all when it has to leave from under the sheet.
        let cushion = 1.6 / (1.0 - done + 0.03);
        let air = 2.4 + cushion * smooth((done - 0.5) / 0.5);
        self.speed += side * (hand + weight - air * speed) * dt;
        self.pose.progress += self.speed * dt;
        let landed = if self.leftwards { 1.0 } else { 0.0 };
        if (landed - self.pose.progress) * side < 1e-3 {
            self.pose.progress = landed;
            (self.speed, self.bend_speed, self.twist_speed) = (0.0, 0.0, 0.0);
            return;
        }

        if self.material == Material::Paper {
            // Pulled by its edge at first, then the edge drags through the air behind it.
            let falling = smooth((done - 0.25) / 0.35);
            let (bend, twist) = self.held_shape(1.0);
            let trailing = side * FALLING * (speed / 2.0).clamp(0.0, 1.3);
            let bend = bend + (trailing - bend) * falling;
            spring(&mut self.pose.bend, &mut self.bend_speed, bend, 17.0, dt);
            let twist = twist * (1.0 - 1.25 * falling);
            spring(&mut self.pose.twist, &mut self.twist_speed, twist, 11.0, dt);
        }
    }
}

/// Moves a value towards another without passing it, keeping the speed it has.
fn spring(value: &mut f32, speed: &mut f32, target: f32, stiffness: f32, dt: f32) {
    *speed += ((target - *value) * stiffness - 2.0 * *speed) * stiffness * dt;
    *value += *speed * dt;
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    fn fly(flight: &mut Flight, frame: f32) -> Vec<Pose> {
        let mut poses = vec![flight.pose()];
        while !flight.has_landed() {
            flight.advance(frame);
            poses.push(flight.pose());
            assert!(poses.len() < 600, "it never lands");
        }
        poses
    }

    #[test]
    fn a_sheet_lands_softly_in_less_than_a_second() {
        for material in [Material::Paper, Material::Card, Material::Board] {
            for leftwards in [true, false] {
                let mut flight = Flight::turning(material, leftwards, 0.3);
                let poses = fly(&mut flight, FRAME);
                let seconds = poses.len() as f32 * FRAME;
                assert!((0.55..1.0).contains(&seconds), "{material:?} {seconds}");
                let speeds: Vec<_> =
                    poses.windows(2).map(|w| (w[1].progress - w[0].progress).abs()).collect();
                let fastest = speeds.iter().copied().fold(0.0, f32::max);
                assert!(speeds[0] < fastest / 4.0, "it starts from rest");
                assert!(speeds[speeds.len() - 2] < fastest / 4.0, "it does not slam");
                let bump = speeds.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
                assert!(bump < fastest / 3.0, "{material:?} jumps");
            }
        }
    }

    #[test]
    fn both_ways_mirror_each_other() {
        let left = fly(&mut Flight::turning(Material::Paper, true, 0.0), FRAME);
        let right = fly(&mut Flight::turning(Material::Paper, false, 0.0), FRAME);
        assert_eq!(left.len(), right.len());
        for (a, b) in left.iter().zip(&right) {
            assert!((a.progress - (1.0 - b.progress)).abs() < 1e-3);
            assert!((a.bend + b.bend).abs() < 1e-3);
        }
    }

    #[test]
    fn the_movement_does_not_depend_on_the_frame_rate() {
        let at = |frame: f32, count: usize| {
            let mut flight = Flight::turning(Material::Paper, true, 0.0);
            (0..count).for_each(|_| flight.advance(frame));
            flight.pose()
        };
        let (slow, fast) = (at(1.0 / 30.0, 12), at(1.0 / 120.0, 48));
        assert!((slow.progress - fast.progress).abs() < 0.01);
        assert!((slow.bend - fast.bend).abs() < 0.02);
    }

    #[test]
    fn the_edge_leads_while_it_is_lifted_and_trails_while_it_falls() {
        let poses = fly(&mut Flight::turning(Material::Paper, true, 0.0), FRAME);
        let near = |progress: f32| poses.iter().find(|pose| pose.progress >= progress).unwrap();
        assert!(near(0.2).bend > 0.3 && near(0.2).twist > 0.1);
        assert!(near(0.85).bend < 0.0);
    }

    #[test]
    fn a_released_sheet_keeps_the_speed_of_the_hand() {
        let mut flight = Flight::turning(Material::Paper, true, 0.0);
        flight.grab(0.95, 0.9);
        for step in 0..12 {
            flight.pull(0.95 - step as f32 * 0.06, 0.9);
            flight.advance(FRAME);
        }
        let speed = flight.speed;
        assert!(speed > FLICK);
        flight.release();
        assert!(flight.leftwards());
        flight.advance(FRAME);
        assert!((flight.speed - speed).abs() < speed * 0.35);
        fly(&mut flight, FRAME);
    }

    #[test]
    fn a_sheet_in_the_air_can_be_sent_back_and_is_stopped_by_others() {
        let mut flight = Flight::turning(Material::Paper, true, 0.0);
        while flight.pose().progress < 0.6 {
            flight.advance(FRAME);
        }
        flight.confine(0.0, 0.5);
        assert_eq!(flight.pose().progress, 0.5);
        flight.send(false);
        let poses = fly(&mut flight, FRAME);
        assert_eq!(poses.last().unwrap().progress, 0.0);
    }

    #[test]
    fn a_sheet_held_still_falls_on_the_nearest_side() {
        for (x, leftwards) in [(0.6, false), (-0.6, true)] {
            let mut flight = Flight::turning(Material::Paper, true, 0.0);
            flight.grab(0.95, 0.5);
            flight.pull(x, 0.5);
            (0..90).for_each(|_| flight.advance(FRAME));
            assert!(flight.is_still() && flight.is_held() && !flight.has_landed());
            flight.release();
            assert_eq!(flight.leftwards(), leftwards);
            fly(&mut flight, FRAME);
        }
    }
}
