#!/usr/bin/env python3
"""Multi-workspace design-token, GPUI identity, and SwiftUI drift guard (v2).

Runs across standalone UI workspaces (`sotf`, `sotf-daw`, `sotf-systemwide`,
`autoeq`, `gpui-toolkit`) or across the `all_of_sotf` superproject:

1. `px`: Raw numeric `px(...)` / `gpui::px(...)` outside token sources.
2. `text_builder`: Manual `Text::new(..)` builder chains matching semantic
   constructors (`Text::caption`, `Text::eyebrow`, `Text::section_header`,
   `Text::label`, `Heading::h4`).
3. `spacing`: Raw `.gap/.p/.m(rems(<num>))` bypassing `Ds` / `DesignSystem`.
4. `color`: Raw `rgb/rgba/hsl/hsla/Rgba/Hsla/white()/black()` outside themes.
5. `button_build`: `Button/IconButton::...build(...)` bypassing `RenderOnce`.
6. `icon_button_custom`: `IconButtonSize::Custom(...)` bypassing standard tiers.
7. `icon_pairing`: Unsized or out-of-ratio (`[0.45, 0.72]`) icons in buttons.
8. `tailwind`: Tailwind spacing/typography helpers (`.p_4()`, `.gap_2()`, `.text_sm()`).
9. `accordion_unnamed`: `Accordion::new()` without `.aria_label(...)`.
10. `plugin_all_caps`: Multi-word ALL-CAPS UI literals in plugin views.
11. `bool_buttonset`: `Off/On` or `No/Yes` `ButtonSetOption` booleans.
12. `mixed_padding`: Mixed or inverted `d.pad_x` / `d.pad_y` box padding.
13. `unscoped_file_optout`: Blanket `// intentional-file:` without explicit
    rule list `// intentional-file(px): <reason>`.
14. `loop_element_ids`: Unkeyed `gpui_px` charts (`bar`, `line`, `heatmap`,
    `contour` built without `.id(...)`) or stateful GPUI widgets (`Select`,
    `Toggle`, `Slider`, `ParamSlider`, `NumberInput`, `Button`, `IconButton`)
    inside `for` loops or `.map` closures using unformatted static string IDs.
15. `layout_constants`: Scattered `const *_PX` / `const *_REM` / `const *_RESERVE*`
    layout numbers outside `ui/consts.rs` and `components/design.rs`.
16. `text_xs_raw`: `.text_size(d.text_xs)` count ratchet.
17. `swift_tokens`: Raw `Color(red:...)`, `.cornerRadius(<num>)`, or numeric
    `.padding(.<edge>, <num>)` outside `DesignTokens.swift` in `configbar`.

Counts are compared against `<workspace>/guardrails/design-token-baseline.json`
(or `qa/design-token-baseline.json` in `gpui-toolkit`), defaulting every
unlisted rule ceiling to `0` so zero new violations can enter any workspace.
"""

from __future__ import annotations

import argparse
from collections import Counter
from dataclasses import dataclass
import json
import re
import sys
import tempfile
from pathlib import Path

ALL_RULE_KEYS: tuple[str, ...] = (
    "px",
    "text_builder",
    "spacing",
    "color",
    "button_build",
    "icon_button_custom",
    "icon_pairing",
    "tailwind",
    "accordion_unnamed",
    "plugin_all_caps",
    "bool_buttonset",
    "mixed_padding",
    "unscoped_file_optout",
    "loop_element_ids",
    "layout_constants",
    "text_xs_raw",
    "swift_tokens",
)


@dataclass(frozen=True)
class WorkspaceProfile:
    name: str
    rust_globs: tuple[str, ...]
    swift_globs: tuple[str, ...] = ()
    allowlist: frozenset[str] = frozenset()
    layout_const_allowlist: frozenset[str] = frozenset()
    theme_fragments: tuple[str, ...] = ("/theme/", "/themes/")
    baseline_rel: str = "guardrails/design-token-baseline.json"


PROFILES: dict[str, WorkspaceProfile] = {
    "sotf": WorkspaceProfile(
        name="sotf",
        rust_globs=(
            "crates/app-gpui/components/**/*.rs",
            "crates/app-gpui/ui/**/*.rs",
        ),
        allowlist=frozenset(
            {
                "crates/app-gpui/components/design.rs",
                "crates/app-gpui/components/icons/mod.rs",
                "crates/app-gpui/ui/render.rs",
            }
        ),
        layout_const_allowlist=frozenset(
            {
                "crates/app-gpui/components/design.rs",
                "crates/app-gpui/ui/consts.rs",
            }
        ),
        theme_fragments=("/app/theme/", "/components/plugins/theme/"),
    ),
    "sotf-daw": WorkspaceProfile(
        name="sotf-daw",
        rust_globs=(
            "crates/sotf-plugins/crates/plugins-gpui/src/**/*.rs",
            "crates/sotf-plugins/crates/sotf-plugin-*/src/**/ui*.rs",
            "crates/sotf-plugins/crates/sotf-plugin-*/src/ui/**/*.rs",
        ),
        allowlist=frozenset(
            {
                "crates/sotf-plugins/crates/plugins-gpui/src/design_tokens.rs",
                "crates/sotf-plugins/crates/plugins-gpui/src/theme.rs",
                "crates/sotf-plugins/crates/plugins-gpui/src/meter_theme.rs",
            }
        ),
        theme_fragments=("/theme", "/meter_theme"),
    ),
    "sotf-systemwide": WorkspaceProfile(
        name="sotf-systemwide",
        rust_globs=("crates/sotf-tray/src/**/*.rs",),
        swift_globs=("swift/configbar/src/*.swift",),
    ),
    "autoeq": WorkspaceProfile(
        name="autoeq",
        rust_globs=("crates/autoeq-report-gpui/src/**/*.rs",),
    ),
    "gpui-toolkit": WorkspaceProfile(
        name="gpui-toolkit",
        rust_globs=(
            "crates/gpui-ui-kit/src/**/*.rs",
            "crates/gpui-audio-kit/src/**/*.rs",
            "crates/gpui-px/src/**/*.rs",
            "crates/gpui-component-lab/src/**/*.rs",
        ),
        allowlist=frozenset(
            {
                "crates/gpui-audio-kit/src/design_tokens.rs",
                "crates/gpui-ui-kit/src/theme.rs",
            }
        ),
        theme_fragments=("/theme", "/color"),
        baseline_rel="qa/design-token-baseline.json",
    ),
}

EXEMPT_PATH_FRAGMENTS: tuple[str, ...] = ("/tests/", "/examples/", "/benches/")
EXEMPT_FILE_NAMES: frozenset[str] = frozenset({"tests.rs", "test.rs"})

PX_RE = re.compile(
    r"(?<![A-Za-z0-9_])(?:gpui::)?px\(\s*[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[fF](?:32|64))?\s*\)"
)
RAW_SPACING_RE = re.compile(
    r"\.(?:gap|p|px|py|pt|pr|pb|pl|m|mx|my|mt|mr|mb|ml)\(\s*rems\(\s*[+-]?(?:\d+(?:\.\d*)?|\.\d+)"
)
RAW_COLOR_RE = re.compile(
    r"(?:\bgpui::)?(?:rgba?|hsla?)\(\s*(?:0x[0-9A-Fa-f]{6,8}|#[0-9A-Fa-f]{3,8})"
    r"|\bgpui::(?:white|black)\(\)"
    r"|\b(?:white|black)\(\)"
)
COLOR_STRUCT_START_RE = re.compile(r"\b(?:gpui::)?(?:Rgba|Hsla)\s*\{")
COLOR_LITERAL_FIELD_RE = re.compile(
    r"\b(?:r|g|b|a|h|s|l):\s*[+-]?(?:\d+(?:\.\d*)?|\.\d+)"
)
INTENTIONAL_RE = re.compile(r"//.*\bintentional\b(?!-file)", re.IGNORECASE)
SCOPED_FILE_OPT_OUT_RE = re.compile(
    r"//\s*intentional-file(?:\(\s*([a-z0-9_, ]+)\s*\))?\s*:",
    re.IGNORECASE,
)
LOOKBACK_LINES = 8
TEXT_CHAIN_GAP = r"(?:(?!;|\n\s*\.child(?:ren)?\().){0,240}?"

BUTTON_BUILD_RE = re.compile(
    r"(?:\b(?:gpui_ui_kit::)?(?:Button|IconButton)::(?:new|with_child)\("
    r"(?:(?!;|\n\s*\.(?:child(?:ren)?|header|footer|content)\().){0,900}?"
    r"\.build(?:_with_theme(?:_and_design)?)?\("
    r"|\bbutton\.build(?:_with_theme(?:_and_design)?)?\()",
    re.DOTALL,
)
ICON_BUTTON_CUSTOM_RE = re.compile(r"\b(?:gpui_ui_kit::)?IconButtonSize::Custom\s*\(")
TAILWIND_BYPASS_RE = re.compile(
    r"\.(?:gap_[0-9]+|p_[0-9]+|px_[0-9]+|py_[0-9p]+|pt_[0-9]+|pr_[0-9]+|pb_[0-9]+|pl_[0-9]+"
    r"|m_[0-9]+|mx_[0-9]+|my_[0-9]+|mt_[0-9]+|mr_[0-9]+|mb_[0-9]+|ml_[0-9]+"
    r"|text_(?:xs|sm|base|lg|xl|2xl|3xl))\(\s*\)"
)
ICON_NEW_RE = re.compile(r"\bIcon::new\(")
ICON_EXPLICIT_SIZE_RE = re.compile(
    r"\.(?:(xs|small|md|lg|xl)\(\s*\)|size\(\s*(?:IconSize::(Xs|Sm|Md|Lg|Xl|Xxl)|[A-Za-z_][A-Za-z0-9_:()]*)\s*\))"
)
ICON_BUTTON_SIZE_RE = re.compile(
    r"\.size\(\s*(?:gpui_ui_kit::)?IconButtonSize::(Xs|Sm|Md|Lg|Xl)\s*\)"
)
ICON_PX_BY_TIER: dict[str, float] = {
    "xs": 12.0,
    "Xs": 12.0,
    "small": 16.0,
    "Sm": 16.0,
    "md": 20.0,
    "Md": 20.0,
    "lg": 24.0,
    "Lg": 24.0,
    "xl": 32.0,
    "Xl": 32.0,
    "Xxl": 36.0,
}
ICON_BUTTON_PX_BY_TIER: dict[str, float] = {
    "Xs": 24.0,
    "Sm": 28.0,
    "Md": 34.0,
    "Lg": 40.0,
    "Xl": 48.0,
}
ICON_RATIO_MIN = 0.45
ICON_RATIO_MAX = 0.72

TEXT_BUILDER_PATTERNS: tuple[tuple[re.Pattern[str], str, str], ...] = (
    (
        re.compile(
            r"\.size\(TextSize::Xs\)" + TEXT_CHAIN_GAP + r"\.muted\(true\)"
            r"|\.muted\(true\)" + TEXT_CHAIN_GAP + r"\.size\(TextSize::Xs\)",
            re.DOTALL,
        ),
        "Text::caption",
        "Xs + muted(true)",
    ),
    (
        re.compile(
            r"\.size\(TextSize::Xs\)" + TEXT_CHAIN_GAP + r"\.color\(theme\.text_muted\)"
            r"|\.color\(theme\.text_muted\)" + TEXT_CHAIN_GAP + r"\.size\(TextSize::Xs\)",
            re.DOTALL,
        ),
        "Text::caption",
        "Xs + theme.text_muted",
    ),
    (
        re.compile(
            r"\.size\(TextSize::Xs\)" + TEXT_CHAIN_GAP + r"\.weight\(TextWeight::Bold\)"
            r"|\.weight\(TextWeight::Bold\)" + TEXT_CHAIN_GAP + r"\.size\(TextSize::Xs\)",
            re.DOTALL,
        ),
        "Text::eyebrow",
        "Xs + Bold",
    ),
    (
        re.compile(
            r"\.size\(TextSize::(?:Md|Sm)\)"
            + TEXT_CHAIN_GAP
            + r"\.weight\(TextWeight::Semibold\)"
            r"|\.weight\(TextWeight::Semibold\)"
            + TEXT_CHAIN_GAP
            + r"\.size\(TextSize::(?:Md|Sm)\)",
            re.DOTALL,
        ),
        "Text::section_header",
        "Md/Sm + Semibold",
    ),
    (
        re.compile(
            r"\.size\(TextSize::Sm\)" + TEXT_CHAIN_GAP + r"\.weight\(TextWeight::Medium\)"
            r"|\.weight\(TextWeight::Medium\)" + TEXT_CHAIN_GAP + r"\.size\(TextSize::Sm\)",
            re.DOTALL,
        ),
        "Text::label",
        "Sm + Medium",
    ),
    (
        re.compile(
            r"\.size\(TextSize::Md\)" + TEXT_CHAIN_GAP + r"\.weight\(TextWeight::Bold\)"
            r"|\.weight\(TextWeight::Bold\)" + TEXT_CHAIN_GAP + r"\.size\(TextSize::Md\)",
            re.DOTALL,
        ),
        "Heading::h4",
        "Md + Bold",
    ),
)

PLUGIN_UI_CAPS_RE = re.compile(r'"([A-Z][A-Z0-9 /&-]{4,})"')
BOOL_BUTTONSET_RE = re.compile(
    r'ButtonSetOption::new\([^)]*,\s*"(?:Off|On|No|Yes)"\s*\)'
)
ALLOWED_CAPS_ACRONYMS: frozenset[str] = frozenset(
    {
        "LUFS", "MIDI", "HRTF", "SOFA", "FLAC", "M3U8", "EBU", "RMS", "FFT",
        "FIR", "IIR", "DSP", "EQ", "GR", "VU", "LFE", "SPL", "XML", "JSON",
        "CSV", "URL", "HTTP", "HTTPS", "HLS", "HAL", "CPU", "GPU", "DAC",
        "ADC", "USB", "HDMI", "AES", "PCM", "DSD", "ADAA", "MCRA", "MVDR",
        "NUPC", "LRA", "SNR", "ITU", "XTC", "AEC", "PND", "AAE", "TDF",
    }
)
MIXED_PADDING_RE = re.compile(
    r"\.(?:p\(d\.pad_y\)|px\(d\.pad_y\)|p\(d\.pad_x\)|py\(d\.pad_x\)|py\(px\(1\.0\)\))"
)
LAYOUT_CONST_RE = re.compile(
    r"^\s*(?:pub(?:\([^)]+\))?\s+)?const\s+([A-Z0-9_]*(?:_PX|_REM|_REMS|_RESERVE)[A-Z0-9_]*)\s*:\s*f(?:32|64)\s*="
)
TEXT_XS_RAW_RE = re.compile(r"\.text_size\(\s*d\.text_xs\s*\)")
CHART_CALL_RE = re.compile(r"(?<![A-Za-z0-9_.:])(?:gpui_px::)?(?:bar|line|heatmap|contour)\s*\(")
LOOP_HEADER_RE = re.compile(
    r"(?:\bfor\s+[^{;\n]+\bin\b[^{;\n]+\{"
    r"|\.(?:iter|into_iter|iter_mut|enumerate|filter|skip|take|rev|chunks|windows)\([^)]*\)\s*\.(?:map|flat_map|filter_map)\s*\(\s*\|[^|]*\|\s*\{"
    r"|(?:\d+|\.\.=)\s*\)\s*\.map\s*\(\s*\|[^|]*\|\s*\{)"
)
STATIC_WIDGET_ID_RE = re.compile(
    r"\b(?:gpui_ui_kit::)?(?:Select|Toggle|Slider|ParamSlider|NumberInput|Button|IconButton)::(?:new|with_child)\(\s*\"([^\"]+)\""
)
SWIFT_TOKEN_DRIFT_RE = re.compile(
    r"Color\(\s*red:|cornerRadius\(\s*\d+(?:\.\d+)?\s*\)|\.padding\(\s*\.[a-z]+,\s*\d+(?:\.\d+)?\s*\)"
)


def detect_workspace_name(repo_root: Path) -> str | None:
    name = repo_root.name
    if name in PROFILES:
        return name
    cargo = repo_root / "Cargo.toml"
    if not cargo.is_file():
        return None
    txt = cargo.read_text(encoding="utf-8", errors="ignore")
    if "crates/app-gpui" in txt:
        return "sotf"
    if "crates/sotf-plugins" in txt:
        return "sotf-daw"
    if "crates/sotf-tray" in txt:
        return "sotf-systemwide"
    if "crates/autoeq-report-gpui" in txt:
        return "autoeq"
    if "crates/gpui-ui-kit" in txt:
        return "gpui-toolkit"
    return None


def is_exempt_file(rel_posix: str, profile: WorkspaceProfile) -> bool:
    if rel_posix in profile.allowlist:
        return True
    name = rel_posix.rsplit("/", 1)[-1]
    if name in EXEMPT_FILE_NAMES:
        return True
    return any(fragment in f"/{rel_posix}" for fragment in EXEMPT_PATH_FRAGMENTS)


def is_theme_source(rel_posix: str, profile: WorkspaceProfile) -> bool:
    return any(fragment in f"/{rel_posix}" for fragment in profile.theme_fragments)


def _is_justified(lines: list[str], idx: int) -> bool:
    if INTENTIONAL_RE.search(lines[idx]):
        return True
    start = max(0, idx - LOOKBACK_LINES)
    for prev_idx in range(idx - 1, start - 1, -1):
        prev = lines[prev_idx].rstrip()
        if prev == "":
            return False
        if INTENTIONAL_RE.search(prev):
            return True
    return False


def parse_file_optouts(text: str) -> tuple[frozenset[str], list[tuple[int, str]]]:
    """Return (exempt_rule_keys, unscoped_optout_violations)."""
    exempt: set[str] = set()
    unscoped: list[tuple[int, str]] = []
    for idx, line in enumerate(text.splitlines(), 1):
        match = SCOPED_FILE_OPT_OUT_RE.search(line)
        if not match:
            continue
        raw_rules = match.group(1)
        if not raw_rules or not raw_rules.strip():
            unscoped.append((idx, line.rstrip()))
            continue
        for rule in raw_rules.split(","):
            key = rule.strip().lower()
            if key:
                exempt.add(key)
    return frozenset(exempt), unscoped


def _balanced_end(text: str, open_idx: int, open_ch: str, close_ch: str) -> int:
    depth = 0
    in_str = False
    escape = False
    for idx in range(open_idx, len(text)):
        ch = text[idx]
        if in_str:
            if escape:
                escape = False
            elif ch == "\\":
                escape = True
            elif ch == '"':
                in_str = False
            continue
        if ch == '"':
            in_str = True
        elif ch == open_ch:
            depth += 1
        elif ch == close_ch:
            depth -= 1
            if depth == 0:
                return idx + 1
    return len(text)


def _strip_cfg_test_tail(text: str) -> str:
    """Ignore inline `#[cfg(test)] mod tests` tails in library/component files."""
    m = re.search(r"(?m)^\s*#\[cfg\(test\)\]", text)
    return text[: m.start()] if m else text


def check_loop_and_chart_ids(text: str, lines: list[str], is_app_chart_consumer: bool) -> list[tuple[int, str]]:
    """Detect unkeyed gpui_px charts and static widget ElementIds inside loops."""
    prod_text = _strip_cfg_test_tail(text)
    violations: list[tuple[int, str]] = []
    seen_lines: set[int] = set()

    if is_app_chart_consumer:
        uses_gpui_px = "gpui_px" in prod_text
        if uses_gpui_px:
            for match in CHART_CALL_RE.finditer(prod_text):
                line_idx = prod_text.count("\n", 0, match.start())
                if line_idx >= len(lines) or lines[line_idx].lstrip().startswith("//"):
                    continue
                prefix = prod_text[max(0, match.start() - 16) : match.start()]
                if prefix.endswith("fn ") or prefix.endswith("pub fn "):
                    continue
                window = prod_text[match.start() : min(len(prod_text), match.start() + 900)]
                stmt = window.split(";", 1)[0]
                if ".build()" in stmt and ".id(" not in stmt:
                    if not _is_justified(lines, line_idx) and line_idx not in seen_lines:
                        seen_lines.add(line_idx)
                        violations.append(
                            (
                                line_idx + 1,
                                f"unkeyed gpui_px chart without .id(...): {lines[line_idx].strip()}",
                            )
                        )

    for loop_match in LOOP_HEADER_RE.finditer(prod_text):
        brace_idx = loop_match.end() - 1
        if brace_idx < 0 or prod_text[brace_idx] != "{":
            continue
        body_end = _balanced_end(prod_text, brace_idx, "{", "}")
        body = prod_text[brace_idx:body_end]
        for widget_match in STATIC_WIDGET_ID_RE.finditer(body):
            abs_pos = brace_idx + widget_match.start()
            line_idx = prod_text.count("\n", 0, abs_pos)
            if line_idx >= len(lines) or lines[line_idx].lstrip().startswith("//"):
                continue
            if _is_justified(lines, line_idx) or line_idx in seen_lines:
                continue
            seen_lines.add(line_idx)
            static_id = widget_match.group(1)
            violations.append(
                (
                    line_idx + 1,
                    f"static widget ElementId '{static_id}' inside loop/map closure: {lines[line_idx].strip()}",
                )
            )

    violations.sort(key=lambda item: item[0])
    return violations


def scan_rust_file(
    path: Path,
    rel_posix: str,
    profile: WorkspaceProfile,
    out: dict[str, list[tuple[str, int, str]]],
) -> None:
    try:
        raw_text = path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError):
        return

    exempt_rules, unscoped = parse_file_optouts(raw_text)
    for line_no, line in unscoped:
        out["unscoped_file_optout"].append((rel_posix, line_no, line))

    prod_text = _strip_cfg_test_tail(raw_text)
    lines = prod_text.splitlines()

    if "px" not in exempt_rules:
        for idx, line in enumerate(lines):
            if not line.lstrip().startswith("//") and PX_RE.search(line) and not _is_justified(lines, idx):
                out["px"].append((rel_posix, idx + 1, line.rstrip()))

    if "spacing" not in exempt_rules:
        for idx, line in enumerate(lines):
            if not line.lstrip().startswith("//") and RAW_SPACING_RE.search(line) and not _is_justified(lines, idx):
                out["spacing"].append((rel_posix, idx + 1, line.rstrip()))

    if "color" not in exempt_rules and not is_theme_source(rel_posix, profile):
        for idx, line in enumerate(lines):
            stripped = line.lstrip()
            if stripped.startswith("//"):
                continue
            has_raw_call = RAW_COLOR_RE.search(line) is not None
            has_raw_struct = False
            is_sig = re.search(r"\bfn\b", stripped) and ("Rgba" in stripped or "Hsla" in stripped)
            if not is_sig and COLOR_STRUCT_START_RE.search(line):
                block = "\n".join(lines[idx : min(len(lines), idx + 8)])
                has_raw_struct = COLOR_LITERAL_FIELD_RE.search(block) is not None
            if (has_raw_call or has_raw_struct) and not _is_justified(lines, idx):
                out["color"].append((rel_posix, idx + 1, line.rstrip()))

    if "text_builder" not in exempt_rules:
        seen_tb: set[tuple[int, str]] = set()
        for pattern, constructor, hint in TEXT_BUILDER_PATTERNS:
            for match in pattern.finditer(prod_text):
                line_idx = prod_text.count("\n", 0, match.start())
                if (line_idx, constructor) in seen_tb or line_idx >= len(lines):
                    continue
                if lines[line_idx].lstrip().startswith("//") or _is_justified(lines, line_idx):
                    continue
                seen_tb.add((line_idx, constructor))
                out["text_builder"].append((rel_posix, line_idx + 1, f"manual {hint} chain -> use {constructor}(...)"))

    if "button_build" not in exempt_rules:
        seen_bb: set[int] = set()
        for match in BUTTON_BUILD_RE.finditer(prod_text):
            build_pos = match.group(0).rfind(".build")
            line_idx = prod_text.count("\n", 0, match.start() + max(build_pos, 0))
            if line_idx in seen_bb or line_idx >= len(lines):
                continue
            if lines[line_idx].lstrip().startswith("//") or _is_justified(lines, line_idx):
                continue
            seen_bb.add(line_idx)
            out["button_build"].append((rel_posix, line_idx + 1, lines[line_idx].rstrip()))

    if "icon_button_custom" not in exempt_rules:
        for idx, line in enumerate(lines):
            if not line.lstrip().startswith("//") and ICON_BUTTON_CUSTOM_RE.search(line) and not _is_justified(lines, idx):
                out["icon_button_custom"].append((rel_posix, idx + 1, line.rstrip()))

    if "icon_pairing" not in exempt_rules:
        seen_ip: set[int] = set()

        def _record_ip(char_pos: int, msg: str) -> None:
            line_idx = prod_text.count("\n", 0, char_pos)
            if line_idx in seen_ip or line_idx >= len(lines):
                return
            if lines[line_idx].lstrip().startswith("//") or _is_justified(lines, line_idx):
                return
            seen_ip.add(line_idx)
            out["icon_pairing"].append((rel_posix, line_idx + 1, msg))

        for match in re.finditer(r"\b(?:gpui_ui_kit::)?IconButton::with_child\(", prod_text):
            call_end = _balanced_end(prod_text, match.end() - 1, "(", ")")
            args_text = prod_text[match.start() : call_end]
            icon_match = ICON_NEW_RE.search(args_text)
            if icon_match is None:
                continue
            icon_abs = match.start() + icon_match.start()
            icon_slice = args_text[icon_match.start() :]
            size_match = ICON_EXPLICIT_SIZE_RE.search(icon_slice)
            if size_match is None:
                _record_ip(icon_abs, "unsized Icon::new(...) inside IconButton::with_child")
                continue
            icon_tier = size_match.group(1) or size_match.group(2)
            if icon_tier is None:
                continue
            chain_tail = prod_text[call_end : min(len(prod_text), call_end + 400)]
            chain_tail = re.split(r";|\n\s*\.child(?:ren)?\(", chain_tail, maxsplit=1)[0]
            if ICON_BUTTON_CUSTOM_RE.search(chain_tail):
                continue
            btn_match = ICON_BUTTON_SIZE_RE.search(chain_tail)
            btn_tier = btn_match.group(1) if btn_match else "Md"
            ratio = ICON_PX_BY_TIER[icon_tier] / ICON_BUTTON_PX_BY_TIER[btn_tier]
            if ratio < ICON_RATIO_MIN or ratio > ICON_RATIO_MAX:
                _record_ip(
                    icon_abs,
                    f"icon/button fill ratio {ratio:.2f} outside [{ICON_RATIO_MIN:.2f}, {ICON_RATIO_MAX:.2f}]",
                )

        for match in re.finditer(r"\.custom_icon_(?:left|right)\(", prod_text):
            call_end = _balanced_end(prod_text, match.end() - 1, "(", ")")
            args_text = prod_text[match.start() : call_end]
            icon_match = ICON_NEW_RE.search(args_text)
            if icon_match is not None and ICON_EXPLICIT_SIZE_RE.search(args_text[icon_match.start() :]) is None:
                _record_ip(match.start() + icon_match.start(), "unsized Icon::new(...) inside custom_icon_left/right")

    if "tailwind" not in exempt_rules:
        for idx, line in enumerate(lines):
            if not line.lstrip().startswith("//") and TAILWIND_BYPASS_RE.search(line) and not _is_justified(lines, idx):
                out["tailwind"].append((rel_posix, idx + 1, line.rstrip()))

    if "accordion_unnamed" not in exempt_rules:
        for idx, line in enumerate(lines):
            if "Accordion::new()" in line and not line.lstrip().startswith("//") and not _is_justified(lines, idx):
                stmt_lines: list[str] = []
                for next_line in lines[idx : min(len(lines), idx + 32)]:
                    stmt_lines.append(next_line)
                    if next_line.rstrip().endswith(";"):
                        break
                window = "\n".join(stmt_lines)
                if ".aria_label(" not in window:
                    out["accordion_unnamed"].append((rel_posix, idx + 1, line.rstrip()))

    is_plugin_ui = "/components/plugins/" in f"/{rel_posix}" or "sotf-plugin-" in rel_posix
    if is_plugin_ui and "plugin_all_caps" not in exempt_rules:
        for idx, line in enumerate(lines):
            if line.lstrip().startswith("//") or _is_justified(lines, idx):
                continue
            if any(
                tok in line
                for tok in (
                    "const ",
                    "static ",
                    "=>",
                    "group.id",
                    "analog_bands",
                    ".contains(&",
                    "sentence_case_heading(",
                    '"M S D"',
                )
            ):
                continue
            for match in PLUGIN_UI_CAPS_RE.finditer(line):
                txt = match.group(1).strip()
                if not txt or not any(ch.isalpha() for ch in txt):
                    continue
                words = [w.strip("/&-") for w in txt.split() if w.strip("/&-")]
                if all(w in ALLOWED_CAPS_ACRONYMS for w in words):
                    continue
                if all(len(w) <= 4 for w in words) and len(words) == 1:
                    continue
                out["plugin_all_caps"].append((rel_posix, idx + 1, line.rstrip()))
                break

    if is_plugin_ui and "bool_buttonset" not in exempt_rules:
        for idx, line in enumerate(lines):
            if not line.lstrip().startswith("//") and BOOL_BUTTONSET_RE.search(line) and not _is_justified(lines, idx):
                out["bool_buttonset"].append((rel_posix, idx + 1, line.rstrip()))

    if "mixed_padding" not in exempt_rules:
        for idx, line in enumerate(lines):
            if not line.lstrip().startswith("//") and MIXED_PADDING_RE.search(line) and not _is_justified(lines, idx):
                out["mixed_padding"].append((rel_posix, idx + 1, line.rstrip()))

    if "loop_element_ids" not in exempt_rules:
        is_app_chart_consumer = profile.name != "gpui-toolkit"
        for line_no, msg in check_loop_and_chart_ids(raw_text, lines, is_app_chart_consumer):
            out["loop_element_ids"].append((rel_posix, line_no, msg))

    if "layout_constants" not in exempt_rules and rel_posix not in profile.layout_const_allowlist:
        for idx, line in enumerate(lines):
            if not line.lstrip().startswith("//") and LAYOUT_CONST_RE.search(line) and not _is_justified(lines, idx):
                out["layout_constants"].append((rel_posix, idx + 1, line.rstrip()))

    if "text_xs_raw" not in exempt_rules:
        for idx, line in enumerate(lines):
            if not line.lstrip().startswith("//") and TEXT_XS_RAW_RE.search(line) and not _is_justified(lines, idx):
                out["text_xs_raw"].append((rel_posix, idx + 1, line.rstrip()))


def scan_swift_file(
    path: Path,
    rel_posix: str,
    out: dict[str, list[tuple[str, int, str]]],
) -> None:
    if path.name == "DesignTokens.swift":
        return
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeDecodeError):
        return
    for idx, line in enumerate(lines):
        if line.lstrip().startswith("//") or _is_justified(lines, idx):
            continue
        if SWIFT_TOKEN_DRIFT_RE.search(line):
            out["swift_tokens"].append((rel_posix, idx + 1, line.rstrip()))


def collect_workspace_findings(
    repo_root: Path, profile: WorkspaceProfile
) -> dict[str, list[tuple[str, int, str]]]:
    findings: dict[str, list[tuple[str, int, str]]] = {k: [] for k in ALL_RULE_KEYS}
    seen_rust: set[Path] = set()
    for pattern in profile.rust_globs:
        for rs in sorted(repo_root.glob(pattern)):
            if not rs.is_file() or rs in seen_rust:
                continue
            seen_rust.add(rs)
            rel_posix = rs.relative_to(repo_root).as_posix()
            if is_exempt_file(rel_posix, profile):
                continue
            scan_rust_file(rs, rel_posix, profile, findings)

    seen_swift: set[Path] = set()
    for pattern in profile.swift_globs:
        for sw in sorted(repo_root.glob(pattern)):
            if not sw.is_file() or sw in seen_swift:
                continue
            seen_swift.add(sw)
            rel_posix = sw.relative_to(repo_root).as_posix()
            scan_swift_file(sw, rel_posix, findings)

    return findings


def load_baseline(repo_root: Path, profile: WorkspaceProfile) -> dict[str, int]:
    path = repo_root / profile.baseline_rel
    if not path.is_file():
        return {}
    data = json.loads(path.read_text(encoding="utf-8"))
    rules = data.get("rules", data)
    return {str(k): int(v) for k, v in rules.items() if isinstance(v, int)}


def write_baseline(
    repo_root: Path,
    profile: WorkspaceProfile,
    counts: dict[str, int],
    allow_increase: bool,
) -> int:
    path = repo_root / profile.baseline_rel
    existing = load_baseline(repo_root, profile)
    if existing and not allow_increase:
        for key, count in counts.items():
            prev = existing.get(key, 0)
            if count > prev:
                print(
                    f"error: [{profile.name}] {key} increased from {prev} to {count} "
                    "(pass --allow-increase to raise baseline)",
                    file=sys.stderr,
                )
                return 1
    payload = {
        "schema_version": 2,
        "workspace": profile.name,
        "rules": {k: counts[k] for k in ALL_RULE_KEYS if counts.get(k, 0) > 0},
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, indent=2, sort_keys=False) + "\n", encoding="utf-8")
    print(f"[{profile.name}] wrote design-token baseline -> {path.relative_to(repo_root)}")
    return 0


def evaluate_workspace(
    repo_root: Path,
    profile: WorkspaceProfile,
    update: bool = False,
    allow_increase: bool = False,
) -> int:
    findings = collect_workspace_findings(repo_root, profile)
    counts = {k: len(v) for k, v in findings.items()}
    if update:
        return write_baseline(repo_root, profile, counts, allow_increase=allow_increase)

    baseline = load_baseline(repo_root, profile)
    regressions: list[str] = []
    for key in ALL_RULE_KEYS:
        actual = counts[key]
        limit = baseline.get(key, 0)
        if actual > limit:
            regressions.append(key)
            for rel, line_no, detail in findings[key][:25]:
                print(f"[{profile.name}:{key}] {rel}:{line_no}: {detail.strip()}")
            if len(findings[key]) > 25:
                print(f"  ... and {len(findings[key]) - 25} more {key} finding(s)")
            print(
                f"error: [{profile.name}] rule '{key}' has {actual} finding(s), exceeding baseline ceiling {limit}.",
                file=sys.stderr,
            )

    if regressions:
        return 1
    active_ratchets = {k: f"{counts[k]}/{baseline[k]}" for k in ALL_RULE_KEYS if baseline.get(k, 0) > 0}
    summary = f" (ratcheted: {active_ratchets})" if active_ratchets else ""
    print(f"design-token-check [{profile.name}]: ok{summary}")
    return 0


def run_consistency_audit(repo_root: Path) -> int:
    mixed_pad: Counter[str] = Counter()
    borders: Counter[str] = Counter()
    accent_bars: Counter[str] = Counter()
    text_sizes: Counter[str] = Counter()
    svg_strokes: Counter[str] = Counter()

    pat_mixed = re.compile(
        r"\.(p\(d\.pad_y\)|px\(d\.pad_y\)|p\(d\.pad_x\)|py\(d\.pad_x\)|py\(px\(1\.0\)\)|p_0p5\(\))"
    )
    pat_border = re.compile(r"\.(border_1|border_2|border_b_1|border_t_1|border_l_1|border_r_1)\(\)")
    pat_bar = re.compile(r"\.(border_l_2|border_l_4)\(\)")
    pat_text = re.compile(r"\.text_size\((d\.text_[a-z]+)\)")

    for rel_dir in ("crates/app-gpui/components", "crates/app-gpui/ui"):
        base = repo_root / rel_dir
        if not base.exists():
            continue
        for path in base.rglob("*.rs"):
            if any(frag in path.as_posix() for frag in EXEMPT_PATH_FRAGMENTS) or path.name in EXEMPT_FILE_NAMES:
                continue
            content = path.read_text(encoding="utf-8", errors="ignore")
            for m in pat_mixed.finditer(content):
                mixed_pad[m.group(1)] += 1
            for m in pat_border.finditer(content):
                borders[m.group(1)] += 1
            for m in pat_bar.finditer(content):
                accent_bars[m.group(1)] += 1
            for m in pat_text.finditer(content):
                text_sizes[m.group(1)] += 1

    icons_dir = repo_root / "crates/app-gpui/assets/icons"
    if icons_dir.exists():
        for svg in icons_dir.glob("*.svg"):
            m = re.search(r'stroke-width="([^"]+)"', svg.read_text(encoding="utf-8", errors="ignore"))
            svg_strokes[m.group(1) if m else "none"] += 1

    print("Design system consistency audit (non-blocking):")
    print(f"  Mixed/inverted padding: {dict(mixed_pad.most_common())}")
    print(f"  Border methods:         {dict(borders.most_common())}")
    print(f"  Left accent bars:       {dict(accent_bars.most_common())}")
    print(f"  Ds text_size uses:      {dict(text_sizes.most_common())}")
    print(f"  SVG stroke-widths:      {dict(svg_strokes.most_common())}")
    return 0


def _write_fixture(root: Path, rel: str, content: str) -> None:
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(content, encoding="utf-8")


def run_self_test() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp)
        _write_fixture(repo, "Cargo.toml", '[workspace]\nmembers = ["crates/app-gpui"]\n')
        _write_fixture(
            repo,
            "crates/app-gpui/components/bad.rs",
            """
// intentional-file: unscoped file opt-out must fail
use gpui::*;
use gpui_px::bar;
use gpui_ui_kit::{Accordion, Button, IconButton, IconButtonSize, Select, Text, TextSize, TextWeight};

const BAD_RESERVE_PX: f32 = 192.0;

fn bad(theme: &Theme, xs: &[f64], ys: &[f64]) {
    div().mt(px(-6.0));
    div().gap(rems(0.35));
    div().border_color(gpui::Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 });
    let _ = Text::new("caption").size(TextSize::Xs).muted(true);
    let _ = Button::new("old", "Old").build();
    let _ = IconButton::with_child("custom", Icon::new(IconName::X).xs()).size(IconButtonSize::Custom(24));
    let _ = IconButton::with_child("unsized", Icon::new(IconName::X)).size(IconButtonSize::Sm);
    div().gap_1().text_3xl();
    let _ = Accordion::new();
    div().px(d.pad_y);
    let _ = bar(xs, ys).build();
    for item in 0..3 {
        let _ = Select::new("static-loop-select");
    }
}
""".lstrip(),
        )
        _write_fixture(
            repo,
            "crates/app-gpui/components/scoped_px_only.rs",
            """
// intentional-file(px): chart geometry uses explicit pixel dimensions
use gpui::*;
use gpui_px::bar;

fn ok_chart(xs: &[f64], ys: &[f64]) {
    div().w(px(320.0));
    for idx in 0..4 {
        let _ = bar(xs, ys).id(format!("hist-{idx}")).build();
    }
}
""".lstrip(),
        )
        findings = collect_workspace_findings(repo, PROFILES["sotf"])
        required_non_empty = (
            "unscoped_file_optout",
            "px",
            "spacing",
            "color",
            "text_builder",
            "button_build",
            "icon_button_custom",
            "icon_pairing",
            "tailwind",
            "accordion_unnamed",
            "mixed_padding",
            "loop_element_ids",
            "layout_constants",
        )
        for key in required_non_empty:
            if not findings[key]:
                print(f"self-test failed: expected violation for '{key}', got none", file=sys.stderr)
                return 1
        # Verify scoped_px_only.rs produced zero px and zero loop_element_ids violations.
        scoped_hits = [
            (k, item)
            for k, items in findings.items()
            for item in items
            if item[0].endswith("scoped_px_only.rs")
        ]
        if scoped_hits:
            print(f"self-test failed: unexpected findings in scoped_px_only.rs: {scoped_hits}", file=sys.stderr)
            return 1
        if len(findings["loop_element_ids"]) != 2:
            print(
                f"self-test failed: expected 2 loop_element_ids findings (chart + static loop Select), got {findings['loop_element_ids']}",
                file=sys.stderr,
            )
            return 1
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="Run internal fixture self-tests.")
    parser.add_argument("--audit", action="store_true", help="Print non-blocking consistency summary.")
    parser.add_argument("--repo-root", type=Path, default=None, help="Single workspace repository root.")
    parser.add_argument("--superproject-root", type=Path, default=None, help="all_of_sotf superproject root.")
    parser.add_argument(
        "--workspace",
        default=None,
        help="Workspace profile name (sotf, sotf-daw, sotf-systemwide, autoeq, gpui-toolkit, or all).",
    )
    parser.add_argument("--update", action="store_true", help="Write/shrink workspace baseline JSON.")
    parser.add_argument("--allow-increase", action="store_true", help="Permit raising baseline with --update.")
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    if args.superproject_root is not None:
        super_root = args.superproject_root.resolve()
        ws_arg = args.workspace or "all"
        targets = ("sotf", "sotf-daw", "sotf-systemwide", "autoeq") if ws_arg == "all" else (ws_arg,)
        rc = 0
        for ws_name in targets:
            profile = PROFILES.get(ws_name)
            if profile is None:
                print(f"error: unknown workspace profile '{ws_name}'", file=sys.stderr)
                return 2
            ws_dir = super_root / ws_name
            if not ws_dir.is_dir():
                continue
            if evaluate_workspace(ws_dir, profile, update=args.update, allow_increase=args.allow_increase) != 0:
                rc = 1
        return rc

    repo_root = (args.repo_root or Path.cwd()).resolve()
    if args.audit:
        return run_consistency_audit(repo_root)

    ws_name = args.workspace or detect_workspace_name(repo_root)
    if ws_name == "all" and all((repo_root / sub).is_dir() for sub in ("sotf", "sotf-daw")):
        rc = 0
        for sub in ("sotf", "sotf-daw", "sotf-systemwide", "autoeq"):
            if evaluate_workspace(repo_root / sub, PROFILES[sub], update=args.update, allow_increase=args.allow_increase) != 0:
                rc = 1
        return rc

    if ws_name is None:
        if not (repo_root / "Cargo.toml").is_file():
            print(f"error: {repo_root} is not a recognized Cargo workspace root", file=sys.stderr)
            return 2
        # Non-UI workspace (e.g. math-audio, sofa-reader, sotf-capture) passes cleanly.
        print(f"design-token-check [{repo_root.name}]: no UI surfaces configured (skip)")
        return 0

    profile = PROFILES.get(ws_name)
    if profile is None:
        print(f"error: unknown workspace profile '{ws_name}'", file=sys.stderr)
        return 2
    return evaluate_workspace(repo_root, profile, update=args.update, allow_increase=args.allow_increase)


if __name__ == "__main__":
    raise SystemExit(main())
