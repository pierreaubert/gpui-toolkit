# Unreleased

# 0.11.2

## Performance

- Added per-`ViewHandle` `LAST_APPLIED` state deduplication so
  `apply_snapshot` skips 120 Hz `[NSView setFrame:]` / `setHidden:` ObjC
  calls when `(MacRect, visible)` is unchanged.
- Replaced intermediate `serde_json::Value` allocations in
  `gpui_macos_platform_views_snapshot_json` with direct typed
  `SnapshotJsonEntry` serialization.
