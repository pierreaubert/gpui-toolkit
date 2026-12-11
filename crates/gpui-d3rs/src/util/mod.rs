//! Internal utilities for d3rs.

#[cfg(any(feature = "gpui", test))]
pub(crate) mod bucket_cache;
pub(crate) mod scratch;
