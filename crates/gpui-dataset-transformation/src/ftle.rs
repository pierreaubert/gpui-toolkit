//! Finite-time Lyapunov exponent (FTLE) ridges.
//!
//! For each point of the step at `t0`, the flow map to `t0 + duration` is
//! differentiated by central differences (six neighbour advects), the
//! Cauchy-Green tensor `F^T F` is formed, and the FTLE
//! `ln(sqrt(lambda_max)) / |duration|` is appended as a scalar field.
//! Ridges of this field are the standard Lagrangian coherent structures.

// Rust guideline compliant 2026-02-21

use crate::TransformError;
use crate::eigen::symmetric_eigen;
use crate::particles::TimeSampler;
use gpui_mesh::{Association, DataSet, Field, TimeSeries};

/// Appends an `ftle` scalar field computed over `[t0, t0 + duration]`.
///
/// Neighbour offset `epsilon` should be a fraction of the local cell
/// size. Unsupported/missing neighborhoods receive masked NaNs.
/// Sub-stepping uses `steps` RK2 steps over the duration.
///
/// # Errors
///
/// Returns an error when the field is missing, `t0` has no matching step,
/// or options are degenerate.
pub fn ftle(
    series: &TimeSeries,
    field_name: &str,
    t0: f64,
    duration: f64,
    epsilon: f64,
    steps: usize,
) -> Result<DataSet, TransformError> {
    if ![t0, duration, epsilon, t0 + duration]
        .iter()
        .all(|v| v.is_finite())
        || duration == 0.0
        || epsilon <= 0.0
        || steps == 0
        || duration / steps as f64 == 0.0
    {
        return Err(TransformError::Degenerate(
            "FTLE requires duration != 0, epsilon > 0, steps > 0".into(),
        ));
    }
    let sampler = TimeSampler::new(series, field_name)?;
    let (lo, _, _) = series.locate(t0)?;
    // The doc contract promises an error when t0 has no matching step;
    // locate() both interpolates between steps and clamps out-of-range
    // times with fraction == 0.0 (bugs-20251215.md T2).
    if series.times[lo] != t0 {
        return Err(TransformError::Degenerate(
            "t0 must match a time step exactly".into(),
        ));
    }
    let base = &series.steps[lo];
    let source = base
        .field(Association::Point, field_name)
        .ok_or_else(|| TransformError::FieldNotFound(field_name.into()))?;
    let dt = duration / steps as f64;
    let advect = |mut p: [f64; 3], mut last_cell: Option<usize>| -> Option<[f64; 3]> {
        let mut time = t0;
        let mut v_curr = sampler.velocity_at_with_hint(p, time, &mut last_cell)?;
        for _ in 0..steps {
            let (next, v_next) =
                sampler.rk2_from_velocity(p, v_curr, time, dt, &mut last_cell)?;
            p = next;
            v_curr = v_next;
            time += dt;
        }
        Some(p)
    };
    let values = crate::parallel::parallel_map_with_min(base.point_count(), 64, |index| {
        let point = base.positions[index];
        let mut seed_cell = None;
        if !source.is_valid(index)
            || sampler
                .velocity_at_with_hint(point, t0, &mut seed_cell)
                .is_none()
        {
            return f64::NAN;
        }
        let mut gradient = [[0.0f64; 3]; 3];
        for axis in 0..3 {
            let mut plus = point;
            let mut minus = point;
            plus[axis] += epsilon;
            minus[axis] -= epsilon;
            if let (Some(a), Some(b)) = (advect(plus, seed_cell), advect(minus, seed_cell)) {
                for component in 0..3 {
                    gradient[component][axis] = (a[component] - b[component]) / (2.0 * epsilon);
                }
            } else {
                return f64::NAN;
            }
        }
        if !gradient.iter().flatten().all(|v| v.is_finite()) {
            return f64::NAN;
        }
        // Cauchy-Green C = F^T F (symmetric).
        let mut c = [[0.0; 3]; 3];
        for (i, row) in c.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                *value = (0..3).map(|k| gradient[k][i] * gradient[k][j]).sum();
            }
        }
        let (eigenvalues, _) = symmetric_eigen(c);
        if !eigenvalues.iter().all(|v| v.is_finite()) {
            return f64::NAN;
        }
        let lambda_max = eigenvalues.iter().copied().fold(0.0, f64::max);
        if lambda_max > 0.0 {
            0.5 * lambda_max.ln() / duration.abs()
        } else {
            f64::NAN
        }
    });
    let mut out = base.clone();
    out.point_data.retain(|f| f.name.as_ref() != "ftle");
    let mut field = Field::scalar("ftle", values);
    field.label = "FTLE".into();
    field.unit = Some("1/s".into());
    out.point_data
        .push(crate::validity::finish(field, |_| true));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series_with_velocity(make: fn([f64; 3]) -> [f64; 3]) -> TimeSeries {
        let mut steps = Vec::new();
        for _ in 0..2 {
            let ds = DataSet::structured_grid("g", [5, 5, 5], [0.0; 3], [0.5; 3]).unwrap();
            let vectors: Vec<[f64; 3]> = ds.positions.iter().map(|p| make(*p)).collect();
            steps.push(ds.with_field(Field::vector("v", vectors)));
        }
        TimeSeries::new(steps, vec![0.0, 10.0]).unwrap()
    }

    #[test]
    fn uniform_flow_has_zero_ftle_and_stretch_has_exact_rate() {
        let uniform = series_with_velocity(|_| [1.0, 0.0, 0.0]);
        let out = ftle(&uniform, "v", 0.0, 0.5, 0.05, 4).unwrap();
        let values = out
            .field(gpui_mesh::Association::Point, "ftle")
            .unwrap()
            .as_scalar()
            .unwrap();
        out.validate().unwrap();
        let field = out.field(gpui_mesh::Association::Point, "ftle").unwrap();
        assert!((0..values.len()).any(|index| field.is_valid(index)));
        for (index, value) in values.iter().enumerate() {
            if field.is_valid(index) {
                assert!(value.abs() < 1e-9);
            } else {
                assert!(value.is_nan());
            }
        }

        // v = (x, 0, 0): flow map x -> x * e^t, FTLE = 1 along x.
        let stretch = series_with_velocity(|p| [p[0], 0.0, 0.0]);
        let out = ftle(&stretch, "v", 0.0, 0.5, 0.05, 16).unwrap();
        let values = out
            .field(gpui_mesh::Association::Point, "ftle")
            .unwrap()
            .as_scalar()
            .unwrap();
        let centre = out
            .positions
            .iter()
            .position(|p| *p == [1.0, 1.0, 1.0])
            .unwrap();
        assert!(
            (values[centre] - 1.0).abs() < 0.05,
            "ftle {}",
            values[centre]
        );
    }

    /// The doc contract promises an error when `t0` has no matching step
    /// (bugs-20251215.md T2); `locate()` instead interpolates or clamps silently.
    #[test]
    fn ftle_errors_when_t0_is_between_steps() {
        let series = series_with_velocity(|_| [1.0, 0.0, 0.0]); // steps at [0.0, 10.0]
        let err = ftle(&series, "v", 5.0, 0.5, 0.05, 4).unwrap_err();
        assert!(matches!(err, TransformError::Degenerate(_)), "{err:?}");
    }

    #[test]
    fn ftle_errors_when_t0_is_out_of_range() {
        let series = series_with_velocity(|_| [1.0, 0.0, 0.0]); // steps at [0.0, 10.0]
        let before = ftle(&series, "v", -1.0, 0.5, 0.05, 4).unwrap_err();
        assert!(matches!(before, TransformError::Degenerate(_)), "{before:?}");
        let after = ftle(&series, "v", 15.0, 0.5, 0.05, 4).unwrap_err();
        assert!(matches!(after, TransformError::Degenerate(_)), "{after:?}");
        // Positive control: exact final step is accepted.
        let _ = ftle(&series, "v", 10.0, -0.5, 0.05, 4).expect("exact final step should succeed");
    }
}
