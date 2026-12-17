//! Binning/histogram functions
//!
//! Provides functions for binning continuous data into discrete intervals (`d3.bin`).

use std::any::Any;

const MAX_AUTO_BIN_COUNT: usize = 16_384;

/// A bin containing values within a range.
#[derive(Debug, Clone, PartialEq)]
pub struct Bin<T> {
    /// Lower bound of the bin (inclusive).
    pub x0: f64,
    /// Upper bound of the bin (exclusive, except for last bin).
    pub x1: f64,
    /// Values that fall within this bin.
    pub values: Vec<T>,
}

impl<T> Bin<T> {
    /// Returns the number of values in this bin.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Returns true if this bin is empty.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// Configuration for generating bins/histograms.
#[allow(clippy::type_complexity)]
pub struct BinGenerator<T> {
    value: Option<Box<dyn Fn(&T) -> f64 + Send + Sync>>,
    domain: Option<(f64, f64)>,
    thresholds: ThresholdStrategy,
}

impl<T> std::fmt::Debug for BinGenerator<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BinGenerator")
            .field("value", &self.value.is_some())
            .field("domain", &self.domain)
            .field("thresholds", &self.thresholds)
            .finish()
    }
}

/// Strategy for determining bin thresholds.
#[derive(Debug, Clone, Default)]
pub enum ThresholdStrategy {
    /// Use a fixed number of bins.
    Count(usize),
    /// Use explicit threshold values.
    Values(Vec<f64>),
    /// Use Sturges' formula (default).
    #[default]
    Sturges,
    /// Use Freedman-Diaconis rule.
    FreedmanDiaconis,
    /// Use Scott's normal reference rule.
    Scott,
}

impl<T: Clone + 'static> Default for BinGenerator<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + 'static> BinGenerator<T> {
    /// Creates a new bin generator. For `BinGenerator<f64>`, defaults the value accessor
    /// to the identity function `|&x| x` (`d3.bin()`).
    pub fn new() -> Self {
        Self {
            value: None,
            domain: None,
            thresholds: ThresholdStrategy::Sturges,
        }
    }

    /// Sets the value accessor function.
    pub fn value<F>(mut self, f: F) -> Self
    where
        F: Fn(&T) -> f64 + Send + Sync + 'static,
    {
        self.value = Some(Box::new(f));
        self
    }

    /// Sets the domain `(min, max)` for binning. Values strictly outside `[min, max]` are ignored.
    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.domain = Some((min, max));
        self
    }

    /// Sets the number of bins.
    pub fn thresholds_count(mut self, count: usize) -> Self {
        self.thresholds = ThresholdStrategy::Count(count);
        self
    }

    /// Sets explicit threshold values.
    pub fn thresholds(mut self, values: Vec<f64>) -> Self {
        self.thresholds = ThresholdStrategy::Values(values);
        self
    }

    /// Uses Sturges' formula for threshold count.
    pub fn thresholds_sturges(mut self) -> Self {
        self.thresholds = ThresholdStrategy::Sturges;
        self
    }

    /// Uses Freedman-Diaconis rule for threshold count.
    pub fn thresholds_freedman_diaconis(mut self) -> Self {
        self.thresholds = ThresholdStrategy::FreedmanDiaconis;
        self
    }

    /// Uses Scott's normal reference rule for threshold count.
    pub fn thresholds_scott(mut self) -> Self {
        self.thresholds = ThresholdStrategy::Scott;
        self
    }

    /// Generates bins from the input data.
    pub fn generate(&self, data: &[T]) -> Vec<Bin<T>> {
        if data.is_empty() {
            return vec![];
        }

        // Extract values using explicit accessor or identity when `T = f64` (`d3.bin()`).
        let values: Vec<f64> = if let Some(ref accessor) = self.value {
            data.iter().map(accessor).collect()
        } else {
            data.iter()
                .map(|x| {
                    (x as &dyn Any)
                        .downcast_ref::<f64>()
                        .copied()
                        .or_else(|| (x as &dyn Any).downcast_ref::<f32>().map(|&v| f64::from(v)))
                        .unwrap_or(0.0)
                })
                .collect()
        };

        // Determine domain over finite values when unspecified.
        let (min, max) = if let Some((d0, d1)) = self.domain {
            (d0, d1)
        } else {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for &v in &values {
                if v.is_finite() {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
            if lo > hi {
                return vec![];
            }
            (lo, hi)
        };

        if !min.is_finite() || !max.is_finite() || min > max {
            return vec![];
        }

        let in_domain_items = || -> Vec<T> {
            values
                .iter()
                .zip(data.iter())
                .filter(|&(&v, _)| v.is_finite() && v >= min && v <= max)
                .map(|(_, item)| item.clone())
                .collect()
        };

        if min == max {
            return vec![Bin {
                x0: min,
                x1: max,
                values: in_domain_items(),
            }];
        }

        let thresholds = self.compute_thresholds(&values, min, max);

        if thresholds.len() < 2 {
            return vec![Bin {
                x0: min,
                x1: max,
                values: in_domain_items(),
            }];
        }

        let mut bins: Vec<Bin<T>> = Vec::with_capacity(thresholds.len() - 1);
        for i in 0..thresholds.len() - 1 {
            bins.push(Bin {
                x0: thresholds[i],
                x1: thresholds[i + 1],
                values: Vec::new(),
            });
        }

        // Assign values inside `[min, max]` via `partition_point` (`O(log B)`), discarding out-of-domain values.
        let inner_splits = &thresholds[1..thresholds.len() - 1];
        for (&value, item) in values.iter().zip(data.iter()) {
            if !value.is_finite() || value < min || value > max {
                continue;
            }
            let idx = inner_splits.partition_point(|&t| t <= value);
            if let Some(target_bin) = bins.get_mut(idx) {
                target_bin.values.push(item.clone());
            }
        }

        bins
    }

    fn compute_thresholds(&self, values: &[f64], min: f64, max: f64) -> Vec<f64> {
        let range = max - min;
        let finite: Vec<f64> = values
            .iter()
            .copied()
            .filter(|v| v.is_finite() && *v >= min && *v <= max)
            .collect();
        let m = finite.len();
        let sturges_fallback = || {
            if m <= 1 {
                1usize
            } else {
                (((m as f64).log2() + 1.0).ceil() as usize).clamp(1, MAX_AUTO_BIN_COUNT)
            }
        };

        let count = match &self.thresholds {
            ThresholdStrategy::Count(c) => *c,
            ThresholdStrategy::Values(v) => return v.clone(),
            ThresholdStrategy::Sturges => sturges_fallback(),
            ThresholdStrategy::FreedmanDiaconis => {
                if m < 2 {
                    1
                } else {
                    let mut sorted = finite;
                    let q1 = crate::array::statistics::quantile(&mut sorted, 0.25).unwrap_or(0.0);
                    let q3 = crate::array::statistics::quantile(&mut sorted, 0.75).unwrap_or(0.0);
                    let iqr = q3 - q1;
                    let bin_width = 2.0 * iqr / (m as f64).cbrt();
                    if bin_width.is_finite() && bin_width > 0.0 {
                        let raw = (range / bin_width).ceil();
                        if raw.is_finite() && raw >= 1.0 {
                            (raw.min(MAX_AUTO_BIN_COUNT as f64) as usize)
                                .clamp(1, MAX_AUTO_BIN_COUNT)
                        } else {
                            sturges_fallback()
                        }
                    } else {
                        sturges_fallback()
                    }
                }
            }
            ThresholdStrategy::Scott => {
                if m < 2 {
                    1
                } else if let Some(std) = crate::array::statistics::deviation(&finite) {
                    let bin_width = 3.5 * std / (m as f64).cbrt();
                    if bin_width.is_finite() && bin_width > 0.0 {
                        let raw = (range / bin_width).ceil();
                        if raw.is_finite() && raw >= 1.0 {
                            (raw.min(MAX_AUTO_BIN_COUNT as f64) as usize)
                                .clamp(1, MAX_AUTO_BIN_COUNT)
                        } else {
                            sturges_fallback()
                        }
                    } else {
                        sturges_fallback()
                    }
                } else {
                    sturges_fallback()
                }
            }
        };

        if count == 0 {
            return vec![min];
        }

        let step = range / count as f64;
        (0..=count)
            .map(|i| {
                if i == count {
                    max
                } else {
                    min + i as f64 * step
                }
            })
            .collect()
    }
}

/// Convenience function to create bins from `f64` data with default settings.
pub fn bin(data: &[f64], count: usize) -> Vec<Bin<f64>> {
    BinGenerator::new().thresholds_count(count).generate(data)
}

/// Computes the recommended number of bins using Sturges' formula.
pub fn threshold_sturges(n: usize) -> usize {
    if n == 0 {
        1
    } else {
        ((n as f64).log2() + 1.0).ceil() as usize
    }
}

/// Computes nice bin edges that span the given extent.
pub fn nice_bin_edges(min: f64, max: f64, count: usize) -> Vec<f64> {
    if min == max || count == 0 {
        return vec![min, max];
    }

    let range = max - min;
    let rough_step = range / count as f64;

    let exp = rough_step.log10().floor();
    let fraction = rough_step / 10_f64.powf(exp);
    let nice_fraction = if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };
    let step = nice_fraction * 10_f64.powf(exp);

    if step == 0.0 || !step.is_finite() || step.is_subnormal() {
        return vec![min, max];
    }

    let nice_min = (min / step).floor() * step;
    let nice_max = (max / step).ceil() * step;

    // Generate by index (`nice_min + i * step`) instead of accumulating
    // `edge += step`: for data far from zero (e.g. [1e16, 1e16 + 2] with
    // step 0.5, below one ulp of the values) the accumulated edge never
    // advances and the loop never ends. The edge count is derived from
    // the span, so generation is bounded by construction.
    let steps = ((nice_max - nice_min) / step).round();
    if !steps.is_finite() || steps < 0.0 {
        return vec![min, max];
    }
    let steps = (steps as usize).min(super::ticks::MAX_TICKS);
    let mut edges: Vec<f64> = Vec::new();
    for i in 0..=steps {
        let edge = nice_min + step * i as f64;
        if edge > nice_max + step * 0.5 {
            break;
        }
        if edges.last() != Some(&edge) {
            edges.push(edge);
        }
    }

    edges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bin_basic() {
        let data = vec![1.0, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 6.0, 7.0, 8.0, 9.0];
        let bins = bin(&data, 4);

        assert_eq!(bins.len(), 4);
        assert!(bins[0].x0 < bins[0].x1);

        let total: usize = bins.iter().map(|b| b.values.len()).sum();
        assert_eq!(total, data.len());
    }

    #[test]
    fn test_bin_default_identity_and_domain_exclusion() {
        let data = vec![-5.0, 0.0, 2.5, 5.0, 10.0, 15.0];
        let bins = BinGenerator::new()
            .domain(0.0, 10.0)
            .thresholds_count(2)
            .generate(&data);
        assert_eq!(bins.len(), 2);
        // `-5.0` and `15.0` are strictly outside `[0, 10]` and must be excluded!
        assert_eq!(bins[0].values, vec![0.0, 2.5]);
        assert_eq!(bins[1].values, vec![5.0, 10.0]);
    }

    #[test]
    fn test_bin_generator() {
        #[derive(Clone)]
        struct Point {
            x: f64,
        }

        let data: Vec<Point> = (0..100).map(|i| Point { x: f64::from(i) }).collect();

        let bins = BinGenerator::new()
            .value(|p: &Point| p.x)
            .thresholds_count(10)
            .generate(&data);

        assert_eq!(bins.len(), 10);
    }

    #[test]
    fn test_nice_bin_edges() {
        let edges = nice_bin_edges(0.3, 9.7, 5);
        assert!(edges[0] <= 0.3);
        assert!(*edges.last().unwrap() >= 9.7);
    }

    #[test]
    fn test_threshold_sturges() {
        assert_eq!(threshold_sturges(10), 5);
        assert_eq!(threshold_sturges(100), 8);
        assert_eq!(threshold_sturges(1000), 11);
    }

    #[test]
    fn test_nice_bin_edges_zero_step_guard() {
        let edges = nice_bin_edges(0.0, 1e-320, 10);
        assert_eq!(edges.len(), 2);
        assert_eq!(edges[0], 0.0);
        assert_eq!(edges[1], 1e-320);
    }

    #[test]
    fn test_bin_zero_thresholds() {
        let data = vec![1.0, 2.0, 3.0];
        let bins = BinGenerator::new().thresholds_count(0).generate(&data);
        assert_eq!(bins.len(), 1);
        assert_eq!(bins[0].values.len(), 3);
    }

    #[test]
    fn test_bin_len_and_is_empty() {
        let mut b = Bin {
            x0: 0.0,
            x1: 1.0,
            values: vec![],
        };
        assert_eq!(b.len(), 0);
        assert!(b.is_empty());
        b.values.push(1.0);
        assert_eq!(b.len(), 1);
        assert!(!b.is_empty());
    }

    #[test]
    fn test_bin_generator_default_and_debug() {
        let generator: BinGenerator<f64> = BinGenerator::default();
        let s = format!("{generator:?}");
        assert!(s.contains("BinGenerator"));
    }

    #[test]
    fn test_bin_empty_data() {
        let bins: Vec<Bin<f64>> = bin(&[], 4);
        assert!(bins.is_empty());
    }

    #[test]
    fn test_bin_same_values() {
        let data = vec![5.0; 10];
        let bins = bin(&data, 4);
        assert_eq!(bins.len(), 1);
        assert_eq!(bins[0].x0, 5.0);
        assert_eq!(bins[0].x1, 5.0);
        assert_eq!(bins[0].values.len(), 10);
    }

    #[test]
    fn test_bin_explicit_thresholds() {
        let data = vec![0.0, 25.0, 50.0, 75.0, 100.0];
        let bins = BinGenerator::new()
            .value(|x: &f64| *x)
            .domain(0.0, 100.0)
            .thresholds(vec![25.0, 50.0, 75.0])
            .generate(&data);
        assert_eq!(bins.len(), 2);
        assert_eq!(bins[0].values, vec![0.0, 25.0]);
        assert_eq!(bins[1].values, vec![50.0, 75.0, 100.0]);
    }

    #[test]
    fn test_bin_threshold_strategies() {
        let data: Vec<f64> = (1..=100).map(f64::from).collect();

        let sturges = BinGenerator::new().thresholds_sturges().generate(&data);
        assert_eq!(sturges.len(), 8);

        let fd = BinGenerator::new()
            .thresholds_freedman_diaconis()
            .generate(&data);
        assert!(fd.len() > 1);

        let scott = BinGenerator::new().thresholds_scott().generate(&data);
        assert!(scott.len() > 1);

        // Single-element Scott/FD must not divide by zero `(n - 1 == 0)`!
        let single_scott = BinGenerator::new()
            .domain(0.0, 10.0)
            .thresholds_scott()
            .generate(&[5.0]);
        assert_eq!(single_scott.len(), 1);
    }

    #[test]
    fn test_bin_generator_methods_chain() {
        let generator = BinGenerator::<f64>::new()
            .domain(0.0, 10.0)
            .thresholds_count(2);
        let _ = format!("{generator:?}");
    }

    #[test]
    fn test_nice_bin_edges_equal_min_max() {
        let edges = nice_bin_edges(5.0, 5.0, 4);
        assert_eq!(edges, vec![5.0, 5.0]);
    }

    #[test]
    fn test_nice_bin_edges_zero_count() {
        let edges = nice_bin_edges(0.0, 10.0, 0);
        assert_eq!(edges, vec![0.0, 10.0]);
    }

    #[test]
    fn test_nice_bin_edges_fractional_step() {
        let edges = nice_bin_edges(0.3, 9.7, 5);
        assert!(edges.first().unwrap() <= &0.3);
        assert!(edges.last().unwrap() >= &9.7);
    }

    #[test]
    fn test_nice_bin_edges_terminates_when_step_is_below_one_ulp() {
        // Step 0.5 near 1e16 is below one ulp (2), so an accumulated
        // `edge += step` loop never advances; index-based generation must
        // still terminate with bracketing edges
        // (qa/numeric/wolfram_cross_checks.wls: wolfram_ulp_absorption).
        let edges = nice_bin_edges(1e16, 1e16 + 2.0, 5);
        assert_eq!(edges, vec![1e16, 1e16 + 2.0]);
    }
}
