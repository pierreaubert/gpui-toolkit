//! d3-geo - Geographic projections and paths
//!
//! This module provides D3.js-style geographic projections for mapping
//! spherical coordinates (longitude, latitude) to planar coordinates (x, y).
//!
//! # Example
//!
//! ```rust
//! use d3rs::geo::{Mercator, Projection};
//!
//! let projection = Mercator::new()
//!     .scale(100.0)
//!     .translate(400.0, 300.0);
//!
//! // Project a point (longitude, latitude) to (x, y)
//! let (x, y) = projection.project(0.0, 0.0);
//!
//! // Inverse projection (x, y) to (longitude, latitude)
//! if let Some((lon, lat)) = projection.invert(x, y) {
//!     println!("Longitude: {}, Latitude: {}", lon, lat);
//! }
//! ```

pub use graticule::{Graticule, GraticuleConfig};
pub use path::{GeoJsonGeometry, GeoPath, GeoPathConfig};
pub use projection::{
    Albers, ConicEqualArea, EqualEarth, Equirectangular, Mercator, NaturalEarth1, Orthographic,
    Projection, Stereographic, TransverseMercator,
};

mod graticule;
mod path;
pub mod projection;
pub mod projection_stream;
pub mod stream;
pub mod topojson;
pub mod versor;

pub use topojson::{
    CountyFeature, TopoJsonBudget, TopoJsonError, parse_counties, parse_counties_with_budget,
    parse_county_states, parse_land, parse_land_with_budget,
};

mod consts;
mod misc;
mod rotation;
#[cfg(test)]
mod tests;

pub use consts::*;
pub use misc::*;
pub use rotation::*;
pub use stream::*;

/// Calculate the great-circle distance between two points on a sphere.
///
/// Uses the Haversine formula. Returns distance in radians.
/// Multiply by Earth's radius (6371 km) for kilometers.
///
/// # Arguments
/// * `lon1`, `lat1` - First point in degrees
/// * `lon2`, `lat2` - Second point in degrees
///
/// # Example
/// ```rust
/// use d3rs::geo::geo_distance;
/// let dist = geo_distance(0.0, 0.0, 90.0, 0.0);
/// assert!((dist - std::f64::consts::FRAC_PI_2).abs() < 1e-10);
/// ```
pub fn geo_distance(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    let lambda1 = radians(lon1);
    let phi1 = radians(lat1);
    let lambda2 = radians(lon2);
    let phi2 = radians(lat2);

    let sin_phi1 = phi1.sin();
    let cos_phi1 = phi1.cos();
    let sin_phi2 = phi2.sin();
    let cos_phi2 = phi2.cos();
    let delta_lambda = lambda2 - lambda1;
    let cos_delta_lambda = delta_lambda.cos();

    let sin_sigma = ((cos_phi2 * delta_lambda.sin()).powi(2)
        + (cos_phi1 * sin_phi2 - sin_phi1 * cos_phi2 * cos_delta_lambda).powi(2))
    .sqrt();
    let cos_sigma = sin_phi1 * sin_phi2 + cos_phi1 * cos_phi2 * cos_delta_lambda;

    sin_sigma.atan2(cos_sigma)
}

/// Calculate the length of a `GeoJSON` `LineString` or `MultiLineString` in radians.
///
/// # Arguments
/// * `coordinates` - Slice of (longitude, latitude) pairs in degrees
pub fn geo_length(coordinates: &[(f64, f64)]) -> f64 {
    if coordinates.len() < 2 {
        return 0.0;
    }

    let mut length = 0.0;
    for i in 1..coordinates.len() {
        let (lon1, lat1) = coordinates[i - 1];
        let (lon2, lat2) = coordinates[i];
        length += geo_distance(lon1, lat1, lon2, lat2);
    }
    length
}

/// Spherical linear interpolation between two points on a sphere.
///
/// # Arguments
/// * `lon1`, `lat1` - First point in degrees
/// * `lon2`, `lat2` - Second point in degrees
/// * `t` - Interpolation parameter [0, 1]
///
/// # Returns
/// Interpolated point (longitude, latitude) in degrees
pub fn geo_interpolate(lon1: f64, lat1: f64, lon2: f64, lat2: f64, t: f64) -> (f64, f64) {
    let lambda1 = radians(lon1);
    let phi1 = radians(lat1);
    let lambda2 = radians(lon2);
    let phi2 = radians(lat2);

    let cos_phi1 = phi1.cos();
    let sin_phi1 = phi1.sin();
    let cos_phi2 = phi2.cos();
    let sin_phi2 = phi2.sin();
    let cos_lambda1 = lambda1.cos();
    let sin_lambda1 = lambda1.sin();
    let cos_lambda2 = lambda2.cos();
    let sin_lambda2 = lambda2.sin();

    // Cartesian coordinates
    let x1 = cos_phi1 * cos_lambda1;
    let y1 = cos_phi1 * sin_lambda1;
    let z1 = sin_phi1;

    let x2 = cos_phi2 * cos_lambda2;
    let y2 = cos_phi2 * sin_lambda2;
    let z2 = sin_phi2;

    // Spherical interpolation
    let d = geo_distance(lon1, lat1, lon2, lat2);

    if d.abs() < EPSILON {
        return (lon1, lat1);
    }

    let sin_d = d.sin();
    let a = ((1.0 - t) * d).sin() / sin_d;
    let b = (t * d).sin() / sin_d;

    let x = a * x1 + b * x2;
    let y = a * y1 + b * y2;
    let z = a * z1 + b * z2;

    let lon = degrees(y.atan2(x));
    let lat = degrees(z.atan2((x * x + y * y).sqrt()));

    (lon, lat)
}

fn wrap_lon_rad(lambda: f64) -> f64 {
    if lambda.abs() <= std::f64::consts::PI {
        lambda
    } else {
        let s = if lambda >= 0.0 { 1.0 } else { -1.0 };
        s * ((lambda.abs() + std::f64::consts::PI) % TAU - std::f64::consts::PI)
    }
}

/// D3 spherical excess in `[0, 4π]` where clockwise rings represent `< 2π` regions.
fn d3_ring_spherical_area_rad(ring_rad: &[(f64, f64)]) -> f64 {
    let m = if ring_rad.len() > 1 && ring_rad[0] == ring_rad[ring_rad.len() - 1] {
        ring_rad.len() - 1
    } else {
        ring_rad.len()
    };
    if m < 3 {
        return 0.0;
    }

    let mut sum = 0.0_f64;
    let mut c_comp = 0.0_f64;
    let mut lambda0 = wrap_lon_rad(ring_rad[m - 1].0);
    let phi0_half = ring_rad[m - 1].1 * 0.5 + std::f64::consts::FRAC_PI_4;
    let (mut sin_phi0, mut cos_phi0) = phi0_half.sin_cos();

    for &(raw_lon, raw_lat) in &ring_rad[..m] {
        let lambda = wrap_lon_rad(raw_lon);
        let phi_half = raw_lat * 0.5 + std::f64::consts::FRAC_PI_4;
        let (sin_phi, cos_phi) = phi_half.sin_cos();
        let d_lambda = lambda - lambda0;
        let sd = if d_lambda >= 0.0 { 1.0 } else { -1.0 };
        let ad = sd * d_lambda;
        let k = sin_phi0 * sin_phi;
        let u = cos_phi0 * cos_phi + k * ad.cos();
        let v = k * sd * ad.sin();
        let term = v.atan2(u);
        let y = term - c_comp;
        let t = sum + y;
        c_comp = (t - sum) - y;
        sum = t;

        lambda0 = lambda;
        sin_phi0 = sin_phi;
        cos_phi0 = cos_phi;
    }

    let mut area_ring = 2.0 * sum;
    if area_ring < 0.0 {
        area_ring += 2.0 * TAU;
    }
    area_ring
}

/// Calculate the spherical area of a polygon ring in steradians (`d3.geoArea`).
///
/// Uses the exact half-angle spherical excess formula, handling antimeridian
/// crossings and polar rings accurately. Returns the bounded `[0, 2π]` area
/// regardless of whether the ring is wound CW or CCW.
pub fn geo_area(coordinates: &[(f64, f64)]) -> f64 {
    let ring_rad: Vec<(f64, f64)> = coordinates
        .iter()
        .map(|&(lon, lat)| (radians(lon), radians(lat)))
        .collect();
    let d3_area = d3_ring_spherical_area_rad(&ring_rad);
    if d3_area > 2.0 * std::f64::consts::PI {
        2.0 * TAU - d3_area
    } else {
        d3_area
    }
}

/// Calculate the spherical area of a `GeoJsonGeometry` in steradians, subtracting interior polygon holes.
pub fn geo_area_geometry(geometry: &GeoJsonGeometry) -> f64 {
    match geometry {
        GeoJsonGeometry::Point(_, _)
        | GeoJsonGeometry::MultiPoint(_)
        | GeoJsonGeometry::LineString(_)
        | GeoJsonGeometry::MultiLineString(_) => 0.0,
        GeoJsonGeometry::Polygon(rings) => {
            if rings.is_empty() {
                return 0.0;
            }
            let exterior = geo_area(&rings[0]);
            let holes: f64 = rings[1..].iter().map(|r| geo_area(r)).sum();
            (exterior - holes).max(0.0)
        }
        GeoJsonGeometry::MultiPolygon(polygons) => polygons
            .iter()
            .map(|rings| {
                if rings.is_empty() {
                    0.0
                } else {
                    let exterior = geo_area(&rings[0]);
                    let holes: f64 = rings[1..].iter().map(|r| geo_area(r)).sum();
                    (exterior - holes).max(0.0)
                }
            })
            .sum(),
    }
}

/// Calculate the antimeridian-aware spherical bounding box of geographic coordinates (`d3.geoBounds`).
///
/// When coordinates wrap across ±180°, `min_lon > max_lon` denotes the minimal eastward
/// longitude arc `[west, east]` spanning `(east + 360.0) - west` degrees.
pub fn geo_bounds(coordinates: &[(f64, f64)]) -> ((f64, f64), (f64, f64)) {
    if coordinates.is_empty() {
        return ((f64::NAN, f64::NAN), (f64::NAN, f64::NAN));
    }

    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    let mut lons: Vec<f64> = Vec::with_capacity(coordinates.len());

    for &(lon, lat) in coordinates {
        if !lon.is_finite() || !lat.is_finite() {
            continue;
        }
        min_lat = min_lat.min(lat);
        max_lat = max_lat.max(lat);
        let wrapped = if (-180.0..=180.0).contains(&lon) {
            lon
        } else {
            ((lon + 180.0).rem_euclid(360.0)) - 180.0
        };
        lons.push(wrapped);
    }

    if lons.is_empty() {
        return ((f64::NAN, f64::NAN), (f64::NAN, f64::NAN));
    }

    lons.sort_by(f64::total_cmp);
    lons.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);

    if lons.len() == 1 {
        return ((lons[0], min_lat), (lons[0], max_lat));
    }

    let wrap_gap = (lons[0] + 360.0) - lons[lons.len() - 1];
    let mut max_internal_gap = -1.0_f64;
    let mut max_gap_idx = 0usize;
    for i in 0..lons.len() - 1 {
        let gap = lons[i + 1] - lons[i];
        if gap > max_internal_gap {
            max_internal_gap = gap;
            max_gap_idx = i;
        }
    }

    let (west, east) = if max_internal_gap > wrap_gap + 1e-12 {
        // Minimal longitude arc crosses ±180° from lons[max_gap_idx + 1] eastward to lons[max_gap_idx]
        (lons[max_gap_idx + 1], lons[max_gap_idx])
    } else {
        (lons[0], lons[lons.len() - 1])
    };

    ((west, min_lat), (east, max_lat))
}

/// Calculate the antimeridian-aware spherical bounding box of a `GeoJsonGeometry`.
pub fn geo_bounds_geometry(geometry: &GeoJsonGeometry) -> ((f64, f64), (f64, f64)) {
    let mut pts = Vec::new();
    match geometry {
        GeoJsonGeometry::Point(lon, lat) => pts.push((*lon, *lat)),
        GeoJsonGeometry::MultiPoint(p) | GeoJsonGeometry::LineString(p) => pts.extend_from_slice(p),
        GeoJsonGeometry::MultiLineString(lines) | GeoJsonGeometry::Polygon(lines) => {
            for line in lines {
                pts.extend_from_slice(line);
            }
        }
        GeoJsonGeometry::MultiPolygon(polys) => {
            for poly in polys {
                for ring in poly {
                    pts.extend_from_slice(ring);
                }
            }
        }
    }
    geo_bounds(&pts)
}

#[inline]
fn unit_vec_deg(lon: f64, lat: f64) -> [f64; 3] {
    let lambda = radians(lon);
    let phi = radians(lat);
    let (sin_p, cos_p) = phi.sin_cos();
    let (sin_l, cos_l) = lambda.sin_cos();
    [cos_p * cos_l, cos_p * sin_l, sin_p]
}

#[inline]
fn vec_to_lon_lat(v: [f64; 3]) -> (f64, f64) {
    let hyp = v[0].hypot(v[1]);
    if hyp == 0.0 && v[2] == 0.0 {
        return (f64::NAN, f64::NAN);
    }
    (degrees(v[1].atan2(v[0])), degrees(v[2].atan2(hyp)))
}

/// Calculate the spherical centroid of geographic coordinates (`d3.geoCentroid`).
///
/// Uses spherical-triangle area weighting for polygons/rings (`>= 3` vertices),
/// falling back to great-circle arc-length weighting for collinear lines and
/// 3D unit-vector mean for point sets.
pub fn geo_centroid(coordinates: &[(f64, f64)]) -> (f64, f64) {
    if coordinates.is_empty() {
        return (f64::NAN, f64::NAN);
    }

    let m = if coordinates.len() > 1 && coordinates[0] == coordinates[coordinates.len() - 1] {
        coordinates.len() - 1
    } else {
        coordinates.len()
    };

    if m >= 3 {
        let u0 = unit_vec_deg(coordinates[0].0, coordinates[0].1);
        let mut area_sum = 0.0_f64;
        let mut moment = [0.0_f64; 3];
        for i in 1..m - 1 {
            let u1 = unit_vec_deg(coordinates[i].0, coordinates[i].1);
            let u2 = unit_vec_deg(coordinates[i + 1].0, coordinates[i + 1].1);
            let cross12 = [
                u1[1] * u2[2] - u1[2] * u2[1],
                u1[2] * u2[0] - u1[0] * u2[2],
                u1[0] * u2[1] - u1[1] * u2[0],
            ];
            let det = u0[0] * cross12[0] + u0[1] * cross12[1] + u0[2] * cross12[2];
            let dot01 = u0[0] * u1[0] + u0[1] * u1[1] + u0[2] * u1[2];
            let dot12 = u1[0] * u2[0] + u1[1] * u2[1] + u1[2] * u2[2];
            let dot20 = u2[0] * u0[0] + u2[1] * u0[1] + u2[2] * u0[2];
            let omega = 2.0 * det.atan2(1.0 + dot01 + dot12 + dot20);

            let cx = u0[0] + u1[0] + u2[0];
            let cy = u0[1] + u1[1] + u2[1];
            let cz = u0[2] + u1[2] + u2[2];
            let norm = (cx * cx + cy * cy + cz * cz).sqrt();
            if norm > 1e-12 {
                area_sum += omega;
                moment[0] += omega * (cx / norm);
                moment[1] += omega * (cy / norm);
                moment[2] += omega * (cz / norm);
            }
        }
        if area_sum.abs() > 1e-11 {
            let sign = if area_sum >= 0.0 { 1.0 } else { -1.0 };
            let dir = [moment[0] * sign, moment[1] * sign, moment[2] * sign];
            if dir[0].hypot(dir[1]).hypot(dir[2]) > 1e-12 {
                return vec_to_lon_lat(dir);
            }
        }
    }

    if coordinates.len() >= 2 {
        let mut arc_moment = [0.0_f64; 3];
        let mut total_len = 0.0_f64;
        for pair in coordinates.windows(2) {
            let d = geo_distance(pair[0].0, pair[0].1, pair[1].0, pair[1].1);
            if d > 1e-12 {
                let u0 = unit_vec_deg(pair[0].0, pair[0].1);
                let u1 = unit_vec_deg(pair[1].0, pair[1].1);
                let mx = u0[0] + u1[0];
                let my = u0[1] + u1[1];
                let mz = u0[2] + u1[2];
                let norm = (mx * mx + my * my + mz * mz).sqrt();
                if norm > 1e-12 {
                    total_len += d;
                    arc_moment[0] += d * (mx / norm);
                    arc_moment[1] += d * (my / norm);
                    arc_moment[2] += d * (mz / norm);
                }
            }
        }
        if total_len > 1e-12 {
            return vec_to_lon_lat(arc_moment);
        }
    }

    let mut x_sum = 0.0;
    let mut y_sum = 0.0;
    let mut z_sum = 0.0;
    for &(lon, lat) in &coordinates[..m] {
        let u = unit_vec_deg(lon, lat);
        x_sum += u[0];
        y_sum += u[1];
        z_sum += u[2];
    }
    vec_to_lon_lat([x_sum, y_sum, z_sum])
}

/// Calculate the spherical centroid of a `GeoJsonGeometry`.
pub fn geo_centroid_geometry(geometry: &GeoJsonGeometry) -> (f64, f64) {
    match geometry {
        GeoJsonGeometry::Point(lon, lat) => (*lon, *lat),
        GeoJsonGeometry::MultiPoint(pts) => {
            if pts.is_empty() {
                return (f64::NAN, f64::NAN);
            }
            let mut sum = [0.0_f64; 3];
            for &(lon, lat) in pts {
                let u = unit_vec_deg(lon, lat);
                sum[0] += u[0];
                sum[1] += u[1];
                sum[2] += u[2];
            }
            vec_to_lon_lat(sum)
        }
        GeoJsonGeometry::LineString(line) => geo_centroid(line),
        GeoJsonGeometry::MultiLineString(lines) => {
            let mut sum = [0.0_f64; 3];
            let mut total = 0.0;
            for line in lines {
                let len = geo_length(line);
                let (clon, clat) = geo_centroid(line);
                if clon.is_finite() && clat.is_finite() && len > 0.0 {
                    let u = unit_vec_deg(clon, clat);
                    sum[0] += len * u[0];
                    sum[1] += len * u[1];
                    sum[2] += len * u[2];
                    total += len;
                }
            }
            if total > 0.0 {
                vec_to_lon_lat(sum)
            } else {
                (f64::NAN, f64::NAN)
            }
        }
        GeoJsonGeometry::Polygon(rings) => {
            if rings.is_empty() {
                return (f64::NAN, f64::NAN);
            }
            let ext_area = geo_area(&rings[0]);
            let (elon, elat) = geo_centroid(&rings[0]);
            if !elon.is_finite() || ext_area <= 0.0 {
                return (elon, elat);
            }
            let eu = unit_vec_deg(elon, elat);
            let mut moment = [ext_area * eu[0], ext_area * eu[1], ext_area * eu[2]];
            for hole in &rings[1..] {
                let ha = geo_area(hole);
                let (hlon, hlat) = geo_centroid(hole);
                if hlon.is_finite() && ha > 0.0 {
                    let hu = unit_vec_deg(hlon, hlat);
                    moment[0] -= ha * hu[0];
                    moment[1] -= ha * hu[1];
                    moment[2] -= ha * hu[2];
                }
            }
            vec_to_lon_lat(moment)
        }
        GeoJsonGeometry::MultiPolygon(polys) => {
            let mut moment = [0.0_f64; 3];
            let mut total = 0.0;
            for rings in polys {
                let poly = GeoJsonGeometry::Polygon(rings.clone());
                let area = geo_area_geometry(&poly);
                let (clon, clat) = geo_centroid_geometry(&poly);
                if clon.is_finite() && area > 0.0 {
                    let u = unit_vec_deg(clon, clat);
                    moment[0] += area * u[0];
                    moment[1] += area * u[1];
                    moment[2] += area * u[2];
                    total += area;
                }
            }
            if total > 0.0 {
                vec_to_lon_lat(moment)
            } else {
                (f64::NAN, f64::NAN)
            }
        }
    }
}

/// Generate a closed spherical small-circle polygon ring centered at `center = (lon_deg, lat_deg)`
/// with angular radius `radius_deg` and sampling step `precision_deg` (`d3.geoCircle`).
pub fn geo_circle(center: (f64, f64), radius_deg: f64, precision_deg: f64) -> Vec<(f64, f64)> {
    if !radius_deg.is_finite() || radius_deg <= 0.0 {
        return Vec::new();
    }
    let step_deg = if precision_deg.is_finite() && precision_deg > 0.0 {
        precision_deg
    } else {
        6.0
    };
    let steps = ((360.0 / step_deg).ceil() as usize).max(4);
    let r = radians(radius_deg.min(180.0));
    let (sin_r, cos_r) = r.sin_cos();

    let lambda_c = radians(center.0);
    let phi_c = radians(center.1);
    let (sin_p, cos_p) = phi_c.sin_cos();
    let (sin_l, cos_l) = lambda_c.sin_cos();

    // Exact pole-free orthonormal frame {c, u_north, v_east} on S^2:
    let c = [cos_p * cos_l, cos_p * sin_l, sin_p];
    let u = [-sin_p * cos_l, -sin_p * sin_l, cos_p];
    let v = [-sin_l, cos_l, 0.0];

    let mut ring = Vec::with_capacity(steps + 1);
    for i in 0..steps {
        // Clockwise around center (North -> East -> South -> West) matching d3.geoCircle
        let theta = (i as f64 / steps as f64) * TAU;
        let (sin_t, cos_t) = theta.sin_cos();
        let px = cos_r * c[0] + sin_r * (cos_t * u[0] + sin_t * v[0]);
        let py = cos_r * c[1] + sin_r * (cos_t * u[1] + sin_t * v[1]);
        let pz = cos_r * c[2] + sin_r * (cos_t * u[2] + sin_t * v[2]);
        ring.push(vec_to_lon_lat([px, py, pz]));
    }
    if let Some(&first) = ring.first() {
        ring.push(first);
    }
    ring
}

/// Check if a point `(lon, lat)` is inside a spherical polygon ring (`d3.geoContains`).
///
/// Uses spherical great-circle winding so antimeridian-crossing rings and polar caps
/// work accurately. Normalizes single-ring orientation to the bounded (`<= 2π` sr) region.
pub fn geo_contains(coordinates: &[(f64, f64)], lon: f64, lat: f64) -> bool {
    let m = if coordinates.len() > 1 && coordinates[0] == coordinates[coordinates.len() - 1] {
        coordinates.len() - 1
    } else {
        coordinates.len()
    };
    if m < 3 {
        return false;
    }

    let mut ring_rad: Vec<(f64, f64)> = coordinates[..m]
        .iter()
        .map(|&(lo, la)| (radians(lo), radians(la)))
        .collect();

    if d3_ring_spherical_area_rad(&ring_rad) > 2.0 * std::f64::consts::PI {
        ring_rad.reverse();
    }

    path::clip::polygon_contains(&[ring_rad], (radians(lon), radians(lat)))
}

/// Check if a `GeoJsonGeometry` contains `(lon, lat)` on the sphere, honoring polygon holes.
pub fn geo_contains_geometry(geometry: &GeoJsonGeometry, lon: f64, lat: f64) -> bool {
    match geometry {
        GeoJsonGeometry::Point(px, py) => geo_distance(*px, *py, lon, lat) < 1e-9,
        GeoJsonGeometry::MultiPoint(pts) => pts
            .iter()
            .any(|&(px, py)| geo_distance(px, py, lon, lat) < 1e-9),
        GeoJsonGeometry::LineString(line) => line.windows(2).any(|seg| {
            let ab = geo_distance(seg[0].0, seg[0].1, seg[1].0, seg[1].1);
            let ap = geo_distance(seg[0].0, seg[0].1, lon, lat);
            let pb = geo_distance(lon, lat, seg[1].0, seg[1].1);
            (ap + pb - ab).abs() < 1e-9
        }),
        GeoJsonGeometry::MultiLineString(lines) => lines
            .iter()
            .any(|line| geo_contains_geometry(&GeoJsonGeometry::LineString(line.clone()), lon, lat)),
        GeoJsonGeometry::Polygon(rings) => {
            if rings.is_empty() || !geo_contains(&rings[0], lon, lat) {
                return false;
            }
            !rings[1..].iter().any(|hole| geo_contains(hole, lon, lat))
        }
        GeoJsonGeometry::MultiPolygon(polys) => polys.iter().any(|rings| {
            !rings.is_empty()
                && geo_contains(&rings[0], lon, lat)
                && !rings[1..].iter().any(|hole| geo_contains(hole, lon, lat))
        }),
    }
}
