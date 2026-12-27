//! Moves two virtual fingers so that they pinch by the amount [`Motion`] asks.
//!
//! The fingers only have a limited pad to move on. When they run out of room
//! they are lifted, put down again and carry on, as a hand does on a touchpad.

use super::motion::{Feel, Motion};

/// How far apart the two fingers may be, in the units of the injected device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub min: f64,
    pub max: f64,
}

/// One report of the two fingers. The number is the distance between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Frame {
    Down(f64),
    Move(f64),
    Up,
}

/// Position on screen, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// Fingers stay down this long after the last movement, so that a slow series
/// of notches is one single gesture.
const HOLD: f64 = 0.20;
/// Pause between lifting the fingers and putting them down again.
const LIFTED: f64 = 0.016;
/// Largest log-zoom in a single report, so catching up never looks like a jump.
const MAX_STEP: f64 = 0.10;
/// The gesture restarts at the cursor once it has moved this many pixels.
const MOVED: i32 = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Idle,
    Lifted {
        wait: f64,
    },
    Down {
        span: f64,
        reach: Reach,
        at: Point,
        still: f64,
    },
}

pub struct Gesture {
    motion: Motion,
    /// Zoom that is due but not yet shown by the fingers.
    owed: f64,
    state: State,
}

impl Gesture {
    pub fn new(feel: Feel) -> Self {
        Self {
            motion: Motion::new(feel),
            owed: 0.0,
            state: State::Idle,
        }
    }

    pub fn wheel(&mut self, notches: f64, now: f64) {
        self.motion.wheel(notches, now);
        // A change of direction drops what the old direction still owes.
        if self.owed != 0.0 && (self.owed > 0.0) != self.motion.is_zooming_in() {
            self.owed = 0.0;
        }
    }

    /// True while [`tick`](Self::tick) has to be called regularly.
    pub fn is_active(&self) -> bool {
        self.has_work() || self.state != State::Idle
    }

    fn has_work(&self) -> bool {
        self.owed != 0.0 || !self.motion.is_settled()
    }

    /// Advances by `dt` seconds. `reach` tells how much room the fingers have
    /// at a position and is asked each time they are put down.
    pub fn tick(
        &mut self,
        dt: f64,
        cursor: Point,
        reach: impl Fn(Point) -> Reach,
    ) -> Option<Frame> {
        self.owed += self.motion.step(dt);
        match self.state {
            State::Idle => self.put_down(cursor, reach),
            State::Lifted { wait } if wait > dt => {
                self.state = State::Lifted { wait: wait - dt };
                None
            }
            State::Lifted { .. } => self.put_down(cursor, reach),
            State::Down { at, still, .. } => {
                let moved = (cursor.x - at.x).abs().max((cursor.y - at.y).abs()) > MOVED;
                if moved || (!self.has_work() && still >= HOLD) {
                    return Some(self.lift());
                }
                self.pinch(dt)
            }
        }
    }

    /// Ends everything now. Returns the report that lifts the fingers, if down.
    pub fn cancel(&mut self) -> Option<Frame> {
        self.motion.stop();
        self.owed = 0.0;
        let down = matches!(self.state, State::Down { .. });
        self.state = State::Idle;
        down.then_some(Frame::Up)
    }

    fn put_down(&mut self, cursor: Point, reach: impl Fn(Point) -> Reach) -> Option<Frame> {
        if !self.has_work() {
            self.state = State::Idle;
            return None;
        }
        let reach = reach(cursor);
        // The spring starts from rest, so `owed` can still be zero here.
        let zoom_in = if self.owed != 0.0 {
            self.owed > 0.0
        } else {
            self.motion.is_zooming_in()
        };
        // Most of the room ahead, a little behind for a change of direction.
        let back = (reach.max / reach.min).powf(0.15);
        let span = if zoom_in {
            reach.min * back
        } else {
            reach.max / back
        };
        self.state = State::Down {
            span,
            reach,
            at: cursor,
            still: 0.0,
        };
        Some(Frame::Down(span))
    }

    fn pinch(&mut self, dt: f64) -> Option<Frame> {
        let State::Down {
            span, reach, still, ..
        } = &mut self.state
        else {
            return None;
        };
        if self.owed == 0.0 {
            *still += dt;
            // Resting fingers keep reporting, as on a real touchpad.
            return Some(Frame::Move(*span));
        }
        let room = if self.owed > 0.0 {
            (reach.max / *span).ln()
        } else {
            (reach.min / *span).ln()
        };
        if room.abs() < 1e-6 {
            return Some(self.lift());
        }
        let limit = room.abs().min(MAX_STEP);
        let step = self.owed.clamp(-limit, limit);
        *span *= step.exp();
        *still = 0.0;
        self.owed -= step;
        if self.owed.abs() < 1e-9 {
            self.owed = 0.0;
        }
        Some(Frame::Move(*span))
    }

    fn lift(&mut self) -> Frame {
        self.state = State::Lifted { wait: LIFTED };
        Frame::Up
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAD: Reach = Reach {
        min: 1500.0,
        max: 8500.0,
    };
    const HERE: Point = Point { x: 100, y: 100 };
    const DT: f64 = 0.008;

    fn run(g: &mut Gesture) -> Vec<Frame> {
        let mut out = vec![];
        let mut ticks = 0;
        while g.is_active() {
            out.extend(g.tick(DT, HERE, |_| PAD));
            ticks += 1;
            assert!(ticks < 10_000, "never ends");
        }
        out
    }

    /// Checks the frames form valid gestures and returns the total log-zoom.
    fn zoom(frames: &[Frame], reach: Reach) -> f64 {
        let (mut span, mut total) = (None, 0.0);
        for f in frames {
            match *f {
                Frame::Down(s) => {
                    assert!(span.is_none(), "down while down");
                    span = Some(s);
                }
                Frame::Move(s) => {
                    let old: f64 = span.expect("move while up");
                    total += (s / old).ln();
                    span = Some(s);
                }
                Frame::Up => assert!(span.take().is_some(), "up while up"),
            }
            if let Some(s) = span {
                assert!(
                    s >= reach.min - 0.01 && s <= reach.max + 0.01,
                    "off the pad: {s}"
                );
            }
        }
        assert!(span.is_none(), "fingers left down");
        total
    }

    fn plain() -> Feel {
        Feel {
            acceleration: 0.0,
            ..Feel::default()
        }
    }

    #[test]
    fn one_notch_is_one_clean_gesture() {
        for dir in [1.0, -1.0] {
            let mut g = Gesture::new(plain());
            g.wheel(dir, 0.0);
            let frames = run(&mut g);
            assert_eq!(
                frames
                    .iter()
                    .filter(|f| matches!(f, Frame::Down(_)))
                    .count(),
                1
            );
            assert!((zoom(&frames, PAD) - dir * plain().per_notch).abs() < 1e-6);
        }
    }

    #[test]
    fn long_zoom_regrips_without_losing_any() {
        for dir in [1.0, -1.0] {
            let mut g = Gesture::new(plain());
            g.wheel(dir * 40.0, 0.0);
            let frames = run(&mut g);
            assert!(frames.iter().filter(|f| **f == Frame::Up).count() > 1);
            assert!((zoom(&frames, PAD) - dir * 40.0 * plain().per_notch).abs() < 1e-6);
        }
    }

    #[test]
    fn slow_notches_share_one_gesture() {
        let mut g = Gesture::new(plain());
        let mut frames = vec![];
        for i in 0..5 {
            g.wheel(1.0, i as f64 * 0.15);
            for _ in 0..19 {
                frames.extend(g.tick(DT, HERE, |_| PAD));
            }
        }
        assert!(!frames.contains(&Frame::Up));
        frames.extend(run(&mut g));
        zoom(&frames, PAD);
    }

    #[test]
    fn moving_the_mouse_restarts_at_the_new_place() {
        let mut g = Gesture::new(plain());
        g.wheel(3.0, 0.0);
        let mut frames = vec![];
        for _ in 0..4 {
            frames.extend(g.tick(DT, HERE, |_| PAD));
        }
        let asked = std::cell::Cell::new(Point::default());
        let there = Point { x: 400, y: 100 };
        while g.is_active() {
            frames.extend(g.tick(DT, there, |p| {
                asked.set(p);
                PAD
            }));
        }
        assert_eq!(asked.get(), there);
        assert!((zoom(&frames, PAD) - 3.0 * plain().per_notch).abs() < 1e-6);
    }

    #[test]
    fn no_single_report_jumps() {
        let mut g = Gesture::new(Feel {
            smoothing: 0.0,
            ..plain()
        });
        g.wheel(10.0, 0.0);
        let mut last = 0.0;
        for f in run(&mut g) {
            match f {
                Frame::Down(s) => last = s,
                Frame::Move(s) => {
                    assert!((s / last).ln().abs() <= MAX_STEP + 1e-9);
                    last = s;
                }
                Frame::Up => {}
            }
        }
    }

    #[test]
    fn inverted_wheel_loses_nothing() {
        let feel = Feel {
            per_notch: -0.16,
            ..plain()
        };
        let mut g = Gesture::new(feel);
        let mut frames = vec![];
        for i in 0..20 {
            g.wheel(1.0, i as f64 * 0.016);
            frames.extend(g.tick(DT, HERE, |_| PAD));
            frames.extend(g.tick(DT, HERE, |_| PAD));
        }
        frames.extend(run(&mut g));
        assert!((zoom(&frames, PAD) + 20.0 * 0.16).abs() < 1e-6);
    }

    #[test]
    fn cancel_lifts_the_fingers() {
        let mut g = Gesture::new(plain());
        g.wheel(3.0, 0.0);
        g.tick(DT, HERE, |_| PAD);
        assert_eq!(g.cancel(), Some(Frame::Up));
        assert!(!g.is_active());
        assert_eq!(g.cancel(), None);
    }

    #[test]
    fn idle_does_nothing() {
        let mut g = Gesture::new(plain());
        assert_eq!(g.tick(DT, HERE, |_| PAD), None);
        assert!(!g.is_active());
    }
}
