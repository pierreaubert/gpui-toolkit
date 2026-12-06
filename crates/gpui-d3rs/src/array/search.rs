//! Binary search functions for sorted arrays
//!
//! Provides functions for efficiently locating values in sorted arrays.

use std::cmp::Ordering;

/// Returns the insertion point for `x` in a sorted slice to maintain sorted order.
///
/// If `x` is already present, returns the index after any existing entries.
/// This is equivalent to `bisect_right`.
///
/// # Example
///
/// ```
/// use d3rs::array::bisect;
///
/// let data = vec![1, 2, 3, 5, 8, 13];
/// assert_eq!(bisect(&data, &4), 3);
/// assert_eq!(bisect(&data, &5), 4); // After existing 5
/// ```
pub fn bisect<T: Ord>(data: &[T], x: &T) -> usize {
    bisect_right(data, x)
}

/// Returns the leftmost insertion point for `x` in a sorted slice.
///
/// If `x` is already present, returns the index before any existing entries.
///
/// # Example
///
/// ```
/// use d3rs::array::bisect_left;
///
/// let data = vec![1, 2, 3, 3, 3, 5, 8];
/// assert_eq!(bisect_left(&data, &3), 2);
/// assert_eq!(bisect_left(&data, &4), 5);
/// ```
pub fn bisect_left<T: Ord>(data: &[T], x: &T) -> usize {
    let mut lo = 0;
    let mut hi = data.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if data[mid] < *x {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Returns the rightmost insertion point for `x` in a sorted slice.
///
/// If `x` is already present, returns the index after any existing entries.
///
/// # Example
///
/// ```
/// use d3rs::array::bisect_right;
///
/// let data = vec![1, 2, 3, 3, 3, 5, 8];
/// assert_eq!(bisect_right(&data, &3), 5);
/// assert_eq!(bisect_right(&data, &4), 5);
/// ```
pub fn bisect_right<T: Ord>(data: &[T], x: &T) -> usize {
    let mut lo = 0;
    let mut hi = data.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if data[mid] <= *x {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

/// A bisector that uses a custom accessor function.
///
/// # Example
///
/// ```
/// use d3rs::array::Bisector;
///
/// #[derive(Debug)]
/// struct Point { x: f64, y: f64 }
///
/// let bisector = Bisector::new(|p: &Point| p.x);
///
/// let data = vec![
///     Point { x: 1.0, y: 2.0 },
///     Point { x: 3.0, y: 4.0 },
///     Point { x: 5.0, y: 6.0 },
/// ];
///
/// assert_eq!(bisector.left(&data, 2.0), 1);
/// assert_eq!(bisector.right(&data, 3.0), 2);
/// ```
pub struct Bisector<T, K> {
    accessor: Box<dyn Fn(&T) -> K>,
}

impl<T, K: PartialOrd> Bisector<T, K> {
    /// Creates a new bisector with the given accessor function.
    pub fn new<F>(accessor: F) -> Self
    where
        F: Fn(&T) -> K + 'static,
    {
        Self {
            accessor: Box::new(accessor),
        }
    }

    /// Returns the leftmost insertion point for value `x`.
    pub fn left(&self, data: &[T], x: K) -> usize {
        let mut lo = 0;
        let mut hi = data.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if (self.accessor)(&data[mid]) < x {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// Returns the rightmost insertion point for value `x`.
    pub fn right(&self, data: &[T], x: K) -> usize {
        let mut lo = 0;
        let mut hi = data.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if (self.accessor)(&data[mid]) <= x {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// Returns the element in the slice that is closest to `x`.
    pub fn center<'a>(&self, data: &'a [T], x: K) -> Option<&'a T>
    where
        K: Copy + std::ops::Sub<Output = K>,
    {
        if data.is_empty() {
            return None;
        }
        let i = self.left(data, x);
        if i == 0 {
            return Some(&data[0]);
        }
        if i >= data.len() {
            return Some(&data[data.len() - 1]);
        }
        // Compare distances to decide which element is closer
        let left_val = (self.accessor)(&data[i - 1]);
        let right_val = (self.accessor)(&data[i]);
        let dist_left = x - left_val;
        let dist_right = right_val - x;
        if dist_left <= dist_right {
            Some(&data[i - 1])
        } else {
            Some(&data[i])
        }
    }
}

/// Finds the value in a sorted slice that is closest to `x`.
///
/// # Example
///
/// ```
/// use d3rs::array::least_index;
///
/// let data = vec![1.0, 2.0, 5.0, 8.0, 13.0];
/// assert_eq!(least_index(&data, 6.0), Some(2)); // 5.0 is closer than 8.0
/// ```
pub fn least_index(data: &[f64], x: f64) -> Option<usize> {
    if data.is_empty() {
        return None;
    }
    let i = bisect_left_f64(data, x);
    if i == 0 {
        return Some(0);
    }
    if i >= data.len() {
        return Some(data.len() - 1);
    }
    // Compare distances
    let dist_left = (data[i - 1] - x).abs();
    let dist_right = (data[i] - x).abs();
    if dist_left <= dist_right {
        Some(i - 1)
    } else {
        Some(i)
    }
}

/// Binary search for f64 values (handles NaN correctly).
pub fn bisect_left_f64(data: &[f64], x: f64) -> usize {
    let mut lo = 0;
    let mut hi = data.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match data[mid].partial_cmp(&x) {
            Some(Ordering::Less) => lo = mid + 1,
            _ => hi = mid,
        }
    }
    lo
}

/// Binary search for f64 values (handles NaN correctly).
pub fn bisect_right_f64(data: &[f64], x: f64) -> usize {
    let mut lo = 0;
    let mut hi = data.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match data[mid].partial_cmp(&x) {
            Some(Ordering::Greater) => hi = mid,
            _ => lo = mid + 1,
        }
    }
    lo
}

/// Finds the index of the value in a sorted `f64` slice that is closest to `x` (`d3.bisectCenter`).
pub fn bisect_center(data: &[f64], x: f64) -> Option<usize> {
    least_index(data, x)
}

/// Returns the minimum element according to `compare` (`d3.least`).
pub fn least<T, F>(data: &[T], compare: F) -> Option<&T>
where
    F: Fn(&T, &T) -> Ordering,
{
    let idx = least_index_by(data, compare)?;
    Some(&data[idx])
}

/// Returns the element with the smallest key (`d3.least(data, accessor)`).
pub fn least_by_key<T, K: PartialOrd, F: Fn(&T) -> K>(data: &[T], key: F) -> Option<&T> {
    let mut best: Option<(usize, K)> = None;
    for (idx, item) in data.iter().enumerate() {
        let k = key(item);
        if best
            .as_ref()
            .is_none_or(|(_, bk)| k.partial_cmp(bk) == Some(Ordering::Less))
            && k.partial_cmp(&k).is_some()
        {
            best = Some((idx, k));
        }
    }
    best.map(|(idx, _)| &data[idx])
}

/// Returns the index of the minimum element according to `compare` (`d3.leastIndex`).
pub fn least_index_by<T, F>(data: &[T], compare: F) -> Option<usize>
where
    F: Fn(&T, &T) -> Ordering,
{
    if data.is_empty() {
        return None;
    }
    let mut best = 0usize;
    for i in 1..data.len() {
        if compare(&data[i], &data[best]) == Ordering::Less {
            best = i;
        }
    }
    Some(best)
}

/// Returns the maximum element according to `compare` (`d3.greatest`).
pub fn greatest<T, F>(data: &[T], compare: F) -> Option<&T>
where
    F: Fn(&T, &T) -> Ordering,
{
    let idx = greatest_index_by(data, compare)?;
    Some(&data[idx])
}

/// Returns the element with the largest key (`d3.greatest(data, accessor)`).
pub fn greatest_by_key<T, K: PartialOrd, F: Fn(&T) -> K>(data: &[T], key: F) -> Option<&T> {
    let mut best: Option<(usize, K)> = None;
    for (idx, item) in data.iter().enumerate() {
        let k = key(item);
        if best
            .as_ref()
            .is_none_or(|(_, bk)| k.partial_cmp(bk) == Some(Ordering::Greater))
            && k.partial_cmp(&k).is_some()
        {
            best = Some((idx, k));
        }
    }
    best.map(|(idx, _)| &data[idx])
}

/// Returns the index of the maximum element in an `Ord` slice (`d3.greatestIndex`).
pub fn greatest_index<T: Ord>(data: &[T]) -> Option<usize> {
    greatest_index_by(data, Ord::cmp)
}

/// Returns the index of the maximum element according to `compare` (`d3.greatestIndex`).
pub fn greatest_index_by<T, F>(data: &[T], compare: F) -> Option<usize>
where
    F: Fn(&T, &T) -> Ordering,
{
    if data.is_empty() {
        return None;
    }
    let mut best = 0usize;
    for i in 1..data.len() {
        if compare(&data[i], &data[best]) == Ordering::Greater {
            best = i;
        }
    }
    Some(best)
}

/// Returns the index of the value in a sorted slice that equals `x`,
/// or `None` if not found.
///
/// # Example
///
/// ```
/// use d3rs::array::binary_search;
///
/// let data = vec![1, 2, 3, 5, 8, 13];
/// assert_eq!(binary_search(&data, &5), Some(3));
/// assert_eq!(binary_search(&data, &4), None);
/// ```
pub fn binary_search<T: Ord>(data: &[T], x: &T) -> Option<usize> {
    data.binary_search(x).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bisect_left() {
        let data = vec![1, 2, 3, 3, 3, 5, 8];
        assert_eq!(bisect_left(&data, &0), 0);
        assert_eq!(bisect_left(&data, &1), 0);
        assert_eq!(bisect_left(&data, &3), 2);
        assert_eq!(bisect_left(&data, &4), 5);
        assert_eq!(bisect_left(&data, &9), 7);
    }

    #[test]
    fn test_bisect_right() {
        let data = vec![1, 2, 3, 3, 3, 5, 8];
        assert_eq!(bisect_right(&data, &0), 0);
        assert_eq!(bisect_right(&data, &1), 1);
        assert_eq!(bisect_right(&data, &3), 5);
        assert_eq!(bisect_right(&data, &4), 5);
        assert_eq!(bisect_right(&data, &9), 7);
    }

    #[test]
    fn test_bisector() {
        #[derive(Debug)]
        struct Item {
            value: i32,
        }

        let bisector = Bisector::new(|item: &Item| item.value);
        let data = vec![
            Item { value: 1 },
            Item { value: 3 },
            Item { value: 3 },
            Item { value: 5 },
        ];

        assert_eq!(bisector.left(&data, 3), 1);
        assert_eq!(bisector.right(&data, 3), 3);
    }

    #[test]
    fn test_least_index() {
        let data = vec![1.0, 2.0, 5.0, 8.0, 13.0];
        assert_eq!(least_index(&data, 0.0), Some(0));
        assert_eq!(least_index(&data, 3.0), Some(1)); // 2.0 is closer than 5.0
        assert_eq!(least_index(&data, 6.0), Some(2)); // 5.0 is closer than 8.0
        assert_eq!(least_index(&data, 20.0), Some(4));
    }

    #[test]
    fn test_binary_search() {
        let data = vec![1, 2, 3, 5, 8, 13];
        assert_eq!(binary_search(&data, &5), Some(3));
        assert_eq!(binary_search(&data, &4), None);
    }

    #[test]
    fn test_bisector_center_distance() {
        #[derive(Debug)]
        struct Item {
            value: f64,
        }

        let bisector = Bisector::new(|item: &Item| item.value);
        let data = vec![
            Item { value: 1.0 },
            Item { value: 3.0 },
            Item { value: 5.0 },
            Item { value: 7.0 },
        ];

        // 2.0 is closer to 1.0 (dist 1.0) than 3.0 (dist 1.0) — tie goes to left
        assert_eq!(bisector.center(&data, 2.0).unwrap().value, 1.0);
        // 2.1 is closer to 3.0 (dist 0.9) than 1.0 (dist 1.1)
        assert_eq!(bisector.center(&data, 2.1).unwrap().value, 3.0);
        // 4.0 is exactly in the middle — tie goes to left
        assert_eq!(bisector.center(&data, 4.0).unwrap().value, 3.0);
        // Out of bounds
        assert_eq!(bisector.center(&data, 0.0).unwrap().value, 1.0);
        assert_eq!(bisector.center(&data, 10.0).unwrap().value, 7.0);
    }
}
