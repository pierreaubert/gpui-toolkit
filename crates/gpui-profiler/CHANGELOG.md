# Unreleased

# 0.11.1

## Fixed

- Replaced `assert!(cfg!(feature = "global-allocator"), ...)` in
  `AllocationBudget::assert_contains` with a `#[cfg(not(feature = "global-allocator"))]`
  panic guard to eliminate `clippy::assertions_on_constants` warnings.

# 0.11.0

# 0.10.3

## Added

- Expanded allocation-count profiling with documented probes and an
  `alloc_probe` example refresh.
