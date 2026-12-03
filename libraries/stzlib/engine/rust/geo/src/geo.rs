//! The first fourteen names of the geo group, ported from engine/src/geo.zig: distance, bearing, midpoint and
//! destination on a sphere of 6371 km, coordinate checks and unit conversions. Each is a function of doubles, the
//! same arithmetic in the same order.

use crate::zig::fmod_zig;
use std::f64::consts::PI;

const EARTH_RADIUS_KM: f64 = 6371.0;
const DEG_TO_RAD: f64 = PI / 180.0;
const RAD_TO_DEG: f64 = 180.0 / PI;

pub fn haversine(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let dlat = (lat2 - lat1) * DEG_TO_RAD;
    let dlon = (lon2 - lon1) * DEG_TO_RAD;
    let rlat1 = lat1 * DEG_TO_RAD;
    let rlat2 = lat2 * DEG_TO_RAD;
    let a = (dlat / 2.0).sin() * (dlat / 2.0).sin()
        + rlat1.cos() * rlat2.cos() * (dlon / 2.0).sin() * (dlon / 2.0).sin();
    let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());
    EARTH_RADIUS_KM * c
}

pub fn haversine_miles(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    haversine(lat1, lon1, lat2, lon2) * 0.621371
}

pub fn bearing(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let rlat1 = lat1 * DEG_TO_RAD;
    let rlat2 = lat2 * DEG_TO_RAD;
    let dlon = (lon2 - lon1) * DEG_TO_RAD;
    let y = dlon.sin() * rlat2.cos();
    let x = rlat1.cos() * rlat2.sin() - rlat1.sin() * rlat2.cos() * dlon.cos();
    let b = y.atan2(x) * RAD_TO_DEG;
    fmod_zig(b + 360.0, 360.0)
}

pub fn midpoint_lat(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let rlat1 = lat1 * DEG_TO_RAD;
    let rlat2 = lat2 * DEG_TO_RAD;
    let dlon = (lon2 - lon1) * DEG_TO_RAD;
    let bx = rlat2.cos() * dlon.cos();
    let by = rlat2.cos() * dlon.sin();
    (rlat1.sin() + rlat2.sin()).atan2(((rlat1.cos() + bx) * (rlat1.cos() + bx) + by * by).sqrt()) * RAD_TO_DEG
}

pub fn midpoint_lon(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let rlat2 = lat2 * DEG_TO_RAD;
    let rlon1 = lon1 * DEG_TO_RAD;
    let dlon = (lon2 - lon1) * DEG_TO_RAD;
    let bx = rlat2.cos() * dlon.cos();
    let by = rlat2.cos() * dlon.sin();
    (rlon1 + by.atan2((lat1 * DEG_TO_RAD).cos() + bx)) * RAD_TO_DEG
}

pub fn destination_lat(lat: f64, _lon: f64, bearing_deg: f64, distance_km: f64) -> f64 {
    let rlat = lat * DEG_TO_RAD;
    let rbearing = bearing_deg * DEG_TO_RAD;
    let d = distance_km / EARTH_RADIUS_KM;
    (rlat.sin() * d.cos() + rlat.cos() * d.sin() * rbearing.cos()).asin() * RAD_TO_DEG
}

pub fn destination_lon(lat: f64, lon: f64, bearing_deg: f64, distance_km: f64) -> f64 {
    let rlat = lat * DEG_TO_RAD;
    let rlon = lon * DEG_TO_RAD;
    let rbearing = bearing_deg * DEG_TO_RAD;
    let d = distance_km / EARTH_RADIUS_KM;
    let dest_lat = (rlat.sin() * d.cos() + rlat.cos() * d.sin() * rbearing.cos()).asin();
    (rlon + (rbearing.sin() * d.sin() * rlat.cos()).atan2(d.cos() - rlat.sin() * dest_lat.sin())) * RAD_TO_DEG
}

pub fn is_valid_lat(lat: f64) -> i32 {
    if (-90.0..=90.0).contains(&lat) { 1 } else { 0 }
}

pub fn is_valid_lon(lon: f64) -> i32 {
    if (-180.0..=180.0).contains(&lon) { 1 } else { 0 }
}

pub fn is_valid_coord(lat: f64, lon: f64) -> i32 {
    if is_valid_lat(lat) == 1 && is_valid_lon(lon) == 1 { 1 } else { 0 }
}

pub fn km_to_miles(km: f64) -> f64 {
    km * 0.621371
}

pub fn miles_to_km(miles: f64) -> f64 {
    miles / 0.621371
}

pub fn deg_to_rad(deg: f64) -> f64 {
    deg * DEG_TO_RAD
}

pub fn rad_to_deg(rad: f64) -> f64 {
    rad * RAD_TO_DEG
}
