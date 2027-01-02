//! Stable collection diff helpers for animated list and grid updates.

use rustc_hash::FxHashMap;

/// A single collection update operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionPatch<K> {
    Insert { key: K, index: usize },
    Delete { key: K, index: usize },
    Move { key: K, from: usize, to: usize },
    Update { key: K, index: usize },
}

/// Compute a boolean mask over `seq` marking elements in a Longest Increasing
/// Subsequence (LIS) in $O(k \log k)$ time.
fn lis_stationary_mask(seq: &[usize]) -> Vec<bool> {
    let n = seq.len();
    if n == 0 {
        return Vec::new();
    }
    // `tails[len]` = `(smallest_end_value, index_in_seq)` of an increasing subsequence of length `len + 1`.
    let mut tails: Vec<(usize, usize)> = Vec::with_capacity(n);
    let mut prev: Vec<Option<usize>> = vec![None; n];

    for (i, &val) in seq.iter().enumerate() {
        let pos = tails.partition_point(|&(tail_val, _)| tail_val < val);
        if pos > 0 {
            prev[i] = Some(tails[pos - 1].1);
        }
        if pos == tails.len() {
            tails.push((val, i));
        } else {
            tails[pos] = (val, i);
        }
    }

    let mut mask = vec![false; n];
    if let Some(&(_, mut cur)) = tails.last() {
        loop {
            mask[cur] = true;
            match prev[cur] {
                Some(p) => cur = p,
                None => break,
            }
        }
    }
    mask
}

/// Diff two ordered collections by stable identity.
///
/// Uses an $O(N \log N)$ Longest Increasing Subsequence (LIS) over surviving
/// elements so insertions/deletions at the head or middle of a list do not emit
/// spurious `Move` operations for every trailing item.
pub fn diff_by_key<T, K, F>(old: &[T], new: &[T], key: F) -> Vec<CollectionPatch<K>>
where
    K: Clone + Eq + std::hash::Hash,
    F: Fn(&T) -> K,
    T: PartialEq,
{
    if old.is_empty() && new.is_empty() {
        return Vec::new();
    }

    let old_keys: Vec<K> = old.iter().map(&key).collect();
    let new_keys: Vec<K> = new.iter().map(&key).collect();

    let mut old_index_by_key: FxHashMap<&K, usize> =
        FxHashMap::with_capacity_and_hasher(old_keys.len(), Default::default());
    for (index, old_key) in old_keys.iter().enumerate() {
        old_index_by_key.insert(old_key, index);
    }

    let mut new_index_by_key: FxHashMap<&K, usize> =
        FxHashMap::with_capacity_and_hasher(new_keys.len(), Default::default());
    for (index, new_key) in new_keys.iter().enumerate() {
        new_index_by_key.insert(new_key, index);
    }

    let mut patches = Vec::new();

    for (old_index, old_key) in old_keys.iter().enumerate() {
        if !new_index_by_key.contains_key(old_key) {
            patches.push(CollectionPatch::Delete {
                key: old_key.clone(),
                index: old_index,
            });
        }
    }

    // Collect surviving `(old_index, new_index)` pairs in `new` order and find their LIS.
    let mut survivor_old_indices: Vec<usize> =
        Vec::with_capacity(new_keys.len().min(old_keys.len()));
    let mut new_to_survivor_slot: Vec<Option<usize>> = vec![None; new_keys.len()];
    for (new_index, new_key) in new_keys.iter().enumerate() {
        if let Some(&old_index) = old_index_by_key.get(new_key) {
            new_to_survivor_slot[new_index] = Some(survivor_old_indices.len());
            survivor_old_indices.push(old_index);
        }
    }
    let stationary = lis_stationary_mask(&survivor_old_indices);

    for (new_index, new_key) in new_keys.iter().enumerate() {
        match old_index_by_key.get(new_key) {
            None => patches.push(CollectionPatch::Insert {
                key: new_key.clone(),
                index: new_index,
            }),
            Some(&old_index) => {
                let is_stationary =
                    new_to_survivor_slot[new_index].is_some_and(|slot| stationary[slot]);
                if !is_stationary {
                    patches.push(CollectionPatch::Move {
                        key: new_key.clone(),
                        from: old_index,
                        to: new_index,
                    });
                }
                if old[old_index] != new[new_index] {
                    patches.push(CollectionPatch::Update {
                        key: new_key.clone(),
                        index: new_index,
                    });
                }
            }
        }
    }

    patches
}

/// Return true when patches only change item content, not order or membership.
pub fn is_content_only_update<K>(patches: &[CollectionPatch<K>]) -> bool {
    patches
        .iter()
        .all(|patch| matches!(patch, CollectionPatch::Update { .. }))
}

#[cfg(test)]
mod tests {
    use super::{CollectionPatch, diff_by_key, is_content_only_update};

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Row {
        id: u32,
        title: &'static str,
    }

    #[test]
    fn diff_reports_insert_delete_move_and_update() {
        let old = [
            Row { id: 1, title: "a" },
            Row { id: 2, title: "b" },
            Row { id: 3, title: "c" },
        ];
        let new = [
            Row { id: 2, title: "b2" },
            Row { id: 4, title: "d" },
            Row { id: 1, title: "a" },
        ];

        let patches = diff_by_key(&old, &new, |row| row.id);

        assert!(patches.contains(&CollectionPatch::Delete { key: 3, index: 2 }));
        assert!(patches.contains(&CollectionPatch::Insert { key: 4, index: 1 }));
        assert!(patches.contains(&CollectionPatch::Move {
            key: 2,
            from: 1,
            to: 0,
        }));
        assert!(patches.contains(&CollectionPatch::Update { key: 2, index: 0 }));
        assert!(!is_content_only_update(&patches));
    }

    #[test]
    fn diff_empty_and_identical_collections() {
        let rows = [Row { id: 1, title: "a" }, Row { id: 2, title: "b" }];
        assert!(diff_by_key::<_, u32, _>(&[], &[], |row: &Row| row.id).is_empty());
        assert!(diff_by_key(&rows, &rows, |row| row.id).is_empty());
        assert!(is_content_only_update(&diff_by_key(&rows, &rows, |row| {
            row.id
        })));
    }

    #[test]
    fn head_insertion_emits_zero_moves_via_lis() {
        let old = [
            Row { id: 1, title: "a" },
            Row { id: 2, title: "b" },
            Row { id: 3, title: "c" },
        ];
        let new = [
            Row {
                id: 99,
                title: "new",
            },
            Row { id: 1, title: "a" },
            Row { id: 2, title: "b" },
            Row { id: 3, title: "c" },
        ];
        let patches = diff_by_key(&old, &new, |row| row.id);
        assert_eq!(patches, vec![CollectionPatch::Insert { key: 99, index: 0 }]);
    }
}
