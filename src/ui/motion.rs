//! Short movements between two states.

use std::time::{Duration, Instant};

/// A number that glides to a new value.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl Glide {
    pub fn new(from: f32, to: f32, start: Instant, ms: u64) -> Self {
        Self { from, to, start, duration: Duration::from_millis(ms) }
    }

    pub fn resting(value: f32, now: Instant) -> Self {
        Self::new(value, value, now, 0)
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        self.from != self.to && now.saturating_duration_since(self.start) < self.duration
    }

    /// The value now, slowing down towards the end.
    pub fn at(&self, now: Instant) -> f32 {
        if !self.is_moving(now) {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let left = 1.0 - elapsed / self.duration.as_secs_f32();
        self.to + (self.from - self.to) * left.powi(3)
    }

    /// Heads for a new value from wherever it is now.
    pub fn retarget(&mut self, to: f32, now: Instant, ms: u64) {
        if to != self.to {
            *self = Self::new(self.at(now), to, now, ms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_and_ends_in_the_right_place() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut glide = Glide::new(0.0, 10.0, start, 100);
        assert_eq!(glide.at(start), 0.0);
        assert!(glide.at(after(50)) > 5.0);
        assert_eq!(glide.at(after(100)), 10.0);
        assert!(!glide.is_moving(after(100)));

        let halfway = glide.at(after(50));
        glide.retarget(0.0, after(50), 100);
        assert_eq!(glide.at(after(50)), halfway, "no jump when changing direction");
    }
}
