pub use super::error::ChartError;

/// Validate that a data array is not empty and contains only finite values.
pub(crate) fn validate_data_array(values: &[f64], field: &'static str) -> Result<(), ChartError> {
    if values.is_empty() {
        return Err(ChartError::EmptyData { field });
    }
    if values.iter().any(|x| !x.is_finite()) {
        return Err(ChartError::InvalidData {
            field,
            reason: "contains NaN or Infinity",
        });
    }
    Ok(())
}

/// Validate that two arrays have the same length.
pub(crate) fn validate_data_length(
    x_len: usize,
    y_len: usize,
    x_field: &'static str,
    y_field: &'static str,
) -> Result<(), ChartError> {
    if x_len != y_len {
        return Err(ChartError::DataLengthMismatch {
            x_field,
            y_field,
            x_len,
            y_len,
        });
    }
    Ok(())
}

/// Validate chart dimensions are positive.
pub(crate) fn validate_dimensions(width: f32, height: f32) -> Result<(), ChartError> {
    if !width.is_finite() || width <= 0.0 {
        return Err(ChartError::InvalidDimension {
            field: "width",
            value: width,
        });
    }
    if !height.is_finite() || height <= 0.0 {
        return Err(ChartError::InvalidDimension {
            field: "height",
            value: height,
        });
    }
    Ok(())
}

/// Validate that grid dimensions match the z array length.
pub(crate) fn validate_grid_dimensions(
    z: &[f64],
    grid_width: usize,
    grid_height: usize,
) -> Result<(), ChartError> {
    let Some(expected) = grid_width.checked_mul(grid_height) else {
        return Err(ChartError::InvalidData {
            field: "grid dimensions",
            reason: "width * height overflows usize",
        });
    };
    if z.len() != expected {
        return Err(ChartError::GridDimensionMismatch {
            z_len: z.len(),
            width: grid_width,
            height: grid_height,
            expected,
        });
    }
    Ok(())
}

/// Validate that axis values are strictly monotonic (increasing).
pub(crate) fn validate_monotonic(values: &[f64], field: &'static str) -> Result<(), ChartError> {
    for window in values.windows(2) {
        if window[1] <= window[0] {
            return Err(ChartError::InvalidData {
                field,
                reason: "must be strictly monotonically increasing",
            });
        }
    }
    Ok(())
}

/// Validate that all values are positive (for log scale).
pub(crate) fn validate_positive(values: &[f64], field: &'static str) -> Result<(), ChartError> {
    if values.iter().any(|&v| v <= 0.0) {
        return Err(ChartError::InvalidData {
            field,
            reason: "contains non-positive values for log scale",
        });
    }
    Ok(())
}

/// Validate that an explicit range has min < max.
pub(crate) fn validate_range(min: f64, max: f64, field: &'static str) -> Result<(), ChartError> {
    if !matches!(min.partial_cmp(&max), Some(std::cmp::Ordering::Less)) {
        return Err(ChartError::InvalidData {
            field,
            reason: "range min must be less than max",
        });
    }
    Ok(())
}

/// Validate that an explicit range is strictly positive (for log scale).
pub(crate) fn validate_range_log(
    min: f64,
    max: f64,
    field: &'static str,
) -> Result<(), ChartError> {
    validate_range(min, max, field)?;
    if min <= 0.0 || max <= 0.0 {
        return Err(ChartError::InvalidData {
            field,
            reason: "log scale range must be strictly positive",
        });
    }
    Ok(())
}

/// Validate scale configuration parameters and domain constraints on `values`.
pub(crate) fn validate_scale_values(
    values: &[f64],
    scale: crate::ScaleType,
    field: &'static str,
) -> Result<(), ChartError> {
    validate_scale_params(scale, field)?;
    if scale.requires_positive() {
        validate_positive(values, field)?;
    }
    Ok(())
}

/// Validate scale configuration parameters and explicit `[min, max]` range bounds.
pub(crate) fn validate_scale_range(
    min: f64,
    max: f64,
    scale: crate::ScaleType,
    field: &'static str,
) -> Result<(), ChartError> {
    validate_scale_params(scale, field)?;
    if scale.requires_positive() {
        validate_range_log(min, max, field)
    } else {
        validate_range(min, max, field)
    }
}

pub(crate) fn validate_scale_params(
    scale: crate::ScaleType,
    field: &'static str,
) -> Result<(), ChartError> {
    match scale {
        crate::ScaleType::LogBase(base) if !base.is_finite() || base <= 0.0 || base == 1.0 => {
            Err(ChartError::InvalidData {
                field,
                reason: "log scale base must be finite, positive, and not 1.0",
            })
        }
        crate::ScaleType::Symlog { constant } if !constant.is_finite() || constant <= 0.0 => {
            Err(ChartError::InvalidData {
                field,
                reason: "symlog constant must be finite and positive",
            })
        }
        crate::ScaleType::Pow { exponent } if !exponent.is_finite() || exponent == 0.0 => {
            Err(ChartError::InvalidData {
                field,
                reason: "pow scale exponent must be finite and non-zero",
            })
        }
        _ => Ok(()),
    }
}
