//! Statistical functions for data arrays
//!
//! Provides functions for computing summary statistics like min, max, mean,
//! median, variance, quantiles, exact Shewchuk floating-point summation (`fsum`/`fcumsum`),
//! quickselect, mode, rank, and 1D/2D separable box blur (`blur_1d`/`blur_2d`).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::Hash;
use std::iter::Sum;

/// Returns the minimum value in the slice.
pub fn min<T: Ord>(data: &[T]) -> Option<&T> {
    data.iter().min()
}

/// Returns the minimum non-NaN `f64` value in the slice (`d3.min`).
pub fn min_f64(data: &[f64]) -> Option<f64> {
    data.iter()
        .copied()
        .filter(|x| !x.is_nan())
        .min_by(f64::total_cmp)
}

/// Returns the minimum value in the slice using a custom comparator.
pub fn min_by<T, F>(data: &[T], compare: F) -> Option<&T>
where
    F: Fn(&T, &T) -> Ordering,
{
    data.iter().min_by(|a, b| compare(a, b))
}

/// Returns the maximum value in the slice.
pub fn max<T: Ord>(data: &[T]) -> Option<&T> {
    data.iter().max()
}

/// Returns the maximum non-NaN `f64` value in the slice (`d3.max`).
pub fn max_f64(data: &[f64]) -> Option<f64> {
    data.iter()
        .copied()
        .filter(|x| !x.is_nan())
        .max_by(f64::total_cmp)
}

/// Returns the maximum value in the slice using a custom comparator.
pub fn max_by<T, F>(data: &[T], compare: F) -> Option<&T>
where
    F: Fn(&T, &T) -> Ordering,
{
    data.iter().max_by(|a, b| compare(a, b))
}

/// Returns the minimum and maximum values in the slice.
pub fn extent<T: Ord>(data: &[T]) -> Option<(&T, &T)> {
    if data.is_empty() {
        return None;
    }
    let min = data.iter().min()?;
    let max = data.iter().max()?;
    Some((min, max))
}

/// Returns the `(min, max)` non-NaN `f64` values in a single pass (`d3.extent`).
pub fn extent_f64(data: &[f64]) -> Option<(f64, f64)> {
    let mut iter = data.iter().copied().filter(|x| !x.is_nan());
    let first = iter.next()?;
    let mut lo = first;
    let mut hi = first;
    for v in iter {
        if v < lo {
            lo = v;
        }
        if v > hi {
            hi = v;
        }
    }
    Some((lo, hi))
}

/// Returns the minimum and maximum values using a custom comparator.
pub fn extent_by<T, F>(data: &[T], compare: F) -> Option<(&T, &T)>
where
    F: Fn(&T, &T) -> Ordering + Copy,
{
    if data.is_empty() {
        return None;
    }
    let min = data.iter().min_by(|a, b| compare(a, b))?;
    let max = data.iter().max_by(|a, b| compare(a, b))?;
    Some((min, max))
}

/// Returns the sum of values in the slice.
pub fn sum<T>(data: &[T]) -> T
where
    T: Sum + Clone,
{
    data.iter().cloned().sum()
}

/// Returns the sum of non-NaN `f64` values in the slice (`d3.sum`).
pub fn sum_f64(data: &[f64]) -> f64 {
    data.iter().copied().filter(|x| !x.is_nan()).sum()
}

/// Shewchuk exact floating-point accumulator (`d3.Adder`).
#[derive(Debug, Clone, Default)]
pub struct Adder {
    partials: Vec<f64>,
}

impl Adder {
    pub fn new() -> Self {
        Self {
            partials: Vec::with_capacity(8),
        }
    }

    pub fn add(&mut self, mut x: f64) {
        if x.is_nan() {
            return;
        }
        if !x.is_finite() {
            self.partials.clear();
            self.partials.push(x);
            return;
        }
        if self.partials.first().is_some_and(|p| !p.is_finite()) {
            let prev = self.partials[0];
            self.partials[0] = prev + x;
            return;
        }

        let mut write_idx = 0usize;
        for read_idx in 0..self.partials.len() {
            let mut y = self.partials[read_idx];
            if x.abs() < y.abs() {
                std::mem::swap(&mut x, &mut y);
            }
            let hi = x + y;
            let lo = y - (hi - x);
            if lo != 0.0 {
                self.partials[write_idx] = lo;
                write_idx += 1;
            }
            x = hi;
        }
        self.partials.truncate(write_idx);
        if x != 0.0 {
            self.partials.push(x);
        }
    }

    pub fn value(&self) -> f64 {
        let n = self.partials.len();
        if n == 0 {
            return 0.0;
        }
        let mut idx = n - 1;
        let mut hi = self.partials[idx];
        while idx > 0 {
            idx -= 1;
            let x = hi;
            let y = self.partials[idx];
            hi = x + y;
            let lo = y - (hi - x);
            if lo != 0.0 {
                // Round-to-even tie-break correction from Shewchuk/Python `math.fsum`.
                if idx > 0 && ((lo < 0.0 && self.partials[idx - 1] < 0.0) || (lo > 0.0 && self.partials[idx - 1] > 0.0)) {
                    let y2 = lo * 2.0;
                    let x2 = hi + y2;
                    if y2 == x2 - hi {
                        hi = x2;
                    }
                }
                break;
            }
        }
        hi
    }
}

/// Full-precision Shewchuk summation over non-NaN `f64` values (`d3.fsum`).
pub fn fsum(data: &[f64]) -> f64 {
    let mut adder = Adder::new();
    for &x in data {
        adder.add(x);
    }
    adder.value()
}

/// Full-precision Shewchuk summation with an accessor (`d3.fsum(data, fn)`).
pub fn fsum_by<T, F>(data: &[T], accessor: F) -> f64
where
    F: Fn(&T) -> f64,
{
    let mut adder = Adder::new();
    for item in data {
        adder.add(accessor(item));
    }
    adder.value()
}

/// Full-precision cumulative sum over `f64` values (`d3.fcumsum`), treating `NaN` as `0.0`.
pub fn fcumsum(data: &[f64]) -> Vec<f64> {
    let mut adder = Adder::new();
    let mut out = Vec::with_capacity(data.len());
    for &x in data {
        if !x.is_nan() {
            adder.add(x);
        }
        out.push(adder.value());
    }
    out
}

/// Returns the arithmetic mean of non-NaN values in the slice (`d3.mean`).
pub fn mean(data: &[f64]) -> Option<f64> {
    let mut total = 0.0;
    let mut count = 0usize;
    for &x in data {
        if !x.is_nan() {
            total += x;
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some(total / count as f64)
    }
}

/// Returns the arithmetic mean of non-NaN accessor values (`d3.mean(data, fn)`).
pub fn mean_by<T, F>(data: &[T], accessor: F) -> Option<f64>
where
    F: Fn(&T) -> f64,
{
    let mut total = 0.0;
    let mut count = 0usize;
    for item in data {
        let x = accessor(item);
        if !x.is_nan() {
            total += x;
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some(total / count as f64)
    }
}

/// Partition non-NaN values to the prefix `data[..m]` in-place without heap allocation.
fn partition_non_nan_in_place(data: &mut [f64]) -> &mut [f64] {
    let mut write = 0usize;
    for read in 0..data.len() {
        if !data[read].is_nan() {
            if write != read {
                data.swap(write, read);
            }
            write += 1;
        }
    }
    &mut data[..write]
}

/// Rearranges `data` in $O(N)$ so `data[k]` holds the `k`-th smallest element (`d3.quickselect`).
pub fn quickselect<T, F>(data: &mut [T], k: usize, mut compare: F)
where
    F: FnMut(&T, &T) -> Ordering,
{
    if k < data.len() {
        let _ = data.select_nth_unstable_by(k, &mut compare);
    }
}

/// Rearranges `f64` slice in $O(N)$ using `f64::total_cmp` (`d3.quickselect`).
pub fn quickselect_f64(data: &mut [f64], k: usize) {
    if k < data.len() {
        let _ = data.select_nth_unstable_by(k, f64::total_cmp);
    }
}

/// Returns the median of non-NaN values in a mutable slice in $O(N)$ time (`d3.median`).
pub fn median(data: &mut [f64]) -> Option<f64> {
    quantile(data, 0.5)
}

/// Returns the p-quantile of values in a sorted slice (`d3.quantileSorted`).
pub fn quantile_sorted(data: &[f64], p: f64) -> Option<f64> {
    if data.is_empty() || !(0.0..=1.0).contains(&p) || p.is_nan() {
        return None;
    }
    if data.len() == 1 {
        return Some(data[0]);
    }
    let n = data.len();
    let i = (n - 1) as f64 * p;
    let i0 = i.floor() as usize;
    let i1 = i.ceil() as usize;
    let v0 = data[i0];
    let v1 = data[i1];
    Some(v0 + (v1 - v0) * (i - i0 as f64))
}

/// Returns the p-quantile of non-NaN values in a mutable slice in $O(N)$ time using
/// `select_nth_unstable_by` with zero heap allocations (`d3.quantile`).
pub fn quantile(data: &mut [f64], p: f64) -> Option<f64> {
    if data.is_empty() || !(0.0..=1.0).contains(&p) || p.is_nan() {
        return None;
    }
    let valid = partition_non_nan_in_place(data);
    let m = valid.len();
    if m == 0 {
        return None;
    }
    if m == 1 {
        return Some(valid[0]);
    }
    if p <= 0.0 {
        return valid.iter().copied().min_by(f64::total_cmp);
    }
    if p >= 1.0 {
        return valid.iter().copied().max_by(f64::total_cmp);
    }

    let i = (m - 1) as f64 * p;
    let i0 = i.floor() as usize;
    let i1 = i.ceil() as usize;

    let (_, &mut v0, right) = valid.select_nth_unstable_by(i0, f64::total_cmp);
    if i0 == i1 {
        return Some(v0);
    }
    let v1 = right
        .iter()
        .copied()
        .min_by(f64::total_cmp)
        .unwrap_or(v0);
    Some(v0 + (v1 - v0) * (i - i0 as f64))
}

/// Returns the interquartile range (`Q3 - Q1`) in `O(N)` time.
pub fn iqr(data: &mut [f64]) -> Option<f64> {
    let q1 = quantile(data, 0.25)?;
    let q3 = quantile(data, 0.75)?;
    Some(q3 - q1)
}

/// Returns the sample variance of non-NaN values using Welford's one-pass algorithm (`d3.variance`).
pub fn variance(data: &[f64]) -> Option<f64> {
    let mut count = 0usize;
    let mut mean_acc = 0.0_f64;
    let mut m2 = 0.0_f64;

    for &x in data {
        if !x.is_nan() {
            count += 1;
            let delta = x - mean_acc;
            mean_acc += delta / count as f64;
            m2 += delta * (x - mean_acc);
        }
    }

    if count < 2 {
        None
    } else {
        Some(m2 / (count - 1) as f64)
    }
}

/// Returns the sample standard deviation of non-NaN values (`d3.deviation`).
pub fn deviation(data: &[f64]) -> Option<f64> {
    variance(data).map(f64::sqrt)
}

/// Returns the cumulative sum of values in the slice, treating `NaN` as `0.0` (`d3.cumsum`).
pub fn cumsum(data: &[f64]) -> Vec<f64> {
    let mut result = Vec::with_capacity(data.len());
    let mut acc = 0.0;
    for &x in data {
        if !x.is_nan() {
            acc += x;
        }
        result.push(acc);
    }
    result
}

/// Returns the most frequent value in `data` (`d3.mode`), breaking ties by first appearance.
pub fn mode<T: Eq + Hash + Clone>(data: &[T]) -> Option<T> {
    if data.is_empty() {
        return None;
    }
    let mut counts: HashMap<&T, (usize, usize)> = HashMap::new();
    for (idx, item) in data.iter().enumerate() {
        let entry = counts.entry(item).or_insert((0, idx));
        entry.0 += 1;
    }
    counts
        .into_iter()
        .max_by(|(_, (c1, i1)), (_, (c2, i2))| c1.cmp(c2).then_with(|| i2.cmp(i1)))
        .map(|(k, _)| k.clone())
}

/// Returns the most frequent non-NaN `f64` value in `data` (`d3.mode`).
pub fn mode_f64(data: &[f64]) -> Option<f64> {
    let mut counts: HashMap<u64, (usize, usize, f64)> = HashMap::new();
    for (idx, &v) in data.iter().enumerate() {
        if v.is_nan() {
            continue;
        }
        let norm = if v == 0.0 { 0.0 } else { v };
        let entry = counts.entry(norm.to_bits()).or_insert((0, idx, norm));
        entry.0 += 1;
    }
    counts
        .into_values()
        .max_by(|(c1, i1, _), (c2, i2, _)| c1.cmp(c2).then_with(|| i2.cmp(i1)))
        .map(|(_, _, val)| val)
}

/// Computes zero-based rank of each element (`d3.rank`), assigning ties the minimum rank
/// and `f64::NAN` to `NaN` inputs.
pub fn rank(data: &[f64]) -> Vec<f64> {
    let n = data.len();
    let mut ranks = vec![f64::NAN; n];
    let mut indices: Vec<usize> = (0..n).filter(|&i| !data[i].is_nan()).collect();
    indices.sort_by(|&a, &b| data[a].total_cmp(&data[b]));

    let mut current_rank = 0usize;
    for (pos, &orig_idx) in indices.iter().enumerate() {
        if pos > 0 && data[orig_idx] > data[indices[pos - 1]] {
            current_rank = pos;
        }
        ranks[orig_idx] = current_rank as f64;
    }
    ranks
}

/// Computes zero-based rank using a custom comparator (`d3.rank(iterable, comparator)`).
pub fn rank_by<T, F>(data: &[T], compare: F) -> Vec<f64>
where
    F: Fn(&T, &T) -> Ordering,
{
    let n = data.len();
    let mut ranks = vec![0.0; n];
    let mut indices: Vec<usize> = (0..n).collect();
    indices.sort_by(|&a, &b| compare(&data[a], &data[b]));

    let mut current_rank = 0usize;
    for (pos, &orig_idx) in indices.iter().enumerate() {
        if pos > 0 && compare(&data[orig_idx], &data[indices[pos - 1]]) == Ordering::Greater {
            current_rank = pos;
        }
        ranks[orig_idx] = current_rank as f64;
    }
    ranks
}

/// In-place 3-pass separable moving-average blur (`d3.blur(data, r)`).
pub fn blur_1d(data: &mut [f64], radius: f64) {
    if data.is_empty() || !radius.is_finite() || radius <= 0.0 {
        return;
    }
    let mut scratch = vec![0.0; data.len()];
    blur_1d_pass(data, &mut scratch, radius);
    blur_1d_pass(&scratch, data, radius);
    blur_1d_pass(data, &mut scratch, radius);
    data.copy_from_slice(&scratch);
}

fn blur_1d_pass(src: &[f64], dst: &mut [f64], r: f64) {
    let n = src.len();
    if n == 0 {
        return;
    }
    let r0 = r.floor() as isize;
    let frac = r - r0 as f64;
    let denom = 2.0 * r + 1.0;

    let sample = |idx: isize| -> f64 {
        let clamped = idx.clamp(0, n as isize - 1) as usize;
        src[clamped]
    };

    for (i, out) in dst.iter_mut().enumerate() {
        let center = i as isize;
        let mut acc = 0.0;
        for k in (center - r0)..=(center + r0) {
            acc += sample(k);
        }
        if frac > 0.0 {
            acc += frac * (sample(center - r0 - 1) + sample(center + r0 + 1));
        }
        *out = acc / denom;
    }
}

/// In-place 2D separable 3-pass blur on a `width * height` row-major grid (`d3.blur2`).
pub fn blur_2d(data: &mut [f64], width: usize, height: usize, rx: f64, ry: f64) {
    if width == 0 || height == 0 || data.len() < width * height {
        return;
    }

    if rx.is_finite() && rx > 0.0 {
        let mut row_scratch = vec![0.0; width];
        for y in 0..height {
            let row = &mut data[y * width..(y + 1) * width];
            blur_1d_pass(row, &mut row_scratch, rx);
            blur_1d_pass(&row_scratch, row, rx);
            blur_1d_pass(row, &mut row_scratch, rx);
            row.copy_from_slice(&row_scratch);
        }
    }

    if ry.is_finite() && ry > 0.0 {
        let mut col_buf = vec![0.0; height];
        let mut col_scratch = vec![0.0; height];
        for x in 0..width {
            for y in 0..height {
                col_buf[y] = data[y * width + x];
            }
            blur_1d_pass(&col_buf, &mut col_scratch, ry);
            blur_1d_pass(&col_scratch, &mut col_buf, ry);
            blur_1d_pass(&col_buf, &mut col_scratch, ry);
            for y in 0..height {
                data[y * width + x] = col_scratch[y];
            }
        }
    }
}

/// Returns the index of the minimum value in the slice.
pub fn min_index<T: Ord>(data: &[T]) -> Option<usize> {
    if data.is_empty() {
        return None;
    }
    let mut min_idx = 0;
    for (i, v) in data.iter().enumerate().skip(1) {
        if v < &data[min_idx] {
            min_idx = i;
        }
    }
    Some(min_idx)
}

/// Returns the index of the maximum value in the slice.
pub fn max_index<T: Ord>(data: &[T]) -> Option<usize> {
    if data.is_empty() {
        return None;
    }
    let mut max_idx = 0;
    for (i, v) in data.iter().enumerate().skip(1) {
        if v > &data[max_idx] {
            max_idx = i;
        }
    }
    Some(max_idx)
}

/// Returns the count of values in the slice that satisfy the predicate.
pub fn count<T, F>(data: &[T], predicate: F) -> usize
where
    F: Fn(&T) -> bool,
{
    data.iter().filter(|x| predicate(x)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_min_max() {
        let data = vec![3, 1, 4, 1, 5, 9, 2, 6];
        assert_eq!(min(&data), Some(&1));
        assert_eq!(max(&data), Some(&9));
    }

    #[test]
    fn test_extent() {
        let data = vec![3, 1, 4, 1, 5, 9, 2, 6];
        assert_eq!(extent(&data), Some((&1, &9)));
        assert_eq!(extent::<i32>(&[]), None);
    }

    #[test]
    fn test_sum() {
        let data = vec![1, 2, 3, 4, 5];
        assert_eq!(sum(&data), 15);
    }

    #[test]
    fn test_fsum_exact_cancellation() {
        let vals = [1.0, 1e100, 1.0, -1e100];
        assert_eq!(fsum(&vals), 2.0);
        assert_eq!(fcumsum(&[0.1, 0.2, 0.3])[2], 0.6);
    }

    #[test]
    fn test_mean_and_nan_filtering() {
        let data = vec![1.0, 2.0, f64::NAN, 3.0, 4.0, 5.0];
        assert_eq!(mean(&data), Some(3.0));
        assert_eq!(min_f64(&data), Some(1.0));
        assert_eq!(max_f64(&data), Some(5.0));
        assert_eq!(extent_f64(&data), Some((1.0, 5.0)));
        assert_eq!(mean(&[]), None);
    }

    #[test]
    fn test_median() {
        let mut odd = vec![3.0, 1.0, 4.0, 1.0, 5.0];
        assert_eq!(median(&mut odd), Some(3.0));

        let mut even = vec![3.0, 1.0, 4.0, 1.0, 5.0, 9.0];
        assert_eq!(median(&mut even), Some(3.5));
    }

    #[test]
    fn test_quantile_and_iqr() {
        let mut data = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(quantile(&mut data, 0.0), Some(1.0));
        assert_eq!(quantile(&mut data, 0.5), Some(3.0));
        assert_eq!(quantile(&mut data, 1.0), Some(5.0));
        assert_eq!(iqr(&mut data), Some(2.0));
    }

    #[test]
    fn test_variance_deviation() {
        let data = vec![2.0, 4.0, f64::NAN, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
        let var = variance(&data).unwrap();
        let dev = deviation(&data).unwrap();
        assert!((var - 4.571428571428571).abs() < 1e-10);
        assert!((dev - 2.138089935299395).abs() < 1e-10);
    }

    #[test]
    fn test_cumsum() {
        let data = vec![1.0, 2.0, 3.0, 4.0];
        assert_eq!(cumsum(&data), vec![1.0, 3.0, 6.0, 10.0]);
    }

    #[test]
    fn test_mode_and_rank_and_blur() {
        assert_eq!(mode(&[1, 2, 2, 3, 1, 2]), Some(2));
        let r = rank(&[10.0, 5.0, 10.0, f64::NAN, 1.0]);
        assert_eq!(r[0], 2.0);
        assert_eq!(r[1], 1.0);
        assert_eq!(r[2], 2.0);
        assert!(r[3].is_nan());
        assert_eq!(r[4], 0.0);

        let mut sig = vec![0.0, 0.0, 9.0, 0.0, 0.0];
        blur_1d(&mut sig, 1.0);
        assert!(sig[2] < 9.0 && sig[2] > sig[1] && sig[1] > 0.0);
    }

    #[test]
    fn test_min_max_index() {
        let data = vec![3, 1, 4, 1, 5, 9, 2, 6];
        assert_eq!(min_index(&data), Some(1));
        assert_eq!(max_index(&data), Some(5));
    }

    #[test]
    fn test_count() {
        let data = vec![1, 2, 3, 4, 5, 6];
        assert_eq!(count(&data, |x| x % 2 == 0), 3);
        assert_eq!(count(&data, |x| *x > 10), 0);
    }
}
