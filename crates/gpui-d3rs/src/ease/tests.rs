use super::ease_back_in;
use super::ease_back_out;
use super::ease_bounce_in;
use super::ease_bounce_in_out;
use super::ease_bounce_out;
use super::ease_circle_in;
use super::ease_circle_in_out;
use super::ease_circle_out;
use super::ease_cubic_in;
use super::ease_cubic_in_out;
use super::ease_cubic_out;
use super::ease_elastic_in;
use super::ease_elastic_out;
use super::ease_exp_in;
use super::ease_exp_in_out;
use super::ease_exp_out;
use super::ease_linear;
use super::ease_poly_in;
use super::ease_quad_in;
use super::ease_quad_in_out;
use super::ease_quad_out;
use super::ease_sin_in;
use super::ease_sin_in_out;
use super::ease_sin_out;
use super::ease_type::EaseType;

fn approx_eq(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn test_linear() {
    assert!(approx_eq(ease_linear(0.0), 0.0));
    assert!(approx_eq(ease_linear(0.5), 0.5));
    assert!(approx_eq(ease_linear(1.0), 1.0));
}

#[test]
fn test_quad() {
    assert!(approx_eq(ease_quad_in(0.0), 0.0));
    assert!(approx_eq(ease_quad_in(1.0), 1.0));
    assert!(approx_eq(ease_quad_out(0.0), 0.0));
    assert!(approx_eq(ease_quad_out(1.0), 1.0));
    assert!(approx_eq(ease_quad_in_out(0.0), 0.0));
    assert!(approx_eq(ease_quad_in_out(0.5), 0.5));
    assert!(approx_eq(ease_quad_in_out(1.0), 1.0));
}

#[test]
fn test_cubic() {
    assert!(approx_eq(ease_cubic_in(0.0), 0.0));
    assert!(approx_eq(ease_cubic_in(1.0), 1.0));
    assert!(approx_eq(ease_cubic_out(0.0), 0.0));
    assert!(approx_eq(ease_cubic_out(1.0), 1.0));
    assert!(approx_eq(ease_cubic_in_out(0.0), 0.0));
    assert!(approx_eq(ease_cubic_in_out(0.5), 0.5));
    assert!(approx_eq(ease_cubic_in_out(1.0), 1.0));
}

#[test]
fn test_sin() {
    assert!(approx_eq(ease_sin_in(0.0), 0.0));
    assert!(approx_eq(ease_sin_in(1.0), 1.0));
    assert!(approx_eq(ease_sin_out(0.0), 0.0));
    assert!(approx_eq(ease_sin_out(1.0), 1.0));
    assert!(approx_eq(ease_sin_in_out(0.0), 0.0));
    assert!(approx_eq(ease_sin_in_out(0.5), 0.5));
    assert!(approx_eq(ease_sin_in_out(1.0), 1.0));
}

#[test]
fn test_exp() {
    assert!(approx_eq(ease_exp_in(0.0), 0.0));
    assert!(approx_eq(ease_exp_in(1.0), 1.0));
    assert!(approx_eq(ease_exp_out(0.0), 0.0));
    assert!(approx_eq(ease_exp_out(1.0), 1.0));
    assert!(approx_eq(ease_exp_in_out(0.0), 0.0));
    assert!(approx_eq(ease_exp_in_out(1.0), 1.0));
}

#[test]
fn test_exp_and_elastic_match_d3_tpmt() {
    // d3-ease uses tpmt(x) = (2^(-10x) - 2^-10) / (1 - 2^-10), so
    // tpmt(1/2) = 1/33 exactly (qa/numeric/wolfram_cross_checks.wls:
    // wolfram_tpmt_half, wolfram_elastic_half; run via `just qa-wolfram`).
    // The unnormalized 2^(10t-10) curve gives 1/32 instead (3% off).
    assert!((ease_exp_in(0.5) - 1.0 / 33.0).abs() < 1e-12);
    assert!((ease_exp_out(0.5) - 32.0 / 33.0).abs() < 1e-12);
    // Elastic defaults (a = 1, period = 0.3): s/p = Pi/2 and (1/2)/p = 10*Pi/3,
    // so sin((s + 1/2)/p) = cos(10*Pi/3) = -1/2, giving
    // elastic_out(1/2) = 1 + (1/33)/2 = 67/66 and elastic_in(1/2) = -1/66.
    assert!((ease_elastic_out(0.5) - 67.0 / 66.0).abs() < 1e-9);
    assert!((ease_elastic_in(0.5) + 1.0 / 66.0).abs() < 1e-9);
}

#[test]
fn test_circle() {
    assert!(approx_eq(ease_circle_in(0.0), 0.0));
    assert!(approx_eq(ease_circle_in(1.0), 1.0));
    assert!(approx_eq(ease_circle_out(0.0), 0.0));
    assert!(approx_eq(ease_circle_out(1.0), 1.0));
    assert!(approx_eq(ease_circle_in_out(0.0), 0.0));
    assert!(approx_eq(ease_circle_in_out(0.5), 0.5));
    assert!(approx_eq(ease_circle_in_out(1.0), 1.0));
}

#[test]
fn test_elastic() {
    assert!(approx_eq(ease_elastic_in(0.0), 0.0));
    assert!(approx_eq(ease_elastic_in(1.0), 1.0));
    assert!(approx_eq(ease_elastic_out(0.0), 0.0));
    assert!(approx_eq(ease_elastic_out(1.0), 1.0));
}

#[test]
fn test_back() {
    assert!(approx_eq(ease_back_in(0.0), 0.0));
    assert!(approx_eq(ease_back_in(1.0), 1.0));
    assert!(approx_eq(ease_back_out(0.0), 0.0));
    assert!(approx_eq(ease_back_out(1.0), 1.0));
    // Back goes outside [0, 1] during animation
    assert!(ease_back_in(0.5) < 0.0);
    assert!(ease_back_out(0.5) > 1.0);
}

#[test]
fn test_bounce() {
    assert!(approx_eq(ease_bounce_in(0.0), 0.0));
    assert!(approx_eq(ease_bounce_in(1.0), 1.0));
    assert!(approx_eq(ease_bounce_out(0.0), 0.0));
    assert!(approx_eq(ease_bounce_out(1.0), 1.0));
    assert!(approx_eq(ease_bounce_in_out(0.0), 0.0));
    assert!(approx_eq(ease_bounce_in_out(1.0), 1.0));
}

#[test]
fn test_poly() {
    let poly3_in = ease_poly_in(3.0);
    assert!(approx_eq(poly3_in(0.0), 0.0));
    assert!(approx_eq(poly3_in(1.0), 1.0));
    assert!(approx_eq(poly3_in(0.5), ease_cubic_in(0.5)));
}

#[test]
fn test_ease_type_enum() {
    assert!(approx_eq(EaseType::Linear.ease(0.5), 0.5));
    assert!(approx_eq(EaseType::CubicInOut.ease(0.0), 0.0));
    assert!(approx_eq(EaseType::CubicInOut.ease(1.0), 1.0));
}

#[test]
fn test_all_ease_types_at_endpoints() {
    let types = vec![
        EaseType::Linear,
        EaseType::QuadIn,
        EaseType::QuadOut,
        EaseType::QuadInOut,
        EaseType::CubicIn,
        EaseType::CubicOut,
        EaseType::CubicInOut,
        EaseType::SinIn,
        EaseType::SinOut,
        EaseType::SinInOut,
        EaseType::ExpIn,
        EaseType::ExpOut,
        EaseType::ExpInOut,
        EaseType::CircleIn,
        EaseType::CircleOut,
        EaseType::CircleInOut,
        EaseType::ElasticIn,
        EaseType::ElasticOut,
        EaseType::ElasticInOut,
        EaseType::BackIn,
        EaseType::BackOut,
        EaseType::BackInOut,
        EaseType::BounceIn,
        EaseType::BounceOut,
        EaseType::BounceInOut,
    ];

    for ease_type in types {
        assert!(
            approx_eq(ease_type.ease(0.0), 0.0),
            "{ease_type:?} should be 0 at t=0"
        );
        assert!(
            approx_eq(ease_type.ease(1.0), 1.0),
            "{ease_type:?} should be 1 at t=1"
        );
        let mid = ease_type.ease(0.5);
        assert!(mid.is_finite(), "{ease_type:?} should be finite at t=0.5");
    }
}

#[test]
fn test_ease_type_equality() {
    assert_eq!(EaseType::Linear, EaseType::Linear);
    assert_ne!(EaseType::Linear, EaseType::QuadIn);
}
