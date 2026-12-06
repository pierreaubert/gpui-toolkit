/// Spring physics simulation for natural motion
///
/// Simulates a damped harmonic oscillator $m\ddot{x} + c\dot{x} + kx = 0$
/// using the exact closed-form analytical solution across all damping regimes.
/// Good for drag-and-drop, pull-to-refresh, and other interactive animations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    /// Spring stiffness $k$ (higher = faster oscillation)
    pub stiffness: f32,
    /// Viscous damping coefficient $c$ (critical damping is $c = 2\sqrt{km}$;
    /// use [`Spring::with_damping_ratio`] to specify dimensionless $\zeta$)
    pub damping: f32,
    /// Mass $m$ of the object
    pub mass: f32,
}

impl Spring {
    /// Create a new spring with custom stiffness $k$, viscous damping $c$, and mass $m$.
    pub fn new(stiffness: f32, damping: f32, mass: f32) -> Self {
        assert!(mass > 0.0, "spring mass must be positive, got {mass}");
        Self {
            stiffness,
            damping,
            mass,
        }
    }

    /// Create a new spring from stiffness $k$, dimensionless damping ratio $\zeta$, and mass $m$.
    ///
    /// $\zeta = 1.0$ is critically damped, $\zeta < 1.0$ oscillates (underdamped),
    /// and $\zeta > 1.0$ settles without overshoot (overdamped).
    pub fn with_damping_ratio(stiffness: f32, damping_ratio: f32, mass: f32) -> Self {
        assert!(mass > 0.0, "spring mass must be positive, got {mass}");
        let damping = 2.0 * damping_ratio.max(0.0) * (stiffness.max(0.0) * mass).sqrt();
        Self {
            stiffness,
            damping,
            mass,
        }
    }

    /// Create a gentle spring (slow, smooth motion)
    pub fn gentle() -> Self {
        Self {
            stiffness: 100.0,
            damping: 15.0,
            mass: 1.0,
        }
    }

    /// Create a wobbly spring (bouncy, playful motion)
    pub fn wobbly() -> Self {
        Self {
            stiffness: 180.0,
            damping: 12.0,
            mass: 1.0,
        }
    }

    /// Create a stiff spring (quick, snappy motion)
    pub fn stiff() -> Self {
        Self {
            stiffness: 400.0,
            damping: 30.0,
            mass: 1.0,
        }
    }

    /// Create a slow spring (deliberate motion)
    pub fn slow() -> Self {
        Self {
            stiffness: 50.0,
            damping: 20.0,
            mass: 1.0,
        }
    }

    /// Calculate the spring force at a given displacement
    pub fn force(&self, displacement: f32, velocity: f32) -> f32 {
        let spring_force = -self.stiffness * displacement;
        let damping_force = -self.damping * velocity;
        let mass = self.mass.max(1e-6);
        (spring_force + damping_force) / mass
    }

    /// Step the spring simulation forward by `dt` seconds using the exact
    /// closed-form solution of $m\ddot{x} + c\dot{x} + kx = 0$.
    ///
    /// Unconditionally stable for any finite `dt >= 0`.
    /// Returns the new `(position, velocity)` tuple.
    pub fn step(&self, current: f32, target: f32, velocity: f32, dt: f32) -> (f32, f32) {
        if dt <= 0.0
            || !dt.is_finite()
            || !current.is_finite()
            || !target.is_finite()
            || !velocity.is_finite()
        {
            return (current, velocity);
        }

        let t = f64::from(dt);
        let m = f64::from(self.mass).max(1e-6);
        let k = f64::from(self.stiffness).max(0.0);
        let c = f64::from(self.damping).max(0.0);
        let x0 = f64::from(current) - f64::from(target);
        let v0 = f64::from(velocity);

        if k == 0.0 {
            if c == 0.0 {
                return ((f64::from(target) + x0 + v0 * t) as f32, velocity);
            }
            let gamma = c / m;
            let decay = (-gamma * t).exp();
            let x = x0 + (v0 / gamma) * (1.0 - decay);
            let v = v0 * decay;
            return ((f64::from(target) + x) as f32, v as f32);
        }

        let omega0 = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());

        let (x, v) = if zeta < 1.0 - 1e-5 {
            // Underdamped
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let env = (-zeta * omega0 * t).exp();
            let (sin_d, cos_d) = (omega_d * t).sin_cos();
            let a = x0;
            let b = (v0 + zeta * omega0 * x0) / omega_d;
            let x = env * (a * cos_d + b * sin_d);
            let v = env * (v0 * cos_d - (a * omega_d + zeta * omega0 * b) * sin_d);
            (x, v)
        } else if zeta <= 1.0 + 1e-5 {
            // Critically damped
            let env = (-omega0 * t).exp();
            let a = x0;
            let b = v0 + omega0 * x0;
            let x = env * (a + b * t);
            let v = env * (v0 - omega0 * b * t);
            (x, v)
        } else {
            // Overdamped (r1 < 0, r2 < 0)
            let alpha = omega0 * (zeta * zeta - 1.0).sqrt();
            let r1 = -omega0 * zeta + alpha;
            let r2 = -omega0 * zeta - alpha;
            let c1 = (v0 - r2 * x0) / (2.0 * alpha);
            let c2 = x0 - c1;
            let e1 = (r1 * t).exp();
            let e2 = (r2 * t).exp();
            let x = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (x, v)
        };

        ((f64::from(target) + x) as f32, v as f32)
    }

    /// Check if the spring has settled (velocity and displacement are negligible)
    pub fn is_settled(&self, current: f32, target: f32, velocity: f32, threshold: f32) -> bool {
        (current - target).abs() < threshold && velocity.abs() < threshold
    }
}

impl Default for Spring {
    fn default() -> Self {
        Self {
            stiffness: 170.0,
            damping: 26.0,
            mass: 1.0,
        }
    }
}
