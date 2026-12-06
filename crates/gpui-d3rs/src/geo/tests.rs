use super::consts::EPSILON;
use super::consts::HALF_PI;
use super::geo_bounds;
use super::geo_centroid;
use super::geo_contains;
use super::geo_distance;
use super::geo_interpolate;
use super::geo_length;
use super::misc::degrees;
use super::misc::radians;
use super::rotation::Rotation;
use std::f64::consts::PI;

#[test]
fn test_radians_degrees() {
    assert!((radians(180.0) - PI).abs() < EPSILON);
    assert!((degrees(PI) - 180.0).abs() < EPSILON);
    assert!((radians(90.0) - HALF_PI).abs() < EPSILON);
}

#[test]
fn test_geo_distance() {
    // Distance from (0,0) to (90,0) should be pi/2
    let d = geo_distance(0.0, 0.0, 90.0, 0.0);
    assert!((d - HALF_PI).abs() < 1e-10);

    // Distance from (0,0) to (0,90) should be pi/2
    let d = geo_distance(0.0, 0.0, 0.0, 90.0);
    assert!((d - HALF_PI).abs() < 1e-10);

    // Distance from (0,0) to (180,0) should be pi
    let d = geo_distance(0.0, 0.0, 180.0, 0.0);
    assert!((d - PI).abs() < 1e-10);
}

#[test]
fn test_geo_length() {
    let coords = vec![(0.0, 0.0), (90.0, 0.0)];
    let len = geo_length(&coords);
    assert!((len - HALF_PI).abs() < 1e-10);

    let coords = vec![(0.0, 0.0), (90.0, 0.0), (180.0, 0.0)];
    let len = geo_length(&coords);
    assert!((len - PI).abs() < 1e-10);
}

#[test]
fn test_geo_interpolate() {
    // Midpoint between (0,0) and (90,0)
    let (lon, lat) = geo_interpolate(0.0, 0.0, 90.0, 0.0, 0.5);
    assert!((lon - 45.0).abs() < 1e-6);
    assert!(lat.abs() < 1e-6);

    // Start point
    let (lon, lat) = geo_interpolate(0.0, 0.0, 90.0, 0.0, 0.0);
    assert!((lon - 0.0).abs() < 1e-6);
    assert!((lat - 0.0).abs() < 1e-6);

    // End point
    let (lon, lat) = geo_interpolate(0.0, 0.0, 90.0, 0.0, 1.0);
    assert!((lon - 90.0).abs() < 1e-6);
    assert!(lat.abs() < 1e-6);
}

#[test]
fn test_geo_bounds() {
    let coords = vec![(-10.0, -20.0), (30.0, 40.0), (0.0, 0.0)];
    let ((min_lon, min_lat), (max_lon, max_lat)) = geo_bounds(&coords);
    assert!((min_lon - (-10.0)).abs() < EPSILON);
    assert!((min_lat - (-20.0)).abs() < EPSILON);
    assert!((max_lon - 30.0).abs() < EPSILON);
    assert!((max_lat - 40.0).abs() < EPSILON);
}

#[test]
fn test_geo_centroid() {
    let coords = vec![(0.0, 0.0), (90.0, 0.0), (45.0, 45.0)];
    let (lon, lat) = geo_centroid(&coords);
    // Centroid should be somewhere in the middle
    assert!(lon > 0.0 && lon < 90.0);
    assert!(lat > 0.0 && lat < 45.0);
}

#[test]
fn test_geo_contains() {
    // Simple square polygon
    let coords = vec![
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 10.0),
        (0.0, 10.0),
        (0.0, 0.0),
    ];

    assert!(geo_contains(&coords, 5.0, 5.0));
    assert!(!geo_contains(&coords, 15.0, 5.0));
    assert!(!geo_contains(&coords, -5.0, 5.0));
}

#[test]
fn test_rotation() {
    let rot = Rotation::new().angles(90.0, 0.0, 0.0);
    let (lon, lat) = rot.rotate(0.0, 0.0);
    assert!((lon - 90.0).abs() < 1e-6);
    assert!(lat.abs() < 1e-6);
}

#[test]
fn test_rotation_inverse() {
    let rot = Rotation::new().angles(45.0, 30.0, 0.0);
    let original = (10.0, 20.0);
    let rotated = rot.rotate(original.0, original.1);
    let inverted = rot.invert(rotated.0, rotated.1);
    assert!((inverted.0 - original.0).abs() < 1e-6);
    assert!((inverted.1 - original.1).abs() < 1e-6);
}

#[test]
fn test_geo_antimeridian_area_circle_and_new_projections() {
    use super::{
        EqualEarth, GeoJsonGeometry, NaturalEarth1, Projection, geo_area, geo_area_geometry,
        geo_bounds, geo_circle, geo_contains, geo_contains_geometry,
    };

    // Octant spherical triangle has exact area pi / 2 steradians
    let octant = vec![(0.0, 0.0), (90.0, 0.0), (0.0, 90.0), (0.0, 0.0)];
    assert!((geo_area(&octant) - HALF_PI).abs() < 1e-9);

    // Antimeridian-crossing Fiji box
    let fiji_box = vec![
        (175.0, -20.0),
        (-175.0, -20.0),
        (-175.0, -10.0),
        (175.0, -10.0),
        (175.0, -20.0),
    ];
    assert!(geo_contains(&fiji_box, 179.5, -15.0));
    assert!(geo_contains(&fiji_box, -179.5, -15.0));
    assert!(!geo_contains(&fiji_box, 0.0, -15.0));

    let ((west, min_lat), (east, max_lat)) = geo_bounds(&fiji_box);
    assert!((west - 175.0).abs() < 1e-9);
    assert!((east - (-175.0)).abs() < 1e-9);
    assert!((min_lat - (-20.0)).abs() < 1e-9);
    assert!((max_lat - (-10.0)).abs() < 1e-9);

    // Polygon with interior hole subtracts hole area and excludes hole points
    let outer = vec![(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0), (0.0, 0.0)];
    let hole = vec![(5.0, 5.0), (5.0, 15.0), (15.0, 15.0), (15.0, 5.0), (5.0, 5.0)];
    let poly_with_hole = GeoJsonGeometry::Polygon(vec![outer.clone(), hole.clone()]);
    assert!((geo_area_geometry(&poly_with_hole) - (geo_area(&outer) - geo_area(&hole))).abs() < 1e-12);
    assert!(!geo_contains_geometry(&poly_with_hole, 10.0, 10.0));
    assert!(geo_contains_geometry(&poly_with_hole, 2.0, 2.0));

    // geo_circle generates equidistant ring on the sphere
    let circle = geo_circle((12.5, 41.9), 15.0, 6.0);
    assert!(circle.len() >= 61);
    assert_eq!(circle.first(), circle.last());
    for &(lon, lat) in &circle {
        assert!((geo_distance(12.5, 41.9, lon, lat) - radians(15.0)).abs() < 1e-9);
    }

    // EqualEarth & NaturalEarth1 forward + inverse roundtrip
    let ee = EqualEarth::new().translate(480.0, 250.0);
    let (ex, ey) = ee.project(-74.0, 40.7);
    let (elon, elat) = ee.invert(ex, ey).expect("EqualEarth invert");
    assert!((elon - (-74.0)).abs() < 1e-6);
    assert!((elat - 40.7).abs() < 1e-6);

    let ne = NaturalEarth1::new().translate(480.0, 250.0);
    let (nx, ny) = ne.project(139.7, 35.7);
    let (nlon, nlat) = ne.invert(nx, ny).expect("NaturalEarth1 invert");
    assert!((nlon - 139.7).abs() < 1e-6);
    assert!((nlat - 35.7).abs() < 1e-6);
}
