//! Turns discrete wheel notches into continuous zoom motion.
//!
//! Everything is in log space: a value of `ln(2)` means "twice as large", so
//! equal wheel movement always feels like an equal amount of zoom, and zooming
//! in and back out returns exactly to where it started.

/// Tunable feel of the zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// Log-zoom added by one slow wheel notch.
    pub per_notch: f64,
    /// Time in seconds that sets how soft the motion is. 0 disables smoothing.
    pub smoothing: f64,
    /// Extra gain when spinning fast: 0 = none, 1 = twice as far.
    pub acceleration: f64,
}

impl Default for Feel {
    fn default() -> Self {
        Self {
            per_notch: 0.16,
            smoothing: 0.045,
            acceleration: 0.8,
        }
    }
}

/// Notches per second below which there is no acceleration.
const SLOW_RATE: f64 = 8.0;
/// Notches per second at which acceleration is at its maximum.
const FAST_RATE: f64 = 30.0;
/// Remaining log-zoom that is too small to see.
const SETTLED: f64 = 0.0004;

/// A critically damped follower: it starts softly, never overshoots, and gives
/// the same path whatever the frame rate, because each step is solved exactly.
#[derive(Clone, Debug)]
pub struct Motion {
    feel: Feel,
    /// Log-zoom still to be delivered.
    remaining: f64,
    /// Current speed, log-zoom per second.
    velocity: f64,
    last_wheel: Option<f64>,
}

impl Motion {
    pub fn new(feel: Feel) -> Self {
        Self {
            feel,
            remaining: 0.0,
            velocity: 0.0,
            last_wheel: None,
        }
    }

    /// Adds wheel movement. `notches` is positive for zooming in and may be
    /// fractional (high-resolution wheels); `now` is in seconds.
    pub fn wheel(&mut self, notches: f64, now: f64) {
        if notches == 0.0 || !notches.is_finite() {
            return;
        }
        // Rate, not interval, so high-resolution wheels accelerate the same way.
        let rate = match self.last_wheel {
            Some(last) => notches.abs() / (now - last).max(0.001),
            None => 0.0,
        };
        self.last_wheel = Some(now);
        let fast = ((rate - SLOW_RATE) / (FAST_RATE - SLOW_RATE)).clamp(0.0, 1.0);
        let step = notches * self.feel.per_notch * (1.0 + self.feel.acceleration * fast);

        // On a change of direction, obey the hand at once instead of first
        // finishing the old movement.
        if self.remaining * step < 0.0 {
            self.remaining = 0.0;
            self.velocity = 0.0;
        }
        self.remaining += step;
    }

    /// Advances by `dt` seconds and returns the log-zoom to apply now.
    pub fn step(&mut self, dt: f64) -> f64 {
        if self.remaining == 0.0 {
            return 0.0;
        }
        if self.feel.smoothing <= 0.0 {
            return self.finish();
        }
        let omega = 1.0 / self.feel.smoothing;
        let decay = (-omega * dt).exp();
        // x = position relative to the target, which is -remaining.
        let x = -self.remaining;
        let c = self.velocity + omega * x;
        let next = (x + c * dt) * decay;
        self.velocity = (self.velocity - omega * c * dt) * decay;

        if next.abs() < SETTLED {
            return self.finish();
        }
        self.remaining = -next;
        next - x
    }

    pub fn is_settled(&self) -> bool {
        self.remaining == 0.0
    }

    pub fn is_zooming_in(&self) -> bool {
        self.remaining > 0.0
    }

    pub fn stop(&mut self) {
        self.remaining = 0.0;
        self.velocity = 0.0;
        self.last_wheel = None;
    }

    fn finish(&mut self) -> f64 {
        self.velocity = 0.0;
        std::mem::take(&mut self.remaining)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(motion: &mut Motion, dt: f64) -> Vec<f64> {
        let mut out = vec![];
        while !motion.is_settled() {
            out.push(motion.step(dt));
            assert!(out.len() < 10_000, "never settles");
        }
        out
    }

    #[test]
    fn delivers_exactly_what_the_wheel_asked_for() {
        let feel = Feel::default();
        let mut m = Motion::new(feel);
        m.wheel(1.0, 0.0);
        let total: f64 = run(&mut m, 0.008).iter().sum();
        assert!((total - feel.per_notch).abs() < 1e-9);
    }

    #[test]
    fn starts_softly_and_never_overshoots() {
        let mut m = Motion::new(Feel::default());
        m.wheel(1.0, 0.0);
        let steps = run(&mut m, 0.004);
        let peak = steps.iter().cloned().fold(0.0, f64::max);
        assert!(steps[0] < peak * 0.5, "first step should not be a jump");
        assert!(steps.iter().all(|s| *s >= 0.0), "must not move backwards");
    }

    #[test]
    fn same_path_at_any_frame_rate() {
        let at = |dt: f64, n: usize| {
            let mut m = Motion::new(Feel::default());
            m.wheel(1.0, 0.0);
            (0..n).map(|_| m.step(dt)).sum::<f64>()
        };
        assert!((at(0.002, 24) - at(0.016, 3)).abs() < 1e-9);
    }

    #[test]
    fn in_then_out_cancels() {
        let mut m = Motion::new(Feel::default());
        m.wheel(1.0, 0.0);
        let a: f64 = run(&mut m, 0.008).iter().sum();
        m.wheel(-1.0, 1.0);
        let b: f64 = run(&mut m, 0.008).iter().sum();
        assert!((a + b).abs() < 1e-9);
    }

    #[test]
    fn reversing_takes_effect_immediately() {
        let mut m = Motion::new(Feel::default());
        m.wheel(3.0, 0.0);
        m.step(0.008);
        m.wheel(-1.0, 0.5);
        assert!(m.step(0.008) < 0.0);
    }

    #[test]
    fn fast_spinning_goes_further() {
        let total = |gap: f64| {
            let mut m = Motion::new(Feel::default());
            for i in 0..5 {
                m.wheel(1.0, i as f64 * gap);
            }
            run(&mut m, 0.008).iter().sum::<f64>()
        };
        assert!(total(0.02) > total(0.3) * 1.4);
    }

    #[test]
    fn high_resolution_wheel_matches_a_normal_one() {
        let total = |parts: usize| {
            let mut m = Motion::new(Feel::default());
            for i in 0..parts {
                m.wheel(1.0 / parts as f64, i as f64 * 0.2 / parts as f64);
            }
            run(&mut m, 0.008).iter().sum::<f64>()
        };
        assert!((total(1) - total(8)).abs() < 1e-9);
    }

    #[test]
    fn no_smoothing_is_immediate() {
        let mut m = Motion::new(Feel {
            smoothing: 0.0,
            ..Feel::default()
        });
        m.wheel(1.0, 0.0);
        assert_eq!(m.step(0.008), Feel::default().per_notch);
        assert!(m.is_settled());
    }
}
