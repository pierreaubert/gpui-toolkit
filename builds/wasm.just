# ----------------------------------------------------------------------
# WASM / browser builds (WebGPU-only)
# Design: docs/superpowers/2026-08-15-wasm-browser-target-design.md
# wasm builds need nightly (-Z build-std + parking_lot/nightly), injected via
# env so the stable host toolchain is untouched.
# ----------------------------------------------------------------------

wasm_target := "wasm32-unknown-unknown"
wasm_packages := "-p sotf-gpui-toolkit-gpui-web -p gpui-miniapp -p gpui-hello-web -p gpui-showcase -p gpui-px -p gpui-d3rs -p gpui-mesh -p gpui-dataset-transformation -p gpui-scene3d -p gpui-spinorama -p gpui-foreign-parent -p gpui-web-foreign"

# `wasm-build-site` produces release artifacts first, while `trunk serve
# --release` serves the browser capture servers. Two apps can still build
# concurrently on cold GitHub-hosted runners, so allow several minutes before
# the served page replaces Trunk's source index. Override this for slower
# runners or local diagnostics.
wasm_gallery_startup_timeout_s := env_var_or_default("WASM_GALLERY_STARTUP_TIMEOUT_S", "600")

[group('wasm')]
wasm-setup:
	rustup toolchain install nightly --component rust-src --target {{wasm_target}}
	rustup target add {{wasm_target}}

[group('wasm')]
wasm-check:
	RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort cargo check --target {{wasm_target}} {{wasm_packages}}

[group('wasm')]
wasm-serve-hello:
	cd crates/gpui-hello-web && env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release

[group('wasm')]
wasm-serve-showcase:
	cd crates/gpui-showcase && env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release

[group('wasm')]
wasm-serve-px:
	cd crates/gpui-px && env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release

[group('wasm')]
wasm-serve-d3rs:
	cd crates/gpui-d3rs && env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release

[group('wasm')]
wasm-serve-spinorama:
	cd crates/gpui-spinorama && env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release

[group('wasm')]
wasm-serve-mesh:
	cd crates/gpui-scene3d && env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release

# Screenshot a served wasm app and diff against qa/visual/wasm/baselines/<name>.png.
# Positional args: `just wasm-visual hello 8080 gpui-hello-web` (defaults: showcase).
# Append `record` as a 4th arg to (re)write the baseline instead of comparing.
# Append X Y as 5th/6th args to click viewport coordinates before capture
# (in-app navigation for canvas-rendered UI), e.g.
# `just wasm-visual px-scatter 8082 gpui-px '' 80 137`.
[group('wasm')]
wasm-visual name="showcase" port="8081" dir="gpui-showcase" record="" click_x="" click_y="":
	#!/usr/bin/env bash
	set -euo pipefail
	record_flag=""
	[ -n "{{record}}" ] && record_flag="--record"
	click_flags=()
	if [ -n "{{click_x}}" ] || [ -n "{{click_y}}" ]; then
		[ -n "{{click_x}}" ] && [ -n "{{click_y}}" ] || { echo "wasm-visual: click_x and click_y must be passed together" >&2; exit 1; }
		click_flags=(--click-xy "{{click_x}}" "{{click_y}}")
	fi
	cd crates/{{dir}}
	RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort env -u NO_COLOR trunk serve --release --port {{port}} --open=false --no-autoreload &
	server=$!
	trap 'kill $server' EXIT
	cd ../..
	server_up=""
	for i in $(seq 1 60); do
		if curl -fsS --max-time 5 "http://127.0.0.1:{{port}}" > /dev/null; then server_up=1; break; fi
		sleep 2
	done
	if [ -z "$server_up" ]; then
		echo "error: trunk on port {{port}} did not become ready within ~120s" >&2
		exit 1
	fi
	uv run --with pillow --with playwright python3 scripts/qa_wasm_screenshot.py --url "http://127.0.0.1:{{port}}" --name {{name}} $record_flag ${click_flags[@]+"${click_flags[@]}"}

# Build the browser demos beneath target/demo-site so the generated
# gallery can publish both snapshots and live WASM routes. Uses the
# size-optimised `wasm-release` Cargo profile (`opt-level = "s"`, fat LTO,
# single CGU, `panic = "abort"`) with `--release` so Trunk still runs
# `wasm-opt` over each emitted `.wasm`.
[group('wasm')]
wasm-build-site:
	#!/usr/bin/env bash
	set -euo pipefail
	mkdir -p target/demo-site/hello target/demo-site/showcase target/demo-site/px target/demo-site/d3rs target/demo-site/spinorama target/demo-site/mesh
	assert_wasm_public_url() {
		local dist="$1"
		local public_url="$2"
		local index="$dist/index.html"
		if ! grep -Fq "$public_url" "$index"; then
			echo "wasm-build-site: $index does not reference assets under $public_url" >&2
			sed -n '1,40p' "$index" >&2
			exit 1
		fi
	}
	# The gallery site is served from the domain root
	# (https://gpui-toolkit.spinorama.org/), so each app owns a root-relative
	# route; Trunk otherwise emits different prefixes per serve/build context.
	cd crates/gpui-hello-web
	env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk build --release --cargo-profile wasm-release --public-url /hello/ --dist ../../target/demo-site/hello
	assert_wasm_public_url ../../target/demo-site/hello /hello/
	cd ../gpui-showcase
	env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk build --release --cargo-profile wasm-release --public-url /showcase/ --dist ../../target/demo-site/showcase
	assert_wasm_public_url ../../target/demo-site/showcase /showcase/
	cd ../gpui-px
	env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk build --release --cargo-profile wasm-release --public-url /px/ --dist ../../target/demo-site/px
	assert_wasm_public_url ../../target/demo-site/px /px/
	cd ../gpui-d3rs
	env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk build --release --cargo-profile wasm-release --public-url /d3rs/ --dist ../../target/demo-site/d3rs
	assert_wasm_public_url ../../target/demo-site/d3rs /d3rs/
	cd ../gpui-spinorama
	env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk build --release --cargo-profile wasm-release --public-url /spinorama/ --dist ../../target/demo-site/spinorama
	assert_wasm_public_url ../../target/demo-site/spinorama /spinorama/
	cd ../gpui-scene3d
	env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk build --release --cargo-profile wasm-release --public-url /mesh/ --dist ../../target/demo-site/mesh
	assert_wasm_public_url ../../target/demo-site/mesh /mesh/

# Capture every query-addressable showcase section, then generate thumbnails,
# featured theme/style variants, manifest.json, and the static gallery index.
[group('wasm')]
wasm-gallery only="":
	#!/usr/bin/env bash
	set -euo pipefail
	pids=()
	cleanup() {
		trap - EXIT INT TERM
		for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
		for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
	}
	trap cleanup EXIT INT TERM
	# The gallery includes a 100k-point Vello capture. Serve release WASM so
	# synchronous scene construction does not block browser canvas startup.
	(
		cd crates/gpui-showcase
		env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release --port 8081 --open=false --no-autoreload
	) & pids+=("$!")
	(
		cd crates/gpui-px
		env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release --port 8082 --open=false --no-autoreload
	) & pids+=("$!")
	(
		cd crates/gpui-d3rs
		env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release --port 8083 --open=false --no-autoreload
	) & pids+=("$!")
	(
		cd crates/gpui-spinorama
		env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release --port 8084 --open=false --no-autoreload
	) & pids+=("$!")
	(
		cd crates/gpui-scene3d
		env -u NO_COLOR RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort trunk serve --release --port 8085 --open=false --no-autoreload
	) & pids+=("$!")
	for port in 8081 8082 8083 8084 8085; do
		server_up=""
		startup_interval_s=2
		startup_attempts=$(( ({{wasm_gallery_startup_timeout_s}} + startup_interval_s - 1) / startup_interval_s ))
		for _ in $(seq 1 "$startup_attempts"); do
			page="$(curl -fsS --max-time 5 "http://127.0.0.1:$port" || true)"
			# Trunk serves the source index even when its build pipeline failed;
			# a successful build replaces data-trunk links with generated scripts.
			if [ -n "$page" ] && ! printf '%s' "$page" | grep -q 'data-trunk'; then
				server_up=1
				break
			fi
			sleep "$startup_interval_s"
		done
		if [ -z "$server_up" ]; then
			echo "wasm-gallery: Trunk on port $port did not produce a built page" >&2
			exit 1
		fi
	done
	only_flags=()
	if [ -n "{{only}}" ]; then only_flags+=(--only "{{only}}"); fi
	uv run --with pillow --with playwright --with markdown python3 scripts/build_wasm_demo_gallery.py \
		--capture \
		--url showcase=http://127.0.0.1:8081 \
		--url px=http://127.0.0.1:8082 \
		--url d3rs=http://127.0.0.1:8083 \
		--url spinorama=http://127.0.0.1:8084 \
		--url mesh=http://127.0.0.1:8085 \
		${only_flags[@]+"${only_flags[@]}"} \
		--readme-snippet target/demo-site/README-snippet.md

# Generate the static site from the Rust manifests without requiring a browser.
[group('wasm')]
demo-site: wasm-build-site
	uv run --with pillow --with markdown python3 scripts/build_wasm_demo_gallery.py \
		--readme-snippet target/demo-site/README-snippet.md

# Generate only the /docs/ developer pages into target/demo-site/docs
# (no WASM builds), for iterating on documentation.
[group('wasm')]
docs-site:
	uv run --with markdown python3 scripts/build_docs_site.py

# Prereqs: `cargo install wasm-bindgen-cli` (provides wasm-bindgen-test-runner)
# and a chromedriver on PATH (`brew install chromedriver`); set the CHROMEDRIVER
# env var if the driver lives somewhere non-standard.
[group('wasm')]
wasm-test:
	RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner cargo test --target {{wasm_target}} -p gpui-hello-web
	RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner cargo test --target {{wasm_target}} -p gpui-pretext --test wasm_smoke

# Capture a served wasm app under ?renderer=cpu and ?renderer=auto and diff
# them. Structural differences are paint-backend divergence bugs of the same
# class that separates wasm from native rendering.
# Positional args: `just wasm-parity px-scatter 8082 gpui-px` (defaults: showcase).
# Append a native reference PNG path to diff one wasm capture against it instead.
[group('wasm')]
wasm-parity name="showcase" port="8081" dir="gpui-showcase" reference="":
	#!/usr/bin/env bash
	set -euo pipefail
	ref_flag=""
	[ -n "{{reference}}" ] && ref_flag="--reference {{reference}}"
	cd crates/{{dir}}
	RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort env -u NO_COLOR trunk serve --release --port {{port}} --open=false --no-autoreload &
	server=$!
	trap 'kill $server' EXIT
	cd ../..
	server_up=""
	for i in $(seq 1 60); do
		if curl -fsS --max-time 5 "http://127.0.0.1:{{port}}" > /dev/null; then server_up=1; break; fi
		sleep 2
	done
	if [ -z "$server_up" ]; then
		echo "error: trunk on port {{port}} did not become ready within ~120s" >&2
		exit 1
	fi
	uv run --with pillow --with playwright python3 scripts/qa_wasm_renderer_parity.py --url "http://127.0.0.1:{{port}}" --name {{name}} $ref_flag

# Option B lane: capture every desktop showcase section with the native Metal
# headless harness, screenshot the same sections from a served wasm build, and
# diff each pair with cross-renderer-tolerant metrics (tolerant px ratio,
# dilated edge IoU, block luminance correlation). Catches structural
# wasm-vs-native divergence (missing text, dropped fills, layout shifts) while
# ignoring glyph-rasterization noise between CoreText and browser canvas.
# Positional args: `just wasm-native-parity 8081` (port only; cases forwarded).
[group('wasm')]
wasm-native-parity port="8081" *cases="":
	#!/usr/bin/env bash
	set -euo pipefail
	native_dir="target/qa/showcase-native"
	rm -rf "$native_dir"
	native_flags=""
	matrix_flags=""
	for c in {{cases}}; do
		native_flags="$native_flags --visual-case $c"
		matrix_flags="$matrix_flags $c"
	done
	# shellcheck disable=SC2086
	cargo run -q --manifest-path crates/gpui-showcase/Cargo.toml --features visual-capture -- \
		--visual-capture --visual-output-root "$native_dir" $native_flags
	cargo run -q --manifest-path crates/gpui-showcase/Cargo.toml --features visual-capture -- \
		--visual-manifest --json > "$native_dir/manifest.json"
	cd crates/gpui-showcase
	RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_BUILD_STD=std,panic_abort env -u NO_COLOR trunk serve --release --port {{port}} --open=false --no-autoreload &
	server=$!
	trap 'kill $server' EXIT
	cd ../..
	server_up=""
	for i in $(seq 1 60); do
		if curl -fsS --max-time 5 "http://127.0.0.1:{{port}}" > /dev/null; then server_up=1; break; fi
		sleep 2
	done
	if [ -z "$server_up" ]; then
		echo "error: trunk on port {{port}} did not become ready within ~120s" >&2
		exit 1
	fi
	# shellcheck disable=SC2086
	uv run --with pillow --with playwright python3 scripts/qa_showcase_native_wasm.py \
		--port {{port}} --manifest-json "$native_dir/manifest.json" --native-dir "$native_dir/metal/actual" \
		${matrix_flags:+--cases $matrix_flags}


[group('wasm')]
wasm-upload-dev:
	#!/usr/bin/env bash
	set -euo pipefail
	rsync -arv --delete target/demo-site/ web01.local:/var/www/html/gpui-toolkit-dev/

[group('wasm')]
wasm-upload:
	#!/usr/bin/env bash
	set -euo pipefail
	# Refuse to publish a viewer whose required backend route is missing.
	# The API is key-protected: an unauthenticated probe gets 401, which
	# proves the nginx proxy reached the API. A missing location is a 404.
	code=$(curl --silent --show-error --max-time 20 --output /dev/null --write-out '%{http_code}' https://gpui-toolkit.spinorama.org/api/spinorama/v1/speakers)
	if [ "$code" != 200 ] && [ "$code" != 401 ]; then
		echo "error: /api/spinorama/v1/ answered HTTP $code (expected 200 or 401); is the nginx proxy installed?" >&2
		exit 1
	fi
	rsync -arv --delete target/demo-site/* ovhspin:/var/www/html/gpui-toolkit-prod
