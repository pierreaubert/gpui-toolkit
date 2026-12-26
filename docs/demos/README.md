# Browser landing page and demo menus

`just demo-site` builds the hosted live WASM routes and generates the landing
page from `catalog.json` and the Rust showcase manifests. The landing template,
styles, and interaction code live in `landing.html`, `landing.css`, and
`landing.js`. Section inventories come from the Rust applications, so new
sections automatically enter the capture matrix. `just wasm-gallery` captures
all live previews with a WebGPU-capable Chromium.

Output lives in `target/demo-site/`. The complete catalog includes lazy-loaded
thumbnails, live routes, source links, and one featured example across every
theme and design style. The generator also writes `README-snippet.md`; the
repository README points to the published thumbnail URLs.

Publish the generated directory manually to https://gpui-toolkit.spinorama.org/
using `just wasm-upload`. The generated `_headers` declares COOP/COEP, which the
host must preserve for threaded WASM.

The site also serves developer documentation under `/docs/` (overview plus
Python and Rust guides). Sources are Markdown in `docs/developer/`, rendered
by `scripts/build_docs_site.py` into `target/demo-site/docs/` as part of every
gallery/site build; `just docs-site` rebuilds only the docs for fast local
iteration. Edit the `.md` files — never the generated HTML.

The Spinorama demo card and demo switcher link directly to the standalone
Spinorama web application at `https://measurements.dev.spinorama.org/app/`.
To preview the assembled local demo site, run
`python3 scripts/serve_demo_site.py` and open `http://127.0.0.1:8090/`.

All hosted Trunk Rust links explicitly select `data-wasm-opt="2"`. Site builds,
development servers, and visual QA servers use `--release`: Cargo applies its
release optimization and thin LTO, wasm-bindgen removes debug information,
and Binaryen optimizes the generated WASM. `wasm-check` remains a compile check.

`demo-shell.js` is copied by Trunk into each demo route. It exposes demo,
theme, and design selectors above the GPUI canvas on desktop and mobile.
Appearance changes restart the app using its existing query parameters.
`qa=1` hides this browser chrome for native parity captures, preserving the
native application's viewport. Ordinary gallery captures include the menu.

## Chess regression

The original chess board relied on system fallback for U+2654–U+265F. Neither
IBM Plex Sans nor Lilex includes these glyphs. WASM renders missing-glyph boxes;
the native headless harness intentionally disables system fonts and uses the
same embedded set, so native and WASM could agree on the broken board. The
whole-page tolerant comparison additionally dilutes small missing details.

MiniApp now embeds and registers DejaVu Sans, and chess nodes select that family
explicitly. `qa_chess_content.py` independently requires all 32 pieces and five
distinct back-rank silhouettes on each image. It rejects blank pieces and tofu
boxes even if both images are identical. Native/WASM comparison, renderer
parity, and gallery capture run this assertion. Its tests include the identical-broken-board case,
missing ink, and valid pieces at several scales.

Run the checks with:

```sh
PYTHONPATH=scripts uv run --with pillow --with playwright python -m unittest \
  discover -s scripts/tests -p 'test_qa_chess_content.py'
just wasm-native-parity 8081 chess-desktop
```

To compare a built subroute instead of a Trunk root, pass
`--url http://127.0.0.1:8090/showcase/` to `qa_showcase_native_wasm.py`.
Static hosting must retain COOP/COEP headers for the threaded WASM apps.
