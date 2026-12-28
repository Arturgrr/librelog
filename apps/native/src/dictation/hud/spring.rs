//! Frame-rate independent springs, ported from Hex's `src/rune_hud/spring.rs`
//! (MIT, © 2026 Christopher Langton).

use std::f64::consts::TAU;

const CRITICAL_DAMPING_TOLERANCE: f64 = 1e-4;

/// Duration + bounce, SwiftUI's mapping (ω = 2π / duration, ζ = 1 − bounce).
#[derive(Clone, Copy, Debug)]
pub struct SpringSpec {
    pub duration: f64,
    pub bounce: f64,
}

/// The short crossfade kept with Reduce Motion.
pub const REDUCED_FADE: SpringSpec = SpringSpec {
    duration: 0.16,
    bounce: 0.,
};

impl SpringSpec {
    fn omega(self) -> f64 {
        TAU / self.duration.max(0.01)
    }

    fn zeta(self) -> f64 {
        if self.bounce >= 0. {
            (1. - self.bounce).max(0.)
        } else {
            1. / (1. + self.bounce).max(0.01)
        }
    }
}

/// An exact damped harmonic oscillator, stable at any step.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f64,
    pub v: f64,
    pub target: f64,
}

impl Spring {
    pub fn new(x: f64) -> Self {
        Self {
            x,
            v: 0.,
            target: x,
        }
    }

    pub fn jump(&mut self, x: f64) {
        *self = Self::new(x);
    }

    pub fn step_to(&mut self, target: f64, spec: SpringSpec, dt: f64) {
        self.target = target;
        if dt <= 0. || !dt.is_finite() {
            return;
        }
        let w = spec.omega();
        let z = spec.zeta();
        let x0 = self.x - target;
        let v0 = self.v;
        if z < 1. - CRITICAL_DAMPING_TOLERANCE {
            let decay = z * w;
            let wd = w * (1. - z * z).sqrt();
            let e = (-decay * dt).exp();
            let sin_over_d = (wd * dt).sin() / wd;
            let cos = (wd * dt).cos();
            self.x = target + e * (x0 * (cos + decay * sin_over_d) + v0 * sin_over_d);
            self.v = e * (-x0 * w * w * sin_over_d + v0 * (cos - decay * sin_over_d));
        } else if z > 1. + CRITICAL_DAMPING_TOLERANCE {
            let root = (z * z - 1.).sqrt();
            let slow = -w / (z + root);
            let fast = -w * (z + root);
            let denom = slow - fast;
            let slow_exp = (slow * dt).exp();
            let fast_exp = (fast * dt).exp();
            self.x = target
                + (-fast * slow_exp + slow * fast_exp) / denom * x0
                + (slow_exp - fast_exp) / denom * v0;
            self.v = slow * fast * (fast_exp - slow_exp) / denom * x0
                + (slow * slow_exp - fast * fast_exp) / denom * v0;
        } else {
            let e = (-w * dt).exp();
            let c = v0 + w * x0;
            self.x = target + (x0 + c * dt) * e;
            self.v = (v0 - w * c * dt) * e;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_land_in_the_same_place_at_any_frame_rate() {
        let settle = |hz: u32, bounce: f64| {
            let mut spring = Spring::new(0.);
            let spec = SpringSpec {
                duration: 0.3,
                bounce,
            };
            for _ in 0..hz / 2 {
                spring.step_to(1., spec, 1. / f64::from(hz));
            }
            spring.x
        };
        for bounce in [0., 0.15, -0.25] {
            assert!((settle(60, bounce) - settle(240, bounce)).abs() < 5e-5);
        }
    }
}
