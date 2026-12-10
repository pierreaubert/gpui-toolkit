//! Tick generation utilities
//!
//! Thin scale-facing wrappers over the single implementation in
//! [`crate::array`]; kept for the established `scale::` API names.

/// Generate nice linear ticks for a given domain
///
/// Delegates to [`crate::array::ticks`]; an empty result (non-finite
/// domain) falls back to the domain bounds, matching the historical
/// scale behavior.
pub fn generate_linear_ticks(min: f64, max: f64, count: usize) -> Vec<f64> {
    let ticks = crate::array::ticks(min, max, count);
    if ticks.is_empty() {
        vec![min, max]
    } else {
        ticks
    }
}

/// Find a "nice" number approximately equal to the range
///
/// Delegates to [`crate::array::nice_number`].
pub fn nice_number(range: f64, round: bool) -> f64 {
    crate::array::nice_number(range, round)
}

/// Generate nice logarithmic ticks for a given domain
///
/// Delegates to [`crate::array::log_ticks`].
pub fn generate_log_ticks(min: f64, max: f64, base: f64, subdivisions: bool) -> Vec<f64> {
    crate::array::log_ticks(min, max, base, subdivisions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_relative_eq;

    #[test]
    fn test_nice_number() {
        assert_relative_eq!(nice_number(10.0, false), 10.0);
        assert_relative_eq!(nice_number(15.0, false), 20.0);
        assert_relative_eq!(nice_number(25.0, false), 50.0);
        assert_relative_eq!(nice_number(75.0, false), 100.0);
    }

    #[test]
    fn test_nice_number_round() {
        assert_relative_eq!(nice_number(10.0, true), 10.0);
        assert_relative_eq!(nice_number(12.0, true), 10.0);
        assert_relative_eq!(nice_number(18.0, true), 20.0);
        assert_relative_eq!(nice_number(35.0, true), 50.0);
    }

    #[test]
    fn test_generate_linear_ticks_basic() {
        let ticks = generate_linear_ticks(0.0, 100.0, 5);

        // Should generate nice round numbers
        assert!(ticks.len() >= 3);
        assert!(ticks.len() <= 11); // Reasonable upper bound
        // First tick should be >= min
        assert!(ticks[0] >= 0.0 - 1e-10);
        // Last tick should be <= max
        assert!(ticks[ticks.len() - 1] <= 100.0 + 1e-10);
    }

    #[test]
    fn test_generate_linear_ticks_range() {
        let ticks = generate_linear_ticks(-24.0, 24.0, 8);

        // Ticks should be within the domain bounds
        // First tick should be at or after min
        assert!(ticks[0] >= -24.0 - 1e-10);
        // Last tick should be at or before max
        assert!(ticks[ticks.len() - 1] <= 24.0 + 1e-10);

        // Ticks should be evenly spaced
        if ticks.len() >= 2 {
            let step = ticks[1] - ticks[0];
            for i in 1..ticks.len() {
                assert_relative_eq!(ticks[i] - ticks[i - 1], step, epsilon = 1e-10);
            }
        }
    }

    #[test]
    fn test_generate_linear_ticks_symmetric() {
        // For -180 to 180, we want ticks like -150, -100, -50, 0, 50, 100, 150
        // or -180, -150, -120, ..., 180 depending on count
        let ticks = generate_linear_ticks(-180.0, 180.0, 12);

        // Verify ticks are within bounds
        assert!(ticks[0] >= -180.0 - 1e-10);
        assert!(ticks[ticks.len() - 1] <= 180.0 + 1e-10);

        // Verify we don't get -200 or 200
        for &tick in &ticks {
            assert!(tick >= -180.0 - 1e-10, "Tick {tick} is below -180");
            assert!(tick <= 180.0 + 1e-10, "Tick {tick} is above 180");
        }
    }

    #[test]
    fn test_generate_log_ticks() {
        let ticks = generate_log_ticks(1.0, 1000.0, 10.0, false);

        assert_eq!(ticks.len(), 4); // 1, 10, 100, 1000
        assert_relative_eq!(ticks[0], 1.0);
        assert_relative_eq!(ticks[1], 10.0);
        assert_relative_eq!(ticks[2], 100.0);
        assert_relative_eq!(ticks[3], 1000.0);
    }

    #[test]
    fn test_generate_log_ticks_with_subdivisions() {
        let ticks = generate_log_ticks(10.0, 100.0, 10.0, true);

        // Should include 10, 20, 30, ..., 90, 100
        assert!(ticks.len() > 4);
        assert_relative_eq!(ticks[0], 10.0);
        assert_relative_eq!(ticks[ticks.len() - 1], 100.0);

        // Check that subdivisions are included
        assert!(ticks.contains(&20.0));
        assert!(ticks.contains(&50.0));
    }

    #[test]
    fn test_generate_log_ticks_frequency_range() {
        let ticks = generate_log_ticks(20.0, 20000.0, 10.0, false);

        // Should include major frequency points
        assert!(ticks.iter().any(|&t| (t - 100.0).abs() < 1e-6));
        assert!(ticks.iter().any(|&t| (t - 1000.0).abs() < 1e-6));
        assert!(ticks.iter().any(|&t| (t - 10000.0).abs() < 1e-6));
    }

    #[test]
    fn test_generate_log_ticks_non_integer_base_subdivisions() {
        let ticks = generate_log_ticks(1.0, 50.0, 3.5, true);

        assert!(ticks.contains(&1.0));
        assert!(ticks.contains(&3.5));
        assert!(ticks.contains(&2.0));
        assert!(ticks.contains(&3.0));
        assert!(ticks.contains(&7.0));
        assert!(ticks.contains(&10.5));
    }
}
