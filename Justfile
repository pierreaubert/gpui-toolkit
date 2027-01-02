# --------------------------------------------------------- -*- just -*-
# GPUI Toolkit workspace tasks
# ----------------------------------------------------------------------

cargo := `if command -v mbx >/dev/null 2>&1; then echo mbx; else echo cargo; fi`
# cargo := 'cargo'

set dotenv-load := true

default:
	just --list

import 'builds/linux.just'
import 'builds/windows.just'
import 'builds/cross.just'
import 'builds/wasm.just'

# ----------------------------------------------------------------------
# VARIABLES
# ----------------------------------------------------------------------

features := "--features autoeq,gpu-2d,gpu-3d,reqwest,spinorama,tokio,urlencoding"
# Host-wide checks on Linux exclude targets whose runtime belongs to another OS.
host_excludes := if os() == "linux" { "--exclude gpui-au --exclude gpui-android --exclude gpui-ios --exclude gpui-showcase-android --exclude gpui-showcase-ios --exclude gpui-showcase-tvos --exclude gpui-hello-web --exclude gpui-web-foreign --exclude gpui-win-foreign" } else { "" }
cross_packages := "-p gpui-audio-kit -p gpui-builder -p gpui-component-lab -p gpui-d3rs -p gpui-design -p gpui-design-tools -p gpui-keybinding -p gpui-miniapp -p gpui-pretext -p gpui-px -p gpui-python-runtime -p gpui-scaffolder -p gpui-themes -p gpui-ui-kit -p gpui-ui-kit-macros"
public_core_packages := "-p gpui-audio-kit -p gpui-builder -p gpui-d3rs -p gpui-design -p gpui-keybinding -p gpui-pretext -p gpui-px -p gpui-themes -p gpui-ui-kit -p gpui-ui-kit-macros"

android_sdk_root := env_var_or_default("ANDROID_HOME", env_var_or_default("ANDROID_SDK_ROOT", "/opt/homebrew/share/android-commandlinetools"))
android_ndk_version := env_var_or_default("ANDROID_NDK_VERSION", "27.2.12479018")
android_java_home := env_var_or_default("JAVA_HOME", "/Applications/Android Studio.app/Contents/jbr/Contents/Home")

# QA / coverage settings
# The gate is a ratchet, not an aspirational value that leaves `just qa` red.
# Raise this floor whenever the measured portable-core coverage improves; the
# release target remains 90% (documented in qa.md).
cov_threshold := "73.5"
cov_ignore_regex := '.*/(tests|benches|examples|target|crates/3rdparties|crates/gpui-au|crates/gpui-android|crates/gpui-ios|crates/gpui-miniapp|crates/.*/bin)/.*'
cov_summary := "target/qa/cov/summary.json"
cov_report := "target/qa/cov/report.md"
perf_baselines := "qa/perf"
perf_current := "target/qa/perf/current.json"
perf_report := "target/qa/perf/report.md"
# Cross-process Criterion runs on shared developer/CI hosts show up to ~18%
# paired variance even after warm-up. Keep this a hard gate, but reserve failure
# for a material slowdown above the observed envelope.
perf_threshold := "20"
perf_noise_floor_ns := "150"

# ----------------------------------------------------------------------
# TEST / QA
# ----------------------------------------------------------------------

[group('check')]
check:
	{{cargo}} check --workspace --all-targets --all-features --tests

[group('lint')]
lint: lint-host

[group('lint')]
lint-host:
	cargo clippy --workspace  --all-targets --all-features -- -D warnings

[group('lint')]
lint-all: lint-host lint-ios-rust

[group('lint')]
lint-ios-rust:
	RUSTFLAGS="-D warnings" {{cargo}} build -p gpui-showcase-ios --target aarch64-apple-ios-sim --release {{features}}

alias clippy := lint

[group('test')]
test-examples:
	@echo "Building gpui-ui-kit examples..."
	{{cargo}} build --examples -p gpui-ui-kit {{features}}
	@echo "All gpui-ui-kit examples compiled successfully"

alias test := ntest
alias tests := ntest

[group('test')]
ntest:
	# GPUI's test selectors require debug assertions; use Cargo's test profile.
	GIT_CONFIG_GLOBAL=/dev/null {{cargo}} nextest run --profile ci --no-fail-fast --workspace {{host_excludes}} {{features}}

[group('qa')]
qa-miri:
	{{cargo}} miri test -p gpui-pretext --lib --tests

[group('qa')]
qa-fuzz:
	bash scripts/qa_fuzz_check.sh

# Wolfram oracles for mathematical constants asserted by Rust tests
# (skips when wolframscript is absent; QA_REQUIRE_WOLFRAM=1 to require it).
[group('qa')]
qa-wolfram:
	bash scripts/qa_wolfram_check.sh

[group('qa')]
qa-gpui-conformance:
	mkdir -p target/gpui-conformance
	{{cargo}} test -p gpui-design-tools {{features}}
	{{cargo}} test -p gpui-component-lab {{features}}
	{{cargo}} run -p gpui-design-tools --bin gpui-validate-design-tokens {{features}} -- --report-json target/gpui-conformance/design-tokens.json --report-markdown target/gpui-conformance/design-tokens.md
	{{cargo}} run -p gpui-component-lab --bin gpui-component-lab {{features}} -- --conformance --report-json target/gpui-conformance/component-lab.json --report-markdown target/gpui-conformance/component-lab.md

# Compile and exercise deterministic Apple host-boundary contracts. This is
# separate from simulator/DAW runtime gates, which still require a real host.
[group('qa')]
qa-apple-host-contracts:
	{{cargo}} test -p gpui-au
	clang -fsyntax-only -x c crates/gpui-au/include/gpui_au.h
	clang -fsyntax-only -x c crates/gpui-ios/include/gpui_ios.h
	clang -fsyntax-only -x c crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h
	{{cargo}} check -p gpui-ios --tests --target aarch64-apple-ios-sim

# Syntax-check the canonical C ABI headers for Linux and Windows foreign-parent bindings.
[group('qa')]
qa-foreign-headers:
	clang -fsyntax-only -x c crates/gpui-linux-foreign/include/gpui_linux_foreign.h crates/gpui-win-foreign/include/gpui_win_foreign.h

[group('qa')]
qa-gpui-obvious: qa-gpui-conformance
	{{cargo}} test -p gpui-ui-kit-macros {{features}}
	# gpui-builder intentionally has no optional workspace feature surface.
	# Do not forward the aggregate feature list used by its consumers.
	{{cargo}} test -p gpui-builder
	{{cargo}} check -p gpui-builder
	{{cargo}} test -p gpui-audio-kit {{features}} -- --test-threads=1
	# gpui-ui-kit has no gpu-2d/gpu-3d feature; exercise those via gpui-d3rs.
	{{cargo}} test -p gpui-ui-kit {{features}}
	{{cargo}} test -p gpui-ui-kit {{features}} --features bench --test allocation_contracts -- --test-threads=1
	{{cargo}} test -p gpui-ui-kit {{features}} --features bench --test text_input_corpus
	RUST_TEST_THREADS=1 {{cargo}} test -p gpui-d3rs {{features}}
	# MeshPlot allocation contracts use a process-global allocator; keep this
	# package serial so unrelated test-thread startup allocations cannot pollute
	# the zero-allocation hot-path assertions.
	{{cargo}} test -p gpui-px {{features}} -- --test-threads=1
	{{cargo}} tree -p gpui-design-tools {{features}}
	python3 scripts/qa_desktop_accessibility.py --output-json target/qa/accessibility/desktop-evidence.json --output-markdown target/qa/accessibility/desktop-evidence.md

# ----------------------------------------------------------------------
# QA SUITE
# ----------------------------------------------------------------------

# Host QA runs portable and Linux-capable checks. Apple adapter evidence runs
# only on macOS. Coverage runs after the other checks.
[group('qa')]
qa: qa-host
	@if [ "$(uname -s)" = "Darwin" ]; then just qa-apple; fi
	just qa-cov-check
	python3 scripts/qa_release_evidence.py
	@echo "Full QA suite passed"

[group('qa')]
qa-host: lint-host qa-scripts qa-api qa-prop qa-visual qa-mesh-wgpu-visual qa-mesh-cvd-color-scale qa-mesh-lod qa-perf qa-gpui-obvious qa-deps

[group('qa')]
[macos]
qa-apple: qa-scripts-apple qa-mesh-metal-visual qa-mesh-product-visual qa-mesh-cvd qa-mesh-compute qa-mesh-metal-memory qa-mesh-expanded-visual
	# The developer lane skips when paired reference captures are unavailable;
	# the release recipe below reruns it with a hard requirement.
	bash scripts/qa_mesh_cross_adapter_visual.sh
	bash scripts/qa_mesh_cross_adapter_expanded.sh

# Repeat the full QA suite and reject evidence that is not tied to a clean
# source revision. Platform recipes can be run first and required explicitly
# with scripts/qa_release_evidence.py --require-platform <lane>.
[group('release')]
[macos]
qa-release-evidence: qa
	QA_METAL_REQUIRED=1 bash scripts/qa_mesh_metal_visual.sh
	QA_PRODUCT_REQUIRED=1 bash scripts/qa_mesh_product_visual.sh
	QA_CVD_REQUIRED=1 bash scripts/qa_mesh_cvd.sh
	QA_COMPUTE_REQUIRED=1 bash scripts/qa_mesh_compute.sh
	QA_LOD_REQUIRED=1 bash scripts/qa_mesh_lod.sh
	QA_METAL_MEMORY_REQUIRED=1 bash scripts/qa_mesh_metal_memory.sh
	QA_CROSS_ADAPTER_REQUIRED=1 bash scripts/qa_mesh_cross_adapter_visual.sh
	QA_EXPANDED_REQUIRED=1 bash scripts/qa_mesh_cross_adapter_expanded.sh
	python3 scripts/qa_release_evidence.py --require-clean

[group('qa')]
qa-scripts:
	@PY=python3; if [ -x .venv/bin/python3 ]; then PY=.venv/bin/python3; fi; GIT_CONFIG_GLOBAL=/dev/null PYTHONPATH=scripts "$PY" -m unittest discover -s scripts/tests -p 'test_*.py'
	python3 scripts/qa_unsafe_policy.py
	python3 scripts/qa_design_tokens.py --self-test
	python3 scripts/qa_design_tokens.py --repo-root .
	python3 scripts/qa_wasm_clock.py
	python3 scripts/qa_embedded_assets.py
	bash -n scripts/run_linux_native_ui_smoke.sh
	bash -n scripts/qa_fuzz_check.sh
	bash -n scripts/qa_wolfram_check.sh
	bash -n scripts/qa_mesh_lod.sh
	python3 scripts/qa_desktop_accessibility.py --output-json target/qa/accessibility/desktop-evidence.json --output-markdown target/qa/accessibility/desktop-evidence.md

[group('qa')]
[macos]
qa-scripts-apple:
	bash -n scripts/run_macos_native_ui_smoke.sh
	bash -n scripts/run_apple_simulator_smoke.sh
	bash -n scripts/run_android_emulator_smoke.sh
	bash -n scripts/run_utm_linux_guest_native_ui_smoke.sh
	bash -n scripts/qa_mesh_cross_adapter_visual.sh
	bash -n scripts/qa_mesh_cross_adapter_expanded.sh
	bash -n scripts/run_utm_linux_native_ui_smoke.sh
	bash -n scripts/run_utm_windows_native_ui_smoke.sh
	bash -n scripts/qa_mesh_metal_visual.sh
	bash -n scripts/qa_mesh_product_visual.sh
	bash -n scripts/qa_mesh_cvd.sh
	bash -n scripts/qa_mesh_compute.sh
	bash -n scripts/qa_mesh_metal_memory.sh

# Local macOS capture uses the native host directly. UTM is reserved for the
# Linux and Windows desktop backends and is intentionally not part of hosted CI.
[group('qa')]
[macos]
qa-native-ui-macos:
	{{cargo}} build -p gpui-builder --features showcase --bin layout-showcase
	bash scripts/run_macos_native_ui_smoke.sh

[group('qa')]
[macos]
qa-native-ui-utm-linux:
	bash scripts/run_utm_linux_native_ui_smoke.sh

[group('qa')]
[macos]
qa-native-ui-utm-windows:
	bash scripts/run_utm_windows_native_ui_smoke.sh

[group('qa')]
[macos]
qa-native-ui-local: qa-native-ui-macos qa-native-ui-utm-linux qa-native-ui-utm-windows
	@echo "macOS, UTM Linux, and UTM Windows native UI evidence passed"

[group('qa')]
qa-api:
	python3 scripts/qa_docs_policy.py
	{{cargo}} check {{public_core_packages}} --lib --no-default-features
	RUSTDOCFLAGS="-D warnings" {{cargo}} doc {{public_core_packages}} --lib --no-deps --no-default-features
	CARGO_NET_OFFLINE=true GIT_CONFIG_GLOBAL=/dev/null {{cargo}} test -p gpui-scaffolder scaffolded_project_passes_cargo_check

# Freeze the all-feature public Rust surface that Python v2 must classify.
# rustdoc JSON currently requires nightly even though normal builds remain stable.
[group('qa')]
qa-python-rustdoc-inventory:
	python3 scripts/generate_python_rustdoc_inventory.py --build --check
	python3 scripts/check_python_v2_surface.py
	python3 scripts/generate_python_capabilities.py --check

# Public release contract. Registry wave 1 deliberately contains only the
# two GPUI-free packages, which pass package verification.
[group('qa')]
qa-release-contract: qa-api
	{{cargo}} package --locked -p gpui-layout-expr
	{{cargo}} package --locked -p gpui-profiler

# Build release assets locally. This never tags, pushes, publishes,
# signs, or uploads; those remain explicit maintainer actions.
[group('release')]
release-rc version:
	python3 scripts/release_rc.py {{version}}

[group('release')]
sync-version version:
	python3 scripts/sync_versions.py {{version}}

[group('release')]
check-version:
	python3 scripts/sync_versions.py --check

# Dependency, advisory, license, and source-origin policy. cargo-deny is the
# canonical release check; keeping it in `qa` prevents the policy from becoming
# report-only metadata.
[group('qa')]
qa-deps:
	{{cargo}} deny check
	python3 scripts/qa_zed_source_check.py
	python3 scripts/qa_pollster_check.py

# Property-based non-regression. If no proptest tests exist, this exits cleanly.
[group('qa')]
qa-prop:
	@echo "Running property-based tests..."
	bash scripts/qa_prop_check.sh

# Visual non-regression. macOS performs renderer-backed Metal capture and a
# strict diff against the versioned PR baseline; Linux adds native X11 smoke
# evidence while retaining renderer-independent goldens/conformance.
[group('qa')]
qa-visual:
	@echo "Running visual non-regression checks..."
	bash scripts/qa_visual_capture.sh

# Adapter-backed MeshPlot visual contract. Release CI should set
# QA_WGPU_REQUIRED=1 and use a machine with a usable WGPU adapter plus a
# promoted baseline directory.
[group('qa')]
qa-mesh-wgpu-visual:
	@echo "Running MeshPlot WGPU visual checks..."
	bash scripts/qa_mesh_wgpu_visual.sh

# Adapter-backed Metal MeshPlot capture. Release CI should set
# QA_METAL_REQUIRED=1 and use a macOS machine with a usable Metal device.
[group('qa')]
qa-mesh-metal-visual:
	@echo "Running MeshPlot Metal visual checks..."
	bash scripts/qa_mesh_metal_visual.sh

# Product-level paired MeshPlot capture with GPUI axes, labels, colorbar, and
# selected-cell overlay. Release CI should set QA_PRODUCT_REQUIRED=1.
[group('qa')]
qa-mesh-product-visual:
	@echo "Running high-level MeshPlot product visual checks..."
	bash scripts/qa_mesh_product_visual.sh

# Automated rendered-stimulus CVD screen. Release CI should set
# QA_CVD_REQUIRED=1 after a product capture on the reference host. Human CVD
# review remains a separate manual acceptance gate.
[group('qa')]
qa-mesh-cvd: qa-mesh-cvd-color-scale
	@echo "Running MeshPlot rendered CVD screen..."
	bash scripts/qa_mesh_cvd.sh

# Adapter-backed MeshPlot compute parity and timestamp evidence. Release CI
# should set QA_COMPUTE_REQUIRED=1 on a Metal machine with timestamp support.
[group('qa')]
qa-mesh-compute:
	@echo "Running MeshPlot compute parity/timing checks..."
	bash scripts/qa_mesh_compute.sh

# Adapter-backed MeshPlot drag-time LOD visual and frame-budget evidence.
# Release CI should set QA_LOD_REQUIRED=1 on a Metal reference host.
[group('qa')]
qa-mesh-lod:
	@echo "Running MeshPlot LOD visual/frame-budget checks..."
	bash scripts/qa_mesh_lod.sh

# Long-run native Metal driver-allocation, eviction, and teardown evidence.
# Release CI should set QA_METAL_MEMORY_REQUIRED=1 on a clean reference host.
[group('qa')]
qa-mesh-metal-memory:
	@echo "Running MeshPlot Metal memory lifecycle checks..."
	bash scripts/qa_mesh_metal_memory.sh

# Adapter-backed expanded MeshPlot state matrix. This deliberately stays
# separate from the six-case baseline: camera, displayed range, and NaN-mask
# state changes are compared exactly but are not baseline promotion cases.
[group('qa')]
qa-mesh-expanded-visual:
	@echo "Running expanded MeshPlot adapter-state visual checks..."
	bash scripts/qa_mesh_cross_adapter_expanded.sh

# Generate a full workspace coverage report.
[group('qa')]
qa-cov:
	mkdir -p target/qa/cov
	RUST_TEST_THREADS=1 {{cargo}} llvm-cov --workspace {{host_excludes}} --exclude gpui-scaffolder --all-targets --html --output-dir target/qa/cov/html {{features}} --ignore-filename-regex '{{cov_ignore_regex}}'
	RUST_TEST_THREADS=1 {{cargo}} llvm-cov --workspace {{host_excludes}} --exclude gpui-scaffolder --all-targets --json --summary-only --output-path {{cov_summary}} {{features}} --ignore-filename-regex '{{cov_ignore_regex}}'
	@echo "Coverage report: target/qa/cov/html/index.html"

# Open the HTML coverage report (macOS).
[group('qa')]
qa-cov-html: qa-cov
	open target/qa/cov/html/index.html

# Coverage gate: fails if aggregate coverage is below {{cov_threshold}}%.
[group('qa')]
qa-cov-check:
	@echo "Running coverage gate (threshold {{cov_threshold}}%)..."
	mkdir -p target/qa/cov
	RUST_TEST_THREADS=1 {{cargo}} llvm-cov --workspace {{host_excludes}} --exclude gpui-scaffolder --all-targets --json --summary-only --output-path {{cov_summary}} {{features}} --ignore-filename-regex '{{cov_ignore_regex}}'
	python3 scripts/qa_cov_check.py --summary {{cov_summary}} --threshold {{cov_threshold}} --output {{cov_report}} --ignore-regex '{{cov_ignore_regex}}'

# Update the committed performance baseline. Run intentionally after benchmarking.
[group('qa')]
qa-perf-update:
	@echo "Updating performance baseline..."
	python3 scripts/qa_perf_baseline.py --output {{perf_current}}
	python3 scripts/qa_perf_register.py --current {{perf_current}} --baseline-dir {{perf_baselines}}

# Performance non-regression against the committed baseline.
[group('qa')]
qa-perf:
	@echo "Running host performance checks..."
	python3 scripts/qa_perf_baseline.py --output {{perf_current}}
	python3 scripts/qa_perf_gate.py --baseline-dir {{perf_baselines}} --current {{perf_current}} --threshold {{perf_threshold}} --noise-floor-ns {{perf_noise_floor_ns}} --output {{perf_report}} --retries 2

# ----------------------------------------------------------------------
# FORMAT / BUILD
# ----------------------------------------------------------------------

alias format := fmt
alias build := prod

[group('format')]
fmt:
	{{cargo}} fmt --all

[group('build')]
dev:
	{{cargo}} build --workspace {{features}}

[group('build')]
prod: prod-workspace

[group('build')]
prod-workspace:
	{{cargo}} build --release --workspace {{features}}

# Build the Python package, including its bundled native host.
# The host path is resolved from the build output because wrappers such as
# mbx relocate the target directory away from ./target.
[group('build')]
build-python:
	{{cargo}} build --release -p gpui-python-runtime --features showcase --bin gpui-python-host --message-format=json > "${TMPDIR:-/tmp}/gpui-python-host-build.json"
	python3 scripts/build_python_package.py --host "$(python3 scripts/cargo_bin_path.py --bin gpui-python-host "${TMPDIR:-/tmp}/gpui-python-host-build.json")"
	rm -f "${TMPDIR:-/tmp}/gpui-python-host-build.json"

# ----------------------------------------------------------------------
# DEMOS
# ----------------------------------------------------------------------

alias demos := demo

[group('demo')]
demo: demo-audio-kit demo-builder demo-component-lab demo-d3rs demo-px demo-python demo-showcase demo-themes demo-ui-kit

[group('demo')]
demo-audio-kit:
	{{cargo}} build --release --examples -p gpui-audio-kit {{features}}

[group('demo')]
demo-ui-kit:
	{{cargo}} build --release --examples -p gpui-ui-kit {{features}}

[group('demo')]
demo-builder:
	{{cargo}} build --release --bin layout-showcase -p gpui-builder {{features}} --features showcase

[group('demo')]
demo-component-lab:
	{{cargo}} build --release --bin gpui-component-lab -p gpui-component-lab {{features}}

[group('demo')]
demo-d3rs:
	{{cargo}} build --release --example d3rs-showcase -p gpui-d3rs {{features}}
	{{cargo}} build --release --examples -p gpui-d3rs {{features}}

[group('demo')]
demo-px:
	{{cargo}} build --release --bin px-showcase -p gpui-px {{features}}
	{{cargo}} build --release --examples -p gpui-px {{features}}

[group('demo')]
demo-python:
	{{cargo}} build --release --bin gpui-python-showcase -p gpui-python-runtime {{features}} --features showcase

[group('demo')]
demo-showcase:
	{{cargo}} build --release --bin gpui-showcase -p gpui-showcase

[group('demo')]
demo-themes:
	{{cargo}} build --release --bin theme-showcase -p gpui-themes {{features}}

# Build all maintained examples.
[group('examples')]
examples: examples-audio-kit examples-builder examples-d3rs examples-px examples-ui-kit
	@echo "All examples compiled successfully"

[group('examples')]
examples-audio-kit:
	@echo "Building gpui-audio-kit examples..."
	{{cargo}} build --examples -p gpui-audio-kit {{features}}
	@echo "gpui-audio-kit examples compiled successfully"

[group('examples')]
examples-builder:
	@echo "Building gpui-builder examples..."
	{{cargo}} build --examples -p gpui-builder {{features}}
	@echo "gpui-builder examples compiled successfully"

[group('examples')]
examples-d3rs:
	@echo "Building gpui-d3rs examples..."
	{{cargo}} build --examples -p gpui-d3rs {{features}}
	@echo "gpui-d3rs examples compiled successfully"

[group('examples')]
examples-px:
	@echo "Building gpui-px examples..."
	{{cargo}} build --examples -p gpui-px {{features}}
	@echo "gpui-px examples compiled successfully"

[group('examples')]
examples-ui-kit:
	@echo "Building all gpui-ui-kit examples..."
	{{cargo}} build --examples -p gpui-ui-kit {{features}}
	@echo "All gpui-ui-kit examples compiled successfully"

# Run the renderer-only QR example.
[group('examples')]
[macos]
run-qr-debug:
	{{cargo}} run -p gpui-ui-kit --example qr_debug {{features}}

[group('examples')]
[linux]
[windows]
run-qr-debug:
	{{cargo}} run -p gpui-ui-kit --example qr_debug {{features}}

# ----------------------------------------------------------------------
# IOS
# ----------------------------------------------------------------------

alias ios-rust-sim := showcase-rust-sim
alias ios-rust-device := showcase-rust-device
alias ios-build-rust-sim := showcase-build-rust-sim
alias ios-build-rust-device := showcase-build-rust-device
alias ios-xcodegen := showcase-xcodegen
alias ios-build-sim := showcase-build-sim
alias ios-build-device := showcase-build-device
alias ios-hot-reload := showcase-hot-reload

# Build Showcase iOS Rust static library for simulator.
[group('ios')]
showcase-rust-sim:
	{{cargo}} build -p gpui-showcase-ios --target aarch64-apple-ios-sim --release {{features}}

# Build Showcase iOS Rust static library for device.
[group('ios')]
showcase-rust-device:
	{{cargo}} build -p gpui-showcase-ios --target aarch64-apple-ios --release {{features}}

# Build Showcase iOS Rust lib and copy it to the Xcode project.
[group('ios')]
showcase-build-rust-sim: showcase-rust-sim
	#!/usr/bin/env bash
	set -euo pipefail
	IOS_DIR="crates/gpui-showcase/ios"
	mkdir -p "$IOS_DIR/lib"
	cp target/aarch64-apple-ios-sim/release/libshowcase_ios.a "$IOS_DIR/lib/"
	echo "Copied libshowcase_ios.a to $IOS_DIR/lib/"

# Build Showcase iOS Rust lib for device and copy it to the Xcode project.
[group('ios')]
showcase-build-rust-device: showcase-rust-device
	#!/usr/bin/env bash
	set -euo pipefail
	IOS_DIR="crates/gpui-showcase/ios"
	mkdir -p "$IOS_DIR/lib"
	cp target/aarch64-apple-ios/release/libshowcase_ios.a "$IOS_DIR/lib/"
	echo "Copied libshowcase_ios.a to $IOS_DIR/lib/"

# Generate the Showcase iOS Xcode project with XcodeGen.
[group('ios')]
showcase-xcodegen:
	#!/usr/bin/env bash
	set -euo pipefail
	cd crates/gpui-showcase/ios
	if [ ! -d "GPUIShowcase.xcodeproj" ] || [ "project.yml" -nt "GPUIShowcase.xcodeproj/project.pbxproj" ]; then
		echo "Generating Xcode project..."
		xcodegen generate
	else
		echo "Xcode project is up to date"
	fi

# Build Showcase iOS app for simulator.
[group('ios')]
showcase-build-sim: showcase-build-rust-sim showcase-xcodegen
	#!/usr/bin/env bash
	set -euo pipefail
	cd crates/gpui-showcase/ios
	xcodebuild -project GPUIShowcase.xcodeproj \
		-scheme GPUIShowcase \
		-configuration Release \
		-sdk iphonesimulator \
		-arch arm64 \
		build

# Build Showcase iOS app for device.
[group('ios')]
showcase-build-device: showcase-build-rust-device showcase-xcodegen
	#!/usr/bin/env bash
	set -euo pipefail
	cd crates/gpui-showcase/ios
	xcodebuild -project GPUIShowcase.xcodeproj \
		-scheme GPUIShowcase \
		-configuration Release \
		-sdk iphoneos \
		-arch arm64 \
		build

# Build the simulator hot-reload dylib and manifest.
[group('ios')]
showcase-hot-reload:
	crates/gpui-showcase/ios/hot-reload-showcase.sh

# Build the Showcase iOS app for simulator.
[group('ios')]
ios-sim: showcase-build-sim
	@echo "iOS simulator build complete"

# Build, launch, and capture the Showcase in an available iOS simulator.
# Pass an explicit simulator UDID to pin the device/runtime when required.
[group('ios')]
qa-ios-simulator udid='': showcase-build-sim
	#!/usr/bin/env bash
	set -euo pipefail
	settings="$(cd crates/gpui-showcase/ios && xcodebuild \
		-project GPUIShowcase.xcodeproj \
		-scheme GPUIShowcase \
		-configuration Release \
		-sdk iphonesimulator \
		-showBuildSettings)"
	target_dir="$(awk -F ' = ' '/TARGET_BUILD_DIR = / { print $2; exit }' <<<"$settings")"
	wrapper_name="$(awk -F ' = ' '/WRAPPER_NAME = / { print $2; exit }' <<<"$settings")"
	scripts/run_apple_simulator_smoke.sh \
		ios \
		"$target_dir/$wrapper_name" \
		org.spinorama.gpui-showcase \
		target/qa/platform/ios-simulator/evidence.json \
		target/qa/platform/ios-simulator/showcase.png \
		"{{udid}}"

# Build the Showcase iOS app for device.
[group('ios')]
ios-device: showcase-build-device
	@echo "iOS device build complete"

# ----------------------------------------------------------------------
# TVOS
# ----------------------------------------------------------------------
#
# tvOS is a Tier 3 Rust target and requires nightly with rust-src:
#	rustup toolchain install nightly
#	rustup component add rust-src --toolchain nightly

alias tvos-rust-sim := showcase-tvos-rust-sim
alias tvos-rust-device := showcase-tvos-rust-device
alias tvos-build-rust-sim := showcase-tvos-build-rust-sim
alias tvos-build-rust-device := showcase-tvos-build-rust-device
alias tvos-xcodegen := showcase-tvos-xcodegen
alias tvos-build-sim := showcase-tvos-build-sim
alias tvos-build-device := showcase-tvos-build-device

# Build Showcase tvOS Rust static library for simulator.
[group('tvos')]
showcase-tvos-rust-sim:
	TVOS_DEPLOYMENT_TARGET=15.0 {{cargo}} +nightly build -p gpui-showcase-tvos --target aarch64-apple-tvos-sim --release {{features}} -Zbuild-std

# Build Showcase tvOS Rust static library for device.
[group('tvos')]
showcase-tvos-rust-device:
	TVOS_DEPLOYMENT_TARGET=15.0 {{cargo}} +nightly build -p gpui-showcase-tvos --target aarch64-apple-tvos --release {{features}} -Zbuild-std

# Build Showcase tvOS Rust lib and copy it next to the mobile Xcode assets.
[group('tvos')]
showcase-tvos-build-rust-sim: showcase-tvos-rust-sim
	#!/usr/bin/env bash
	set -euo pipefail
	TVOS_DIR="crates/gpui-showcase/tvos"
	mkdir -p "$TVOS_DIR/lib"
	cp target/aarch64-apple-tvos-sim/release/libshowcase_tvos.a "$TVOS_DIR/lib/"
	echo "Copied libshowcase_tvos.a to $TVOS_DIR/lib/"

# Build Showcase tvOS Rust lib for device and copy it next to the mobile Xcode assets.
[group('tvos')]
showcase-tvos-build-rust-device: showcase-tvos-rust-device
	#!/usr/bin/env bash
	set -euo pipefail
	TVOS_DIR="crates/gpui-showcase/tvos"
	mkdir -p "$TVOS_DIR/lib"
	cp target/aarch64-apple-tvos/release/libshowcase_tvos.a "$TVOS_DIR/lib/"
	echo "Copied libshowcase_tvos.a to $TVOS_DIR/lib/"

# Generate the Showcase tvOS Xcode project with XcodeGen.
[group('tvos')]
showcase-tvos-xcodegen:
	#!/usr/bin/env bash
	set -euo pipefail
	cd crates/gpui-showcase/tvos
	if [ ! -d "GPUIShowcaseTV.xcodeproj" ] || [ "project.yml" -nt "GPUIShowcaseTV.xcodeproj/project.pbxproj" ]; then
		echo "Generating tvOS Xcode project..."
		xcodegen generate
	else
		echo "tvOS Xcode project is up to date"
	fi

# Build Showcase tvOS app for simulator.
[group('tvos')]
showcase-tvos-build-sim: showcase-tvos-build-rust-sim showcase-tvos-xcodegen
	#!/usr/bin/env bash
	set -euo pipefail
	cd crates/gpui-showcase/tvos
	xcodebuild -project GPUIShowcaseTV.xcodeproj \
		-scheme GPUIShowcaseTV \
		-configuration Release \
		-sdk appletvsimulator \
		-destination 'generic/platform=tvOS Simulator' \
		-derivedDataPath build/DerivedData-simulator \
		build

# Build Showcase tvOS app for device.
[group('tvos')]
showcase-tvos-build-device: showcase-tvos-build-rust-device showcase-tvos-xcodegen
	#!/usr/bin/env bash
	set -euo pipefail
	cd crates/gpui-showcase/tvos
	xcodebuild -project GPUIShowcaseTV.xcodeproj \
		-scheme GPUIShowcaseTV \
		-configuration Release \
		-sdk appletvos \
		-destination 'generic/platform=tvOS' \
		-derivedDataPath build/DerivedData-device \
		CODE_SIGNING_ALLOWED=NO \
		build

# Build the Showcase tvOS app for simulator.
[group('tvos')]
tvos-sim: showcase-tvos-build-sim
	@echo "tvOS simulator build complete"

# Build, launch, and capture the Showcase in an available tvOS simulator.
# Pass an explicit simulator UDID to pin the device/runtime when required.
[group('tvos')]
qa-tvos-simulator udid='': showcase-tvos-build-sim
	#!/usr/bin/env bash
	set -euo pipefail
	settings="$(cd crates/gpui-showcase/tvos && xcodebuild \
		-project GPUIShowcaseTV.xcodeproj \
		-scheme GPUIShowcaseTV \
		-configuration Release \
		-sdk appletvsimulator \
		-destination 'generic/platform=tvOS Simulator' \
		-derivedDataPath build/DerivedData-simulator \
		-showBuildSettings)"
	target_dir="$(awk -F ' = ' '/TARGET_BUILD_DIR = / { print $2; exit }' <<<"$settings")"
	wrapper_name="$(awk -F ' = ' '/WRAPPER_NAME = / { print $2; exit }' <<<"$settings")"
	scripts/run_apple_simulator_smoke.sh \
		tvos \
		"$target_dir/$wrapper_name" \
		org.spinorama.gpui-showcase.tv \
		target/qa/platform/tvos-simulator/evidence.json \
		target/qa/platform/tvos-simulator/showcase.png \
		"{{udid}}"

# Run both Apple simulator runtime/pixel gates.
[group('qa')]
qa-apple-simulators: qa-ios-simulator qa-tvos-simulator
	@echo "iOS and tvOS simulator runtime evidence passed"

# Build the Showcase tvOS app for device.
[group('tvos')]
tvos-device: showcase-tvos-build-device
	@echo "tvOS device build complete"

# ----------------------------------------------------------------------
# ANDROID
# ----------------------------------------------------------------------
#
# Android requires the Rust Android target plus cargo-ndk:
#	rustup target add aarch64-linux-android
#	{{cargo}} install cargo-ndk
#	sdkmanager --install "platform-tools" "platforms;android-35" "build-tools;35.0.0" "ndk;27.2.12479018"
# Build an APK with:
#	just android-apk

alias android-rust := showcase-android-rust
alias android-check := showcase-android-check
alias android-build-rust := showcase-android-build-rust
alias android-apk := showcase-android-apk
alias android-install := showcase-android-install
alias android-run := showcase-android-run

# Check the Showcase Android Rust crate for the arm64 Android target.
[group('android')]
showcase-android-check:
	CC_aarch64_linux_android="{{android_sdk_root}}/ndk/{{android_ndk_version}}/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android35-clang" \
		CXX_aarch64_linux_android="{{android_sdk_root}}/ndk/{{android_ndk_version}}/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android35-clang++" \
		AR_aarch64_linux_android="{{android_sdk_root}}/ndk/{{android_ndk_version}}/toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-ar" \
		{{cargo}} check -p gpui-showcase-android --target aarch64-linux-android {{features}}

# Build Showcase Android Rust shared library for arm64 devices/emulators.
[group('android')]
showcase-android-rust:
		ANDROID_HOME="{{android_sdk_root}}" \
		ANDROID_SDK_ROOT="{{android_sdk_root}}" \
		ANDROID_NDK_HOME="{{android_sdk_root}}/ndk/{{android_ndk_version}}" \
		{{cargo}} ndk -t arm64-v8a -P 26 -o crates/gpui-showcase/android/gradle/app/src/main/jniLibs build -p gpui-showcase-android --release {{features}}

# Build Showcase Android Rust shared library and copy it into Gradle jniLibs.
[group('android')]
showcase-android-build-rust: showcase-android-rust
	@echo "Copied libshowcase_android.so to crates/gpui-showcase/android/gradle/app/src/main/jniLibs/arm64-v8a/"

# Build the Showcase Android APK.
[group('android')]
showcase-android-apk: showcase-android-build-rust
	#!/usr/bin/env bash
	set -euo pipefail
	export ANDROID_HOME="{{android_sdk_root}}"
	export ANDROID_SDK_ROOT="{{android_sdk_root}}"
	export JAVA_HOME="{{android_java_home}}"
	cd crates/gpui-showcase/android/gradle
	./gradlew assembleDebug

# Install the Showcase Android APK on the connected device/emulator.
[group('android')]
showcase-android-install: showcase-android-apk
	"{{android_sdk_root}}/platform-tools/adb" install -r crates/gpui-showcase/android/gradle/app/build/outputs/apk/debug/app-debug.apk

# Launch the Showcase Android APK on the connected device/emulator.
[group('android')]
showcase-android-run: showcase-android-install
	"{{android_sdk_root}}/platform-tools/adb" shell am start -n org.spinorama.gpui.showcase/dev.gpui.mobile.GpuiActivity

# Build, install, launch, navigate, capture pixels, and export the native
# accessibility tree from a connected Android emulator. Pass a serial when
# more than one adb device is connected.
[group('qa')]
qa-android-emulator serial='': showcase-android-apk
	#!/usr/bin/env bash
	set -euo pipefail
	scripts/run_android_emulator_smoke.sh \
		crates/gpui-showcase/android/gradle/app/build/outputs/apk/debug/app-debug.apk \
		org.spinorama.gpui.showcase \
		dev.gpui.mobile.GpuiActivity \
		target/qa/platform/android-emulator/evidence.json \
		target/qa/platform/android-emulator/before.png \
		target/qa/platform/android-emulator/after.png \
		target/qa/platform/android-emulator/accessibility.xml \
		"{{serial}}"

# Deterministic named color-scale CVD regression screen. Manual rendered CVD
# review remains a separate reference-host/product gate.
[group('qa')]
qa-mesh-cvd-color-scale:
	@echo "Running MeshPlot color-vision-deficiency regression..."
	{{cargo}} test -p gpui-px --lib color_scale::tests::named_scales_remain_distinguishable_under_cvd_simulations

# ----------------------------------------------------------------------
# MAINTENANCE
# ----------------------------------------------------------------------

[group('maintenance')]
clean:
	{{cargo}} clean
	find . -name '*~' -exec rm {} \; -print

[group('maintenance')]
update: update-rust update-pre-commit

[group('maintenance')]
update-rust:
	rustup update
	{{cargo}} update

[group('maintenance')]
update-pre-commit:
	pre-commit autoupdate

[group('maintenance')]
xcode:
	xcodebuild -downloadComponent MetalToolchain

# ----------------------------------------------------------------------
# DOWNLOAD
# ----------------------------------------------------------------------

[group('download')]
download-once:
	wget -q -O crates/gpui-d3rs/bin/showcase/data/land-50m.json https://cdn.jsdelivr.net/npm/world-atlas@2/land-50m.json
	wget -q -O crates/gpui-d3rs/bin/showcase/data/counties-albers-10m.json https://cdn.jsdelivr.net/npm/us-atlas@3/counties-albers-10m.json

