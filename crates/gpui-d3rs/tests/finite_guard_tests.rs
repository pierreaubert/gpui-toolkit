//! D8 (bugs-20251215.md): the hand-rolled WGSL `finite()` guards must use a
//! threshold of exactly `f32::MAX`.
//!
//! All three WGSL copies hand-roll the guard as `value == value &&
//! abs(value) <= <literal>` because some Naga revisions used by GPUI do not
//! expose the isnan/isinf builtins yet (see the in-source comments). The
//! original literal `3.402823466e38` is strictly *below* `f32::MAX`
//! (3.40282346638528859811704183484516925440): it sits 525x closer to
//! `f32::MAX` than to the next-lower f32, so a round-to-nearest concretization
//! happens to yield `f32::MAX` — but a toolchain that truncates decimal
//! literals would drop the largest finite f32 (the saturation target of f64
//! field uploads) as non-finite on the WGSL path while the MSL path
//! (isnan/isinf builtins) renders it.
//!
//! Oracle (conversion-model independent): the written threshold, read as an
//! exact real, must be >= `f32::MAX`, and must concretize to a finite f32
//! (`3.5e38` would overflow to +inf, making the `<=` guard accept infinity).
//! The MSL copies keep the builtin predicates and must not regress to the
//! hand-rolled form.

const MESH_WGSL: &str = include_str!("../src/mesh/gpu/shaders.rs");
const MESH3D_WGSL: &str = include_str!("../src/mesh/gpu/shaders3d.rs");
const COMPUTE_WGSL: &str = include_str!("../src/mesh/gpu/compute_shaders.rs");
const MSL_SRC: &str = include_str!("../src/mesh/gpu/shaders_metal.rs");

/// `f32::MAX` as an exact real: (2^24 - 1) * 2^104.
const F32_MAX_EXACT: f64 = 3.40282346638528859811704183484516925440e38;

/// Extract the threshold literal of the hand-rolled `finite()` guard.
/// Panics if the guard is missing or no longer has the `<= <literal>` form —
/// which is deliberate: switching to isnan/isinf builtins would break the
/// Naga-portability constraint documented in the shader sources.
fn finite_threshold(src: &str, file: &str) -> f64 {
    let start = src
        .find("fn finite")
        .unwrap_or_else(|| panic!("no `fn finite` guard in {file}"));
    let body = &src[start..];
    let op = body.find("<=").unwrap_or_else(|| {
        panic!(
            "`fn finite` in {file} no longer compares against a literal threshold"
        )
    });
    let tail = body[op + 2..].trim_start();
    let token: String = tail
        .chars()
        .take_while(|c| {
            c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-')
        })
        .collect();
    token.parse::<f64>().unwrap_or_else(|e| {
        panic!(
            "finite() threshold in {file} is not a float literal ({token:?}): {e}"
        )
    })
}

#[test]
fn wgsl_finite_thresholds_accept_f32_max() {
    for (name, src) in [
        ("shaders.rs", MESH_WGSL),
        ("shaders3d.rs", MESH3D_WGSL),
        ("compute_shaders.rs", COMPUTE_WGSL),
    ] {
        let threshold = finite_threshold(src, name);
        assert!(
            threshold >= F32_MAX_EXACT,
            "{name}: finite() threshold {threshold:e} is below f32::MAX {F32_MAX_EXACT:e} — \
             under a truncating literal conversion the largest finite f32 (saturation target \
             of f64 field uploads) is discarded as non-finite on the WGSL path"
        );
        assert!(
            (threshold as f32).is_finite(),
            "{name}: finite() threshold {threshold:e} does not concretize to a finite f32 — \
             an infinite threshold makes `abs(value) <= threshold` accept infinity"
        );
    }
}

#[test]
fn msl_finite_guards_keep_builtin_predicates() {
    assert!(
        MSL_SRC.contains("isnan") && MSL_SRC.contains("isinf"),
        "shaders_metal.rs: the MSL guard must keep the isnan/isinf builtins (they render f32::MAX)"
    );
    assert!(
        !MSL_SRC.contains("3.402823466e38"),
        "shaders_metal.rs: MSL must not regress to a hand-rolled truncated f32::MAX literal"
    );
}
