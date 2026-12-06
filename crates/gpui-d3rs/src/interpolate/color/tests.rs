use super::cubehelix::cubehelix_default;
use super::hsl::Hsl;
use super::interpolate::interpolate_hsl;
use super::interpolate::interpolate_rgb;
use super::lab::Lab;
use crate::color::D3Color;

use approx::assert_relative_eq;

#[test]
fn test_hsl_roundtrip() {
    let original = D3Color::rgb(128, 64, 192);
    let hsl = Hsl::from_rgb(&original);
    let result = hsl.to_rgb();

    assert_relative_eq!(original.r, result.r, epsilon = 0.01);
    assert_relative_eq!(original.g, result.g, epsilon = 0.01);
    assert_relative_eq!(original.b, result.b, epsilon = 0.01);
}

#[test]
fn test_lab_roundtrip() {
    let original = D3Color::rgb(128, 64, 192);
    let lab = Lab::from_rgb(&original);
    let result = lab.to_rgb();

    assert_relative_eq!(original.r, result.r, epsilon = 0.02);
    assert_relative_eq!(original.g, result.g, epsilon = 0.02);
    assert_relative_eq!(original.b, result.b, epsilon = 0.02);
}

#[test]
fn test_interpolate_rgb() {
    let red = D3Color::rgb(255, 0, 0);
    let blue = D3Color::rgb(0, 0, 255);
    let interp = interpolate_rgb(red, blue);

    let start = interp(0.0);
    assert_relative_eq!(start.r, 1.0);
    assert_relative_eq!(start.b, 0.0);

    let end = interp(1.0);
    assert_relative_eq!(end.r, 0.0);
    assert_relative_eq!(end.b, 1.0);
}

#[test]
fn test_interpolate_hsl() {
    let red = D3Color::rgb(255, 0, 0);
    let blue = D3Color::rgb(0, 0, 255);
    let interp = interpolate_hsl(red, blue);

    let mid = interp(0.5);
    // Should be a purple/magenta color (around 270 degrees on HSL)
    assert!(mid.r > 0.3);
    assert!(mid.b > 0.3);
}

#[test]
fn test_cubehelix_default() {
    let interp = cubehelix_default();

    let start = interp(0.0);
    let mid = interp(0.5);
    let end = interp(1.0);

    // Start should be dark, end should be light
    let start_lum =
        0.299 * f64::from(start.r) + 0.587 * f64::from(start.g) + 0.114 * f64::from(start.b);
    let end_lum = 0.299 * f64::from(end.r) + 0.587 * f64::from(end.g) + 0.114 * f64::from(end.b);

    assert!(start_lum < f64::from(mid.g));
    assert!(end_lum > f64::from(mid.g));
}

#[test]
fn test_hcl_roundtrip() {
    let original = D3Color::rgb(128, 64, 192);
    let hcl = super::hcl::Hcl::from_rgb(&original);
    let result = hcl.to_rgb();

    assert_relative_eq!(original.r, result.r, epsilon = 0.02);
    assert_relative_eq!(original.g, result.g, epsilon = 0.02);
    assert_relative_eq!(original.b, result.b, epsilon = 0.02);
}

#[test]
fn test_hcl_from_lab_zero_chroma() {
    use super::lab::Lab;

    let gray = Lab {
        l: 50.0,
        a: 0.0,
        b: 0.0,
        alpha: 1.0,
    };
    let hcl = super::hcl::Hcl::from_lab(&gray);
    assert_eq!(hcl.c, 0.0);
    assert_eq!(hcl.h, 0.0);
}

#[test]
fn test_hcl_alpha_preserved() {
    use super::lab::Lab;

    let lab = Lab {
        l: 50.0,
        a: 10.0,
        b: 10.0,
        alpha: 0.5,
    };
    let hcl = super::hcl::Hcl::from_lab(&lab);
    assert_relative_eq!(hcl.alpha, 0.5, epsilon = 1e-10);
}

#[test]
fn test_interpolate_hsl_long() {
    let red = D3Color::rgb(255, 0, 0);
    let blue = D3Color::rgb(0, 0, 255);
    let interp = super::interpolate::interpolate_hsl_long(red, blue);

    let start = interp(0.0);
    let end = interp(1.0);
    assert_relative_eq!(start.r, red.r, epsilon = 0.01);
    assert_relative_eq!(end.b, blue.b, epsilon = 0.01);
}

#[test]
fn test_interpolate_hcl() {
    let red = D3Color::rgb(255, 0, 0);
    let blue = D3Color::rgb(0, 0, 255);
    let interp = super::interpolate::interpolate_hcl(red, blue);

    let mid = interp(0.5);
    assert!(mid.r > 0.2 || mid.b > 0.2);
}

#[test]
fn test_interpolate_hcl_long() {
    let red = D3Color::rgb(255, 0, 0);
    let blue = D3Color::rgb(0, 0, 255);
    let interp = super::interpolate::interpolate_hcl_long(red, blue);

    let start = interp(0.0);
    let end = interp(1.0);
    assert_relative_eq!(start.r, red.r, epsilon = 0.01);
    assert_relative_eq!(end.b, blue.b, epsilon = 0.01);
}

#[test]
fn test_interpolate_lab_endpoints() {
    let red = D3Color::rgb(255, 0, 0);
    let blue = D3Color::rgb(0, 0, 255);
    let interp = super::interpolate::interpolate_lab(red, blue);

    let start = interp(0.0);
    let end = interp(1.0);
    assert_relative_eq!(start.r, red.r, epsilon = 0.01);
    assert_relative_eq!(end.b, blue.b, epsilon = 0.01);
}

#[test]
fn test_interpolate_cubehelix() {
    let black = D3Color::rgb(0, 0, 0);
    let white = D3Color::rgb(255, 255, 255);
    let interp = super::interpolate::interpolate_cubehelix(black, white);

    let start = interp(0.0);
    let end = interp(1.0);
    assert_relative_eq!(start.r, black.r, epsilon = 0.01);
    assert_relative_eq!(end.r, white.r, epsilon = 0.01);
}

#[test]
fn test_interpolate_cubehelix_long() {
    let black = D3Color::rgb(0, 0, 0);
    let white = D3Color::rgb(255, 255, 255);
    let interp = super::interpolate::interpolate_cubehelix_long(black, white);

    let start = interp(0.0);
    let end = interp(1.0);
    assert_relative_eq!(start.r, black.r, epsilon = 0.01);
    assert_relative_eq!(end.r, white.r, epsilon = 0.01);
}

#[test]
fn test_cubehelix_custom() {
    let interp = super::cubehelix::cubehelix_custom(0.0, 1.0, 1.0, 1.0);
    let start = interp(0.0);
    let end = interp(1.0);

    assert_relative_eq!(start.r, 0.0, epsilon = 0.01);
    assert_relative_eq!(end.r, 1.0, epsilon = 0.01);
}

#[test]
fn test_achromatic_hue_preserved_in_hsl_hcl_cubehelix() {
    let blue = D3Color::rgb(0, 0, 255);
    let white = D3Color::rgb(255, 255, 255);
    let gray = D3Color::rgb(128, 128, 128);

    // Blue -> White in HSL should stay pure blue tint (b > r && b >= g), never veer through yellow/green!
    let hsl_mid = super::interpolate::interpolate_hsl(blue, white)(0.5);
    assert!(hsl_mid.b > hsl_mid.r + 0.2);
    assert_relative_eq!(hsl_mid.r, hsl_mid.g, epsilon = 0.02);

    // Gray -> Blue in HCL should preserve blue's hue
    let hcl_mid = super::interpolate::interpolate_hcl(gray, blue)(0.5);
    let mid_hcl = super::hcl::Hcl::from_rgb(&hcl_mid);
    let blue_hcl = super::hcl::Hcl::from_rgb(&blue);
    let hue_delta = ((mid_hcl.h - blue_hcl.h + 540.0) % 360.0) - 180.0;
    assert!(hue_delta.abs() < 5.0, "expected blue hue preserved, got delta {hue_delta}");

    // Cubehelix roundtrip on chromatic + gray colors
    let sample = D3Color::rgb(80, 160, 210);
    let ch = super::cubehelix::Cubehelix::from_rgb(&sample);
    let rt = ch.to_rgb();
    assert_relative_eq!(sample.r, rt.r, epsilon = 0.01);
    assert_relative_eq!(sample.g, rt.g, epsilon = 0.01);
    assert_relative_eq!(sample.b, rt.b, epsilon = 0.01);
    assert_relative_eq!(super::cubehelix::Cubehelix::from_rgb(&gray).s, 0.0, epsilon = 1e-5);
}

#[test]
fn test_cubehelix_long_vs_short_and_rgb_gamma_and_hue() {
    let red = D3Color::rgb(255, 40, 40);
    let orange = D3Color::rgb(255, 180, 40);
    let short_mid = super::interpolate::interpolate_cubehelix(red, orange)(0.5);
    let long_mid = super::interpolate::interpolate_cubehelix_long(red, orange)(0.5);
    // Short arc stays warm (high red, low blue); long arc swings through cyan/blue!
    assert!(short_mid.r > long_mid.r);
    assert!(long_mid.b > short_mid.b);

    let gamma_mid = super::interpolate::RgbInterpolator::new()
        .gamma(2.2)
        .interpolate(D3Color::rgb(255, 0, 0), D3Color::rgb(0, 0, 255))(0.5);
    // Gamma 2.2 midpoint is brighter than linear 0.5: (0.5)^(1/2.2) ≈ 0.7297
    assert_relative_eq!(gamma_mid.r, 0.5_f64.powf(1.0 / 2.2) as f32, epsilon = 0.01);
    assert_relative_eq!(gamma_mid.b, 0.5_f64.powf(1.0 / 2.2) as f32, epsilon = 0.01);

    let hue_interp = super::interpolate::interpolate_hue(350.0, 20.0);
    assert_relative_eq!(hue_interp(0.5), 5.0, epsilon = 1e-9);
    let nan_hue = super::interpolate::interpolate_hue(f64::NAN, 120.0);
    assert_relative_eq!(nan_hue(0.3), 120.0, epsilon = 1e-9);
}
