use std::collections::HashMap;
use std::hash::Hash;

/// Point scale - a band scale with zero bandwidth (`d3.scalePoint()`).
#[derive(Debug, Clone)]
pub struct PointScale<D>
where
    D: Eq + Hash + Clone,
{
    pub(super) domain: Vec<D>,
    pub(super) range_start: f64,
    pub(super) range_end: f64,
    pub(super) padding: f64,
    pub(super) align: f64,
    pub(super) round: bool,
    pub(super) index_map: HashMap<D, usize>,
    pub(super) step: f64,
    pub(super) offset: f64,
}

impl<D> Default for PointScale<D>
where
    D: Eq + Hash + Clone,
{
    fn default() -> Self {
        Self {
            domain: Vec::new(),
            range_start: 0.0,
            range_end: 1.0,
            padding: 0.0,
            align: 0.5,
            round: false,
            index_map: HashMap::new(),
            step: 0.0,
            offset: 0.0,
        }
    }
}

impl<D> PointScale<D>
where
    D: Eq + Hash + Clone,
{
    /// Create a new point scale.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the domain (categorical values).
    pub fn domain(mut self, domain: Vec<D>) -> Self {
        self.index_map.clear();
        for (i, d) in domain.iter().enumerate() {
            self.index_map.insert(d.clone(), i);
        }
        self.domain = domain;
        self.rescale();
        self
    }

    /// Set the range (output interval). Supports reversed ranges (`end < start`).
    pub fn range(mut self, start: f64, end: f64) -> Self {
        self.range_start = start;
        self.range_end = end;
        self.rescale();
        self
    }

    /// Set padding as a proportion of the step (`0.0..=1.0`).
    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = padding.clamp(0.0, 1.0);
        self.rescale();
        self
    }

    /// Set the alignment (`0.0..=1.0`, default `0.5`).
    pub fn align(mut self, align: f64) -> Self {
        self.align = align.clamp(0.0, 1.0);
        self.rescale();
        self
    }

    /// Enable or disable rounding.
    pub fn round(mut self, round: bool) -> Self {
        self.round = round;
        self.rescale();
        self
    }

    pub(super) fn rescale(&mut self) {
        let n = self.domain.len();
        let reverse = self.range_end < self.range_start;
        let (start, stop) = if reverse {
            (self.range_end, self.range_start)
        } else {
            (self.range_start, self.range_end)
        };

        if n == 0 {
            self.step = 0.0;
            self.offset = start;
            return;
        }
        if n == 1 {
            self.step = 0.0;
            let pos = start + (stop - start) * self.align;
            self.offset = if self.round { pos.round() } else { pos };
            return;
        }

        let n_minus_1 = n as f64 - 1.0;
        self.step = (stop - start) / (n_minus_1 + 2.0 * self.padding).max(1.0);
        if self.round {
            self.step = self.step.floor();
        }
        let mut start_offset = start + (stop - start - self.step * n_minus_1) * self.align;
        if self.round {
            start_offset = start_offset.round();
        }
        self.offset = start_offset;
    }

    /// Map a domain value to its position.
    pub fn scale(&self, value: &D) -> Option<f64> {
        let &index = self.index_map.get(value)?;
        let n = self.domain.len();
        if n == 1 {
            return Some(self.offset);
        }
        let reverse = self.range_end < self.range_start;
        let slot = if reverse { n - 1 - index } else { index };
        let result = self.offset + slot as f64 * self.step;
        Some(if self.round { result.round() } else { result })
    }

    /// Get the step (distance between points).
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Get the domain values.
    pub fn get_domain(&self) -> &[D] {
        &self.domain
    }

    /// Get the range as `(start, end)`.
    pub fn get_range(&self) -> (f64, f64) {
        (self.range_start, self.range_end)
    }
}
