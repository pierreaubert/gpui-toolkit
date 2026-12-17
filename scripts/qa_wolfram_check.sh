#!/usr/bin/env bash
# Run the Wolfram cross-check suite (qa/numeric/wolfram_cross_checks.wls):
# independent oracles for mathematical constants asserted by Rust
# regression tests. CI sets QA_REQUIRE_WOLFRAM=1 so a missing
# wolframscript fails instead of silently skipping. WOLFRAMSCRIPT
# overrides the wolframscript executable; WOLFRAM_CROSS_CHECKS overrides
# the .wls file (used to exercise this script's failure path).
set -euo pipefail

cd "$(dirname "$0")/.."

wolfram="${WOLFRAMSCRIPT:-wolframscript}"
if ! command -v "$wolfram" >/dev/null 2>&1; then
    if [[ "${QA_REQUIRE_WOLFRAM:-0}" == "1" ]]; then
        echo "wolframscript is required but is not installed" >&2
        exit 1
    fi
    echo "wolframscript not installed; Wolfram cross-checks skipped"
    exit 0
fi

checks="${WOLFRAM_CROSS_CHECKS:-qa/numeric/wolfram_cross_checks.wls}"
status=0
output="$("$wolfram" -file "$checks" 2>&1)" || status=$?
printf '%s\n' "$output"

if [[ "$status" != "0" ]]; then
    echo "Wolfram cross-checks failed (wolframscript exit $status)" >&2
    exit 1
fi
if grep -q ' FAIL ' <<<"$output"; then
    echo "Wolfram cross-checks reported failures" >&2
    exit 1
fi
if ! grep -q 'WOLFRAM-CROSS-CHECKS: .* passed' <<<"$output"; then
    echo "Wolfram cross-checks did not run to completion" >&2
    exit 1
fi
