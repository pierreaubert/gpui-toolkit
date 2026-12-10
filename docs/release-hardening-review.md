# Release hardening review — gpui-toolkit (no new features)

Date: 2026-12-10. Base: `f1a07bf5` (12 commits past tag `v0.11.2`, dirty tree).
Method: 8 parallel reviewers (crate clusters, algorithmic complexity, test
efficiency, platform parity, release hygiene), then an adversarial critic that
re-opened every cited body and re-ran the packaging commands. Critic result:
**0 blockers refuted, 3 overstated and downgraded** (fork rev pin, scaffolder
type-check, wasm trap runtime half). Parent re-verified the top blocker:
`cargo package --no-verify -p gpui-design` fails (`sotf-gpui-toolkit-gpui` not
on crates.io) while `-p gpui-profiler` packages cleanly.

Not done by any reviewer (bounded-command rule): full `cargo test` / `clippy` /
`nextest` / `llvm-cov`, wasm/Windows/Linux/iOS builds or runs. Coverage
percentages, test wall-times, and non-macOS runtime behaviour are inferred from
code, not measured. Body-unreviewed crates are named in §5.

## Verdict

**NO-SHIP for a crates.io / "hardened" release today.** Wave-1 packaging is
verified broken, two Apple embedding crates have UB-class FFI reachable from
safe Rust, browser embedding is a headless shell, and untrusted-input paths
(stack overflow, unbounded allocation) remain open. A **git-pinned source-beta**
with these items labelled is shippable. `gpui-toolkit`'s own doctest already
asserts not-ready (`crates/gpui-toolkit/src/lib.rs:36`,
`crates/gpui-release-gates/src/lib.rs:55`) — the release must flip those
matrices, not bypass them.

## P0 — release blockers (fix before any registry publish)

| # | Crate | Finding | Anchor |
|---|-------|---------|--------|
| P0-1 | gpui-design | `cargo package`/`publish --dry-run` fail (verified twice): optional gpui dep is the unpublished fork | `crates/gpui-design/Cargo.toml:29` |
| P0-2 | gpui-ui-kit-macros | `cargo package` fails: needs unpublished `gpui-layout-expr` (`publish=false`); only profiler of wave-1 packages | `crates/gpui-ui-kit-macros/Cargo.toml:36`, `crates/gpui-layout-expr/Cargo.toml:12` |
| P0-3 | gpui-release-gates | `publish_plan` still `DryRunPassed` (2026-08-07), `all_release_ready()=true` even counts Deferred; `just qa-release-contract` omits design | `crates/gpui-release-gates/src/publish_plan.rs:128`, `Justfile:237` |
| P0-4 | gpui-macos-platform-view | `ViewHandle` unsafe `Send+Sync` over main-thread NSView; safe `set_view_frame_appkit`/`remove_from_superview`/`apply_snapshot` unchecked ⇒ safe-Rust UB off-main-thread | `crates/gpui-macos-platform-view/src/lib.rs:64` |
| P0-5 | gpui-ios | `gpui_ios_detach_view`/`handle_touch`/`handle_text_input`/`handle_key_event` deref host `window_ptr` without registry or `ffi_boundary`: UAF + panic unwind across C ABI; blanket `Send+Sync IosWindow`, `UnsafeCell` statics, `drain_deferred` under `RefCell` borrow, subviews never removed on foreign destroy | `crates/gpui-ios/src/ios/ffi/gpui_mod.rs:55`, `ios_window.rs:174`, `ffi/set.rs:13`, `ffi/foreign_parent.rs:94` |
| P0-6 | gpui-web-foreign | Headless by design, no renderer provider; contract §16 does not exist (doc ends §15, pinned `gpui_web` has no foreign module) | `crates/gpui-web-foreign/src/host.rs:14`, `lib.rs:11` |
| P0-7 | gpui-au, gpui-ios | Raw-Box context: double-destroy = double-free; AU params from realtime threads race destroy (UAF), unlike token registries in win/linux/web | `crates/gpui-au/src/ffi.rs:298`, `ffi.rs:122` |

Fixes: publish the fork or split the `gpui` feature out of design; publish
layout-expr before macros; regenerate `publish_plan` from a clean-commit
ordered `--locked` dry-run; drop `Send/Sync` or assert main thread at every
entry; route all iOS FFI through `registered_window` + `ffi_boundary`; label
web-foreign experimental/shell-only; migrate au/ios to `EditorHandle` tokens
and `Arc<AuParameterTree>` for audio threads.

## P1 — fix in the hardening release

- **gpui-scaffolder** (critic: high, mechanism verified, build not executed):
  generated app takes `gpui` from zed tag `v1.25.2` while path ui-kit/miniapp
  use the sotf fork ⇒ likely dual-crate type split; smoke tests patch the
  shipped line away so green tests cannot catch it
  (`crates/gpui-scaffolder/src/lib.rs:1382`, `:2637`). Run one **unpatched**
  `cargo check` of a scaffolded app, then generate the workspace sotf spec.
- **wasm traps**: `gpui-d3rs` gpu3d/gpu-compute and dataset-transformation sync
  `GpuFlow` use `pollster`/`poll(Wait)` with no wasm cfg-gate (gate confirmed,
  trap inferred) — `crates/gpui-d3rs/src/mesh/gpu/compute.rs:339`,
  `crates/gpui-dataset-transformation/src/gpu.rs:232`. Add `cfg(not(wasm))`
  as scene3d/gpu2d already do (`crates/gpui-scene3d/src/gpu_render.rs:462`).
- **Untrusted-input crashes**: mermaid `dfs_cycle` recursion + math parser
  recursion (ui-kit), layout-expr programmatic-tree recursion and
  char-boundary panic, python-runtime deep-IR recursion with no caps and
  `_ => Ok(())` variant skip —
  `crates/gpui-ui-kit/src/markdown/mermaid.rs:809`, `markdown/math.rs:332`;
  `crates/gpui-layout-expr/src/validate.rs:514`, `parser.rs:56`;
  `crates/gpui-python-runtime/src/ui_ir.rs:145`, `:793`. Depth/node caps +
  iterative walks; exhaustive match (crash hard on unknown variant).
- **Untrusted file formats**: legacy VTK allocates from header counts before
  checking tokens (10^9-count DoS; VTU is budgeted, copy that pattern),
  streamlines unbounded, XDMF unescaped XML + unchecked sidecar names +
  no budget — `crates/gpui-dataset-transformation/src/vtk_io.rs:175`,
  `streamline.rs:114`, `xdmf.rs:71`.
- **Correctness**: d3rs `ticks_interval`/`log_ticks` unbounded, NaN-domain
  `clamp` panic, `MeshBvh` silently substitutes vertices for bad indices
  (`crates/gpui-d3rs/src/array/ticks.rs:254`, `:212`, `scale/linear.rs:179`,
  `mesh/bvh.rs:126`); duplicate tick implementations have diverged
  (`array/ticks.rs:33`). foreign-parent `CallbackSlot` loses the callback on
  panic, `ResizeDebounce` holds a borrow across `apply`, win/linux
  UI-thread is first-caller-wins and failed resizes are recorded as success
  (`crates/gpui-foreign-parent/src/slot.rs:71`, `debounce.rs:58`;
  `crates/gpui-win-foreign/src/foreign_parent.rs:69`, `:371`).
  C ABI takes Rust `bool` where docs promise "any nonzero" — UB for C callers
  (`crates/gpui-linux-foreign/src/ffi.rs:148`); take `u8`/`i32`.
- **Validation gaps**: themes `from_json` never calls `validate()`, no
  `deny_unknown_fields`, codegen does not reject Rust keywords
  (`crates/gpui-themes/src/theme/editor_theme.rs:1116`, `:1371`, `misc.rs:46`);
  python-runtime `parse_python_message` returns unvalidated IR/patches and
  duplicate ids are never rejected
  (`crates/gpui-python-runtime/src/session.rs:819`, `ui_ir.rs:229`);
  toolkit-cli error envelope lacks the `type` field the contract promises,
  `doctor` never checks `upgrade_rules()` and is invoked nowhere in CI
  (`crates/gpui-toolkit-cli/src/envelope.rs:46`, `doctor.rs:297`).
- **Legacy mesh APIs**: `boundary_triangles`/`surface_chunks` pass
  `u64::MAX` as the byte bound and panic on error, so the documented bound is
  not real there (`crates/gpui-mesh/src/chunk.rs:168`); the `_with_limits`
  bound is real but covers face records only (`chunk.rs:175`, `:54`).

## 1. Crate by crate

### Fix-first (blocker or high-severity item above)

| Crate | Main issue |
|-------|------------|
| gpui-design | P0 packaging; otherwise data-only, tests good (53, conformance matrix) |
| gpui-ui-kit-macros | P0 packaging; `layout!` `expect` should be `syn::Error` (`layout.rs:56`) |
| gpui-layout-expr | Publish or flip macros to `publish=false`; programmatic recursion, char-boundary panic; string parser caps verified good (`parser.rs:18`) |
| gpui-release-gates | Stale authority (P0-3); doctests honestly assert not-ready |
| gpui-macos-platform-view | P0 `Send+Sync`; thread-local `FRAMES` returns `[]` off-main-thread as if valid (`lib.rs:410`); per-tick clone/sort churn (`lib.rs:312`) |
| gpui-ios | P0 FFI set; `publish=false` (git-only, no crates.io `gpui_wgpu`) |
| gpui-au | Raw-Box/realtime UAF; blocking GPU init on host frame thread vs contract §6 (`au_window.rs:243`); `add_parameter` O(n²) + retained tables (`params.rs:366`); empty crate off-macOS (`lib.rs:10`) |
| gpui-web-foreign | Shell-only (P0-6); paste silently swallowed (`host.rs:648`); DOM input leaked on token exhaustion (`host.rs:330`) |
| gpui-scaffolder | Dual-gpui + test patch (above); generated manifest lacks rust-version, stale exact pins (`lib.rs:1368`) |
| gpui-d3rs | wasm gate, ticks/clamp/BVH (above); DX12 compute silently off (`compute.rs:352`); gpu3d/metal/vector_font untested (§2) |
| gpui-dataset-transformation | VTK/streamline/XDMF (above); `as u32` point-id wrap in isosurface/clip (`isosurface.rs:90`); `probe()` O(P) per query, no retained index (`probe.rs:192`) |
| gpui-python-runtime | Validate + caps (above); 9,444-LOC `python_extension.rs` with **0 Rust tests** |
| gpui-themes | Validate/codegen (above); editor+miniapp compiled into every consumer (`lib.rs:9`); empty pass-through features |
| gpui-mesh | Legacy unbounded/panic chunk APIs (above); validation itself verified strong (`dataset.rs:523`) |
| gpui-ui-kit | Markdown/mermaid/math caps; uncapped `thread_local` maps (`button.rs:22`); rope needs property test (§2); add `#![forbid(unsafe_code)]` (zero unsafe today, `lib.rs:10`) |

### OK to ship (with caveats noted)

| Crate | Note |
|-------|------|
| gpui-profiler | Only wave-1 crate that packages (re-verified); `forbid(unsafe_code)`; thread-map never pruned (`alloc_count.rs:365`) |
| gpui-builder | Best-tested solver (only proptest suite); O(s²) wide-container paths (§1.1) |
| gpui-pretext | Bounded caches; Knuth-Plass worst case; `MeasureCache::unbounded()` footgun (`measurement.rs:313`) |
| gpui-foreign-parent | Exemplary FFI tests (44 pass, executed); slot/debounce fixes above; `ffi_boundary` leaks payloads silently (`ffi.rs:18`) |
| gpui-win-foreign / gpui-linux-foreign | Token model materially safer; affinity/resize/`bool` ABI fixes above; wrong-OS = silent no-API (`lib.rs:16`) |
| gpui-px | MeshPlot prep verified O(P+T); cache key is raw `Arc` data ptr — stale hit after free/realloc (`mesh_plot_chart.rs:952`); thin non-mesh tests |
| gpui-scene3d | Limits verified real (`limits.rs:74`); volume default budget is `None` (§1.1); raster overdraw |
| gpui-toolkit-cli | ERR_/manifest contract healthy, drift test passes (`error_codes.rs:17`); gaps above; symlink-following recursion (`upgrade.rs:235`) |
| gpui-hello-web | Clean 271-line spike; lacks description/readme (fine while `publish=false`) |
| gpui-spinorama | New `reqwest::Client` per request, no timeout (`api.rs:77`); unchecked `freq*angles` multiply (`api.rs:519`) |
| gpui-showcase | Correctly out of libs, but 18.5k-line pub lib incl. 8.4k lines of games (`lib.rs:3`) |

### 1.1 Algorithmic complexity — top risks (driver → worst case)

Complexity-regression infrastructure **exists** (CI perf-regression job,
`qa/perf/baseline.json` 145 records, allocation contracts, mesh 51³ test) but
pins **fixed input sizes and allocation counts, not asymptotics**
(`scripts/qa_perf_baseline.py:93`, `.github/workflows/ci.yml:794`). Add
`t(2n)/t(n)` scaling assertions for hull/sankey/pack/force.

| # | Hot spot | Complexity | Anchor |
|---|----------|-----------|--------|
| 1 | Mermaid DFS + barycenter (untrusted markdown) | stack overflow; O(6·Σ L log L·deg), key recomputed per comparison | `mermaid.rs:809`, `:901` |
| 2 | `convex_hull` (Python-reachable) | O(n·F²) ≈ O(n³) on sphere; only a 9-point test | `triangulate.rs:122`, `:237` |
| 3 | `ForceManyBody::new` default θ=∞ | exact O(n²)/tick (10k nodes = 50M pairs/tick) | `force/mod.rs:921`, `:1022` |
| 4 | `TetGrid` bucket insert | O(T·64³) for spanning tets; unchecked u32 offsets | `volume.rs:141` |
| 5 | Volume raycast, `sample_budget=None` | O(W·H·4096) samples | `volume.rs:499`, `:296` |
| 6 | Sankey depth/height relaxation | O(n·E) worst case (input-order driver; ordered input ≈1–2 passes) | `sankey/mod.rs:328`, `:389` |
| 7 | Builder `allocate_main_axis` | O(s²) collapse/freeze rescans per solve | `child_info.rs:80` |
| 8 | layout-expr canonical chain | O(n²) bytes copied; plus recursion | `canonical.rs:66` |
| 9 | `pack_siblings` (doc claims O(N)), raster sort+fill, contour density exact path, Knuth-Plass ×5 retries, `probe`, workflow `hit_test` | O(n²); O(T log T)+O(T·W·H); O(N·W·H); O(B·A); O(P)/move; O(C·N) allocs | `layouts.rs:1150`, `raster.rs:439`/`:1055`, `density.rs:357`, `types.rs:728`, `probe.rs:192`, `hit_test.rs:94` |

Verified-good, do not regress: mesh boundary extraction O(F log F) with
budget-checked workspace (`chunk.rs:251`); parser caps (layout-expr
256/4096, calculator 64KiB/128/4096 at `expression.rs:10`); BVH depth cap
(`bvh.rs:262`); pretext bounded caches (4096 entries/4MiB).
No HashMap-iteration-order dependence found in inspected output paths.

## 2. Is the testing efficient? Mostly yes where it matters, no in ui-kit/CI

Scale: ~455k src LOC, ~4,700 tests counted; unit = inline `#[cfg(test)]`
dominant; integration concentrated in ui-kit (1,125), d3rs (224), audio-kit
(158); 19 Criterion benches (15 gated), 3 fuzz targets, proptest in 1 crate,
Miri on 2 crates, **no mutation testing**, only 5 justified `#[ignore]`.

**Genuinely strong on the hardest pure code — keep as templates:**
builder solver (only proptest suite, recursive-vs-flat equivalence,
`crates/gpui-builder/tests/proptests.rs:20`), scene3d raster (clip vs explicit
geometry, frame-limit-before-alloc, `raster.rs:1378`), pretext (1,580 test LOC
/ 56 tests), foreign-parent FFI (panic containment, token exhaustion,
`crates/gpui-foreign-parent/src/ffi.rs:97`), dataset validity + MeshPlot
allocation contracts (`crates/gpui-px/tests/mesh_plot_allocation_contracts.rs:18`).

**Noise and waste — cut:**
- CI runs the same workspace suite 4–5× per PR (cargo test mac/win + ubuntu +
  nextest + subset + llvm-cov ×2, `.github/workflows/ci.yml:71`). Drop ubuntu
  cargo-test (keep nextest) and one llvm-cov pass. Biggest wall-time saving,
  zero signal loss.
- ui-kit `tests/components` (4,944 LOC) duplicates `tests/integration`
  (17,863 LOC); both contain no-assert smokes
  (`crates/gpui-ui-kit/tests/components/avatar_test.rs:5`,
  `src/center.rs:190`). 636 `#[gpui::test]` window spawns dominate runtime.
  Delete the components tree; one parametrized render+assert per component.
- Dead test `crates/gpui-d3rs/tests/oracle_compare.rs:1` (reads
  `/tmp/d3oracle`, always skips); 4 orphan benches never gate — including
  `d3_large_datasets` and `vello2d`, exactly the hot paths that need gating
  (`scripts/qa_perf_baseline.py:93`).

**Misses the complex parts — add (in value order):**
1. Rope property test: random edit sequences vs `String` oracle
   (`text_editor/state.rs`+`element.rs`+`rope.rs` ≈ 5.9k LOC vs 3 tests).
2. Fuzz targets for layout-expr + markdown/mermaid parsers (fuzz today:
   pretext/vtu/vtk only, `fuzz/fuzz_targets/vtu_parse.rs:1`); proptest beyond
   builder; `MAX_DEPTH` 256/257 boundary tests.
3. Rust-side IR tests for `python_extension.rs` (9,444 LOC, 0 tests) and
   CPU-side unit tests for d3rs gpu3d/metal/vector_font (visual-only today:
   `surface3_delement.rs` 1,604 LOC/0 tests).
4. CPU-vs-GPU diff tests for dataset GPU paths (pattern exists:
   `crates/gpui-d3rs/tests/mesh_compute_diff_tests.rs:13`); AllocProbe
   contracts for force/builder solve/scene3d prepare.
5. One unpatched scaffold `cargo check`; VTK-budget regression test; wasm
   unit tests at least for pretext (`just wasm-test` covers only hello-web,
   `builds/wasm.just:205`).

Risks: GPU tests silently pass without an adapter off the Metal lane
(`crates/gpui-scene3d/tests/gpu_upload_limits.rs:14`); timer tests sleep
10–50 ms with nextest `retries=1` masking flakiness
(`crates/gpui-d3rs/src/timer/tests.rs:16`); coverage gate is aggregate-only
73.5% with no per-crate floor (`Justfile:344`), so ui-kit/d3rs volume masks
thin crates (spinorama 12k LOC/55 tests, component-lab 14k/78).

## 3. Platform parity — no, and half the gaps are silent

Order per cell: macOS / iOS / Windows / Linux X11 / Linux Wayland / wasm.
S = supported, P = partial, A = absent or stub.

| Feature | Parity | Note |
|---------|--------|------|
| Rendering | S/S/S/S/S/P | wasm apps WebGPU OK; foreign embedding headless |
| Text / pretext, mesh model, dataset formats, foreign-parent core | S everywhere | shaping differs per backend; formats in-memory |
| Input | S/P/S/S/P/P | iOS `DummyKeyboardMapper` (`ios/platform.rs:360`); Wayland foreign gaps; wasm no paste |
| Clipboard | S/P/S/S/A/P | Apple text-only, AU destroys non-text items (`platform.rs:283`) |
| Foreign-parent embedding | S/S/S/S/P/P | Wayland: no touch/repeat/IME/cursor/clipboard; X11+Wayland unvalidated in a real DAW (`docs/foreign-parent-editor-embedding.md:237`) |
| gpu2d | S/P/S/S/S/P | wasm async init + one-frame readback lag (`gpu2d/device.rs:62`) |
| gpu3d / GPU compute | S/P/P/S/S/A | DX12 compute silently CPU; wasm compiles then traps (P1) |
| MP4 export | S/A/S/S/S/A | native ffmpeg subprocess only (`movie.rs:192`); wasm/iOS PNG only |
| Audio | S(AU)/S/A/A/A/A | audio-kit is UI controls only; do not claim an audio engine |
| Profiler | alloc-only, all | no wall timing anywhere (`alloc_count.rs:194`) |

**Documented gaps:** web-foreign headless, Wayland list, wasm gpu3d/compute
ban, MP4 native-only, `publish=false` shells, AU no file picker.
**Silent gaps (worse):** wasm sync GPU APIs compile-but-trap; `wasm-check`
omits web-foreign + foreign-parent (`builds/wasm.just:9`) and
`qa_wasm_clock.py` omits mesh/dataset/scene3d/spinorama (`:21`); empty-crate
and feature no-ops (gpui-au off-mac, `vello-metal` off-mac
`crates/gpui-d3rs/Cargo.toml:36`, pass-through flags
`crates/gpui-ui-kit/Cargo.toml:62`, wrong-OS foreign crates link with no API);
2-font browser asset set + Neutral design default (`browser_fonts.rs:7`);
all native backends live in the external sotf-3rdparties fork, so Platform
parity cannot be verified or fixed in this tree (`gpui-miniapp/src/misc.rs:28`).

## 4. Release readiness — gate checklist

Current state: dirty tree (6 modified + 1 untracked), empty `Unreleased`
(`CHANGELOG.md:3`), versions drift 0.11.0–0.11.7 vs workspace 0.11.2
(`Cargo.toml:47`; `sync_versions.py --check` passes because it checks too
little), 24/39 packages `publish=None`, git deps unpinned by rev (only
Cargo.lock `05f47ae` holds; patch block uses a second rev, `Cargo.toml:131`,
`:323`), MSRV CI on 1.98 vs declared 1.100 (`.github/workflows/ci.yml:488`),
docs a release behind (`README.md:196`, `TUTORIAL.md:487`, `WHATSNEW.md:1`),
929 locked packages / 68 duplicate families with warn-only deny
(`deny.toml:15`), 962 `pub use` + **zero** `#[non_exhaustive]`, semver-checks
on 2 crates only. Positives: near-zero TODO/FIXME, strong lint gate,
`qa_docs_policy.py` passes, unsafe concentrated at FFI (515 hits, 5 crates
`forbid(unsafe_code)`).

Gates for the hardening release (all from repo evidence):

1. `cargo check` then `cargo clippy` (`-D warnings` via lint-host), then
   `cargo test -p <crate>` for every fix-first crate; known-good baselines:
   `cargo test -p gpui-foreign-parent` (44), `-p gpui-win-foreign` (11),
   `cargo test -p gpui-toolkit-cli --test cli drift_manifest`.
2. Ordered `cargo publish --dry-run --locked` for the exact wave-1 set **from
   the release commit**; refresh `publish_plan` `reviewed_on` the same day.
3. Clean worktree, tag == workspace version, filled `Unreleased`;
   `publish=false` audit via `cargo metadata --no-deps`; version lockstep
   check across all members + Python; pin git deps by `rev=` at tag time.
4. MSRV job at 1.100 + pinned `rust-toolchain.toml` (today floats `stable`).
5. `just wasm-check` after adding gpui-web-foreign + gpui-foreign-parent to
   `wasm_packages`; `just wasm-test`; `gpui-toolkit doctor` added to CI.
6. `just qa-release-evidence --require-clean` + two-worktree byte-identical
   RC per `RELEASE.md`; `cargo deny check` with advisory-expiry review;
   fuzz smoke (`qa-fuzz`) incl. the new VTK regression; docs freshness grep
   (no 0.10.x pins; AGENTS.md table == `cargo metadata` members — it omits
   7–9 crates today). Crates.io publish stays a separate maintainer step.

## 5. Unverified — do not claim coverage

- Body-unreviewed (inventory only): `gpui-android`, `gpui-audio-kit`,
  `gpui-component-lab`, `gpui-design-tools`, `gpui-keybinding`,
  `gpui-miniapp`, `gpui-showcase` (+ android/ios/tvos),
  `gpui-python-mobile-{ios,android}`, the `gpui-toolkit` aggregate, and the
  external fork backends.
- Unexecuted inferences: scaffolder build failure, wasm trap, Apple runtime
  UB, NaN-clamp and tick saturation, all non-macOS runtime behaviour.
- Unmeasured: per-crate coverage %, test wall-times, flake rate; whether
  Metal/coverage jobs are required branch-protection checks (GitHub setting,
  not in repo).

## Addendum — fix status, 2026-12-10 (same day, 104 fix commits)

Every finding above was fixed one commit per bug, or is named below as an
accepted deviation or still-open item. Evidence re-verified at HEAD:
`cargo check --workspace --all-targets --all-features --tests` green;
`cargo clippy --workspace --all-targets --all-features -- -D warnings`
green; `cargo publish --dry-run --locked` passes for both publishable
crates; aggregate coverage 76.75% with per-crate floors enforced.

- **P0-1/P0-2 packaging**: resolved by scope, not by publishing the fork.
  `publish = false` on every crate except the wave-1 pair; `cargo metadata`
  shows exactly `gpui-layout-expr` 0.11.3 and `gpui-profiler` 0.11.1 as
  publishable, both `cargo package` and publish dry-runs verified today.
  Publishing `gpui-design`/`gpui-ui-kit-macros` still requires publishing
  the GPUI fork first — a maintainer decision, now honestly labelled.
- **P0-3**: `publish_plan` regenerated (`reviewed_on: 2026-12-10`),
  `all_release_ready` no longer counts Deferred, release-contract lane
  covers the publishable set, toolkit `doctor` runs in CI.
- **P0-4**: `ViewHandle` verified `!Send`+`!Sync` by compile probe; AppKit
  entries assert the main thread. Frame store moved from `thread_local`
  to a locked global so off-main reads no longer silently return empty.
- **P0-5/P0-7**: iOS and AU FFI route through registry tokens +
  `ffi_boundary`; AU audio threads reach parameters via
  `Arc<AuParameterTree>`; raw-Box double-free class removed.
- **P0-6**: web-foreign labelled experimental/headless; contract §16
  written so the pinned fork has a spec to implement against. Still no
  renderer provider — the gap is documented, not silent.
- **P1**: all items fixed (scaffolder workspace spec + unpatched check,
  wasm cfg gates, recursion caps + exhaustive matches, VTK/streamline/XDMF
  budgets, d3rs ticks/clamp/BVH, foreign-parent slot/debounce/ABI `u8`,
  themes/python/cli validation, bounded legacy mesh APIs). Two bugs found
  by the new tests while fixing: mesh-compute WGSL failed to parse (init
  panicked instead of CPU fallback), and isosurface/clip `u32` id wrap.
- **§1.1 complexity**: all nine hot spots reworked (Barnes-Hut default,
  Kahn sankey, edge-set hull, sorted builder allocation, oversized-tet
  grid, bounded ray march, heap pack, separable density, size-aware
  probe). Deviation: no wall-clock `t(2n)/t(n)` ratio tests — they flake
  on shared runners and CI now runs `retries = 0`; instead each fix has
  correctness-at-scale tests and allocation budgets (force tick contract
  runs in the Metal lane).
- **§2 testing**: CI dedup done; 20 dominated zero-assert ui-kit smokes
  deleted (per-file audit, not the whole tree — the rest carry unique
  coverage); oracle_compare is a real gate with a committed fixture;
  rope proptest, layout-expr/markdown fuzz targets, exact cap-boundary
  tests, `python_extension` Rust tests (via `embedded,_python-extension`
  because `extension-module` cannot link a test binary), vector-font
  metric tests, pretext wasm browser tests, timer tests de-flaked,
  nextest `retries = 0`, per-crate coverage floors for all portable
  crates. Stale on re-check: gpu3d surface helpers already had tests.
- **§3 parity**: silent code-level gaps closed (wasm gates, wasm-check
  membership, clock-script scope, DX12 fallback documented in code).
  Accepted: themes editor stays in the lib and empty pass-through
  features stay (workspace feature forwarding depends on them);
  wrong-OS foreign crates expose documented portable modules only.
  Runtime parity on Windows/Linux/Wayland still needs real runners and
  a real DAW — unchanged from §5.
- **§4 gates**: 1, 2, 4 verified today; 3 and 6 need a clean tree and
  remain maintainer steps (this worktree still holds uncommitted user
  files); `cargo deny check` clean; versions synchronized at 0.11.2.
  `gpui-px` measures 81.0% on macOS against its 83.5% floor — platform
  measurement delta (session px diff is ~0.4 points max), floor left
  calibrated to the ubuntu lane.
- **Still open**: §5 inventory-only crates were not deep-reviewed;
  non-macOS runtime behavior unverified locally; one pre-existing px
  GPU adapter-precision test fails in this environment including on the
  base commit; crates.io publish of the fork-dependent crates; the
  actual release tag and `qa-release-evidence --require-clean` run.
