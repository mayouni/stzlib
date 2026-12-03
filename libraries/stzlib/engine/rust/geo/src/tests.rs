//! The Zig files' own test blocks, ported, and the guard's hand-computed values, run on the Rust functions directly
//! (no seam, no Haro): a port that drifts from the Zig shows here before the frozen guard runs.

use crate::geo;
use crate::geo_distortion as gdi;
use crate::geo_field::{self as gf, Grid, Kernel};
use crate::geo_furniture as gfu;
use crate::geo_geodesy::{self as gg, Ellipsoid};
use crate::geo_interp::{self as gi, Model, Variogram};
use crate::geo_process as gpr;
use crate::geo_projection::{self as gp, Kind, Pieces, Projection};
use crate::geo_stats::{self as gs, Window};
use crate::zig::{self, Prng};
use std::f64::consts::PI;

const DEG: f64 = PI / 180.0;
const EARTH_KM: f64 = 6371.0088;

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// the guard's Proj(k): fromKind's parallels and clip, scale 200 at (400, 300), as the bridge reads them
fn proj(k: usize) -> Projection {
    let kind = Kind::at(k).unwrap();
    let mut p = Projection::from_kind(kind);
    let (p0, p1, clip) = match k {
        7..=9 => (30.0, 30.0, 0.0),
        20 | 37 => (45.0, 0.0, 0.0),
        21 => (30.0, 0.0, 0.0),
        22 => (37.5, 0.0, 0.0),
        31 => (50.46, 0.0, 0.0),
        10 => (0.0, 0.0, 90.0),
        11 => (0.0, 0.0, 142.0),
        12 => (0.0, 0.0, 60.0),
        13 | 14 => (0.0, 0.0, 179.999),
        _ => (0.0, 0.0, 0.0),
    };
    p.par = [p0 * DEG, p1 * DEG];
    p.clip_angle = clip * DEG;
    p.scale = 200.0;
    p.tx = 400.0;
    p.ty = 300.0;
    p
}

#[test]
fn every_projection_inverts_its_own_forward() {
    for k in 0..44 {
        let p = proj(k);
        let q = gp::forward(&p, 12.5, 41.9).unwrap_or_else(|| panic!("kind {k} has no forward"));
        let b = gp::invert(&p, q[0], q[1]).unwrap_or_else(|| panic!("kind {k} has no inverse"));
        assert!(near(b[0], 12.5, 1e-6) && near(b[1], 41.9, 1e-6), "kind {k}: {b:?}");
    }
}

#[test]
fn forward_values_computed_by_hand() {
    let cases: [(usize, f64, f64); 12] = [
        (5, 432.69407821550465, 143.19412823092998),
        (15, 432.91356970759284, 138.47633588788713),
        (4, 434.74569825056227, 152.1919670599874),
        (34, 431.66483847176676, 153.61863664472338),
        (33, 434.7508077404499, 156.79704427318592),
        (10, 432.2197007431887, 166.43348890579068),
        (14, 435.5190206763881, 152.75618457656958),
        (6, 432.4767178558591, 153.74140868287517),
        (1, 443.63323129985827, 138.63590012937055),
        (26, 432.9214641703978, 136.29404183854894),
        (8, 433.1564364294521, 146.84784847693305),
        (37, 432.34841925767944, 308.32448548512326),
    ];
    for (k, x, y) in cases {
        let q = gp::forward(&proj(k), 12.5, 41.9).unwrap();
        assert!(near(q[0], x, 1e-9) && near(q[1], y, 1e-9), "kind {k}: {q:?}");
    }
}

#[test]
fn a_rotated_sphere_inverts_and_the_far_side_is_not_drawn() {
    let mut p = Projection::from_kind(Kind::Orthographic);
    p.rot = [-30.0 * DEG, -40.0 * DEG, 10.0 * DEG];
    let q = gp::forward(&p, 2.35, 48.85).unwrap();
    let b = gp::invert(&p, q[0], q[1]).unwrap();
    assert!(near(b[0], 2.35, 1e-6) && near(b[1], 48.85, 1e-6));
    let o = Projection::from_kind(Kind::Orthographic);
    assert!(gp::forward(&o, 170.0, 0.0).is_none());
    assert!(gp::forward(&o, 10.0, 0.0).is_some());
}

#[test]
fn rings_contain_what_is_inside() {
    let bx = [-10.0, -10.0, 10.0, -10.0, 10.0, 10.0, -10.0, 10.0];
    assert!(gp::ring_contains(&bx, 0.0, 0.0));
    assert!(!gp::ring_contains(&bx, 20.0, 0.0));
    assert!(!gp::ring_contains(&bx, 0.0, 20.0));
    let sq = [0.0, 0.0, 4.0, 0.0, 4.0, 4.0, 0.0, 4.0, 0.0, 0.0];
    assert!(!gp::ring_contains(&sq, 0.0, 6.0));
    assert!(!gp::ring_contains(&sq, 0.0, -2.0));
    assert!(!gp::ring_contains(&sq, 4.0, 6.0));
    assert!(!gp::ring_contains(&sq, 4.0, -2.0));
    assert!(gp::ring_contains(&sq, 2.0, 2.0));
    let tri = [0.0, 2.0, 4.0, 0.0, 4.0, 4.0, 0.0, 2.0];
    assert!(!gp::ring_contains(&tri, 0.0, 3.5));
    assert!(!gp::ring_contains(&tri, 0.0, 0.5));
    assert!(gp::ring_contains(&tri, 3.0, 2.0));
    let mut cap = Vec::new();
    for i in 0..48 {
        cap.push(-180.0 + 360.0 * zig::ff(i) / 48.0);
        cap.push(-60.0);
    }
    assert!(gp::ring_contains(&cap, 0.0, -85.0));
    assert!(!gp::ring_contains(&cap, 0.0, 85.0));
    assert!(!gp::ring_contains(&cap, 0.0, 0.0));
}

#[test]
fn areas_on_the_unit_sphere() {
    assert!(near(gp::ring_area(&[0.0, 0.0, 90.0, 0.0, 0.0, 90.0, 0.0, 0.0]), PI / 2.0, 1e-12));
    assert!(near(gp::ring_area(&[0.0, 0.0, 10.0, 0.0, 0.0, 10.0]), 0.015308233537242411, 1e-15));
}

#[test]
fn equal_area_and_conformal_claims_hold() {
    for k in 0..44 {
        let p = proj(k);
        let kind = Kind::at(k).unwrap();
        for (lon, lat) in [(20.0, 30.0), (-100.0, -50.0)] {
            if kind.is_equal_area() {
                let d = gdi::distortion_at(&p, lon, lat);
                assert!(d.ok && near(d.areal, 1.0, 1e-6), "kind {k} at ({lon}, {lat}): {}", d.areal);
            }
        }
        for (lon, lat) in [(20.0, 30.0), (-40.0, -50.0)] {
            if kind.is_conformal() {
                let d = gdi::distortion_at(&p, lon, lat);
                assert!(d.ok && d.angular.abs() < 1e-5, "kind {k} at ({lon}, {lat}): {}", d.angular);
            }
        }
    }
}

#[test]
fn polygon_with_a_hole_and_a_cut_outer_ring() {
    let mut p = Projection::from_kind(Kind::Equirectangular);
    p.scale = 150.0;
    let mut pc = Pieces::default();
    gp::project_polygon_filled(&p, &[vec![0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0], vec![4.0, 4.0, 6.0, 4.0, 6.0, 6.0, 4.0, 6.0]], &mut pc);
    assert_eq!(pc.lists().len(), 1);
    assert_eq!(gp::holes_dropped(), 0);
    let mut pc = Pieces::default();
    gp::project_polygon_filled(
        &p,
        &[vec![170.0, -10.0, -170.0, -10.0, -170.0, 10.0, 170.0, 10.0], vec![175.0, -1.0, 176.0, -1.0, 176.0, 1.0, 175.0, 1.0]],
        &mut pc,
    );
    assert_eq!(pc.lists().len(), 2);
    assert_eq!(gp::holes_dropped(), 1);
}

#[test]
fn hexbins_and_the_graticule() {
    let mut bins = Vec::new();
    gp::hexbin(&[0.0, 0.0, 0.1, 0.1, 6.0, 6.0], 1.0, &mut bins);
    assert_eq!(bins.len(), 2);
    assert_eq!((bins[0].cx, bins[0].cy, bins[0].n), (0.0, 0.0, 2));
    assert_eq!((bins[1].cx, bins[1].cy, bins[1].n), (5.196152422706632, 6.0, 1));
    let p = Projection::from_kind(Kind::Equirectangular);
    let mut pc = Pieces::default();
    gp::graticule(&p, 30.0, &mut pc);
    assert_eq!(pc.lists().len(), 18);
    let mut pc = Pieces::default();
    gp::graticule(&p, 10.0, &mut pc);
    assert_eq!(pc.lists().len(), 53);
    let mut q = p;
    assert!(gp::fit_sphere(&mut q, 0.0, 0.0, 960.0, 500.0, 0.0));
    assert!(near(q.scale, 152.7887502316365, 1e-9) && near(q.tx, 480.0, 1e-9) && near(q.ty, 250.0, 1e-9));
}

fn square_window() -> Window {
    Window { rings: vec![vec![0.0, 0.0, 4.0, 0.0, 4.0, 4.0, 0.0, 4.0, 0.0, 0.0]], bbox: [0.0, 0.0, 4.0, 4.0] }
}

#[test]
fn uniform_means_uniform_on_the_sphere() {
    let w = Window { rings: vec![vec![0.0, 60.0, 10.0, 60.0, 10.0, 80.0, 0.0, 80.0, 0.0, 60.0]], bbox: [0.0, 60.0, 10.0, 80.0] };
    let mut buf = Vec::new();
    let got = gs::sample_inside(&w, 40000, 7, &mut buf);
    assert_eq!(got, 40000);
    let upper = (0..got).filter(|&i| buf[i * 2 + 1] > 70.0).count();
    let share = zig::ff(upper) / 40000.0;
    assert!(share > 0.37 && share < 0.39, "{share}");
}

#[test]
fn random_clustered_and_dispersed_read_as_such() {
    let w = square_window();
    let ring = &w.rings[0];
    let area = gp::ring_area(ring) * EARTH_KM * EARTH_KM;
    let perim = gs::ring_length_km(ring);
    let mut pts = Vec::new();
    let got = gs::sample_inside(&w, 600, 11, &mut pts);
    let mut nn = vec![0.0; got];
    gs::nearest_neighbour_km(&pts, &mut nn);
    let r = gs::clark_evans(&nn, area, perim);
    assert!(r.r > 0.9 && r.r < 1.1 && r.z.abs() < 3.0, "{} {}", r.r, r.z);
    let mut pts = Vec::new();
    let got = gs::matern_cluster(&w, 12, 50, 20.0, 11, 600, &mut pts);
    let mut nn = vec![0.0; got];
    gs::nearest_neighbour_km(&pts, &mut nn);
    let c = gs::clark_evans(&nn, area, perim);
    assert!(c.r < 0.6 && c.z < -1.96, "{} {}", c.r, c.z);
    let mut pts = Vec::new();
    let got = gs::hard_core(&w, 600, 12.0, 11, &mut pts).unwrap();
    let mut nn = vec![0.0; got];
    gs::nearest_neighbour_km(&pts, &mut nn);
    let d = gs::clark_evans(&nn, area, perim);
    assert!(d.r > 1.2 && d.z > 1.96, "{} {}", d.r, d.z);
    assert!((perim / 1779.2 - 1.0).abs() < 0.01);
}

#[test]
fn k_g_f_and_the_envelope() {
    let w = square_window();
    let area = gp::ring_area(&w.rings[0]) * EARTH_KM * EARTH_KM;
    let mut pts = Vec::new();
    let got = gs::sample_inside(&w, 800, 3, &mut pts);
    let radii = [10.0, 20.0, 30.0, 40.0];
    let mut k = [0.0; 4];
    gs::ripley_k(&pts, area, &radii, &mut k);
    assert!((k[0] / (PI * 100.0) - 1.0).abs() < 0.15, "{}", k[0]);
    let mut env = [0.0; 12];
    gs::k_envelope(&w, got, area, &radii, 19, 99, &mut env).unwrap();
    for r in 0..4 {
        assert!(env[r * 3] <= env[r * 3 + 2] && env[r * 3 + 2] <= env[r * 3 + 1]);
    }
    let mut es = Vec::new();
    let m = gs::empty_space_km(&pts, &w, 500, 8, &mut es).unwrap();
    let radii = [1.0, 5.0, 10.0, 20.0, 50.0, 100.0, 1000.0];
    let mut f = [0.0; 7];
    gs::cdf_at(&es[..m], &radii, &mut f);
    assert!(f[6] == 1.0 && f[0] <= f[1]);
}

#[test]
fn centres_and_the_ellipse() {
    let line = [10.0, -2.0, 10.0, -1.0, 10.0, 0.0, 10.0, 1.0, 10.0, 2.0];
    let c = gs::mean_centre(&line);
    assert!(near(c[0], 10.0, 1e-9) && near(c[1], 0.0, 1e-9));
    let e = gs::ellipse(&line);
    assert!(e.bearing_deg.abs() < 1e-6 || (e.bearing_deg - 180.0).abs() < 1e-6);
    assert!(e.minor_km < 1e-6 && e.major_km > 200.0);
    let med = gs::spatial_median(&line);
    assert!(near(med[0], 10.0, 1e-6) && near(med[1], 0.0, 1e-6));
    let e = gs::ellipse(&[-1.0, 0.0, 1.0, 0.0, 0.0, -2.0, 0.0, 2.0]);
    assert!(near(e.sd_km, 175.81485907156582, 1e-9) && near(e.major_km, 222.3901604670658, 1e-9));
    assert!(near(e.minor_km, 111.1950802335329, 1e-9) && near(e.bearing_deg, 0.0, 1e-9));
}

#[test]
fn a_kernel_density_integrates_to_its_count() {
    let g = gf::grid_over([-2.0, -2.0, 2.0, 2.0], 8.0);
    for (bw, kind) in [(60.0, Kernel::Quartic), (40.0, Kernel::Gaussian)] {
        let mut vals = vec![0.0; g.count()];
        gf::kernel_density(&[0.0, 0.0], &g, bw, kind, None, false, &mut vals);
        let mut total = 0.0;
        for j in 0..g.ny {
            let a = g.cell_area_km2(j);
            for i in 0..g.nx {
                total += vals[j * g.nx + i] * a;
            }
        }
        assert!((total - 1.0).abs() < 0.02, "{total}");
    }
    let g = Grid { lon0: -0.2, lat0: -0.2, dlon: 0.1, dlat: 0.1, nx: 5, ny: 5 };
    let mut vals = vec![0.0; 25];
    gf::kernel_density(&[0.0, 0.0], &g, 10.0, Kernel::Quartic, None, false, &mut vals);
    assert_eq!(vals[12], 0.00954929658551372);
    assert_eq!(vals[7], vals[11]);
}

#[test]
fn a_contour_of_a_cone_is_a_circle() {
    let g = Grid { lon0: -50.0, lat0: -50.0, dlon: 1.0, dlat: 1.0, nx: 101, ny: 101 };
    let mut vals = vec![0.0; g.count()];
    for j in 0..g.ny {
        for i in 0..g.nx {
            let dx = zig::ff(i) - 50.0;
            let dy = zig::ff(j) - 50.0;
            vals[j * g.nx + i] = 100.0 - (dx * dx + dy * dy).sqrt();
        }
    }
    let mut pc = Pieces::default();
    gf::contour(&vals, &g, 60.0, &mut pc);
    assert_eq!(pc.starts.len(), 1);
    let n = pc.xy.len() / 2;
    assert!(n > 100);
    for k in 0..n {
        let r = (pc.xy[k * 2] * pc.xy[k * 2] + pc.xy[k * 2 + 1] * pc.xy[k * 2 + 1]).sqrt();
        assert!((r - 40.0).abs() < 0.6);
    }
    assert!(near(pc.xy[0], pc.xy[(n - 1) * 2], 1e-9) && near(pc.xy[1], pc.xy[(n - 1) * 2 + 1], 1e-9));
}

#[test]
fn esri_grids() {
    let t = b"ncols 3\nnrows 2\nxllcorner 10.0\nyllcorner 30.0\ncellsize 0.5\nNODATA_value -9999\n1 2 3\n4 -9999 6";
    let (g, v) = gf::read_ascii_grid(t).unwrap();
    assert!(g.nx == 3 && g.ny == 2 && near(g.lon0, 10.25, 1e-12) && near(g.lat0, 30.25, 1e-12));
    assert!(v[0] == 4.0 && v[1].is_nan() && v[2] == 6.0 && v[3] == 1.0 && v[5] == 3.0);
    let t = b"ncols 2\nnrows 2\nxllcorner 0\nyllcorner 0\ncellsize 1\nNODATA_value -9999\n1_000 0x1p-1\n+2 .5\n";
    let (_, v) = gf::read_ascii_grid(t).unwrap();
    assert_eq!(v, vec![2.0, 0.5, 1000.0, 0.5]);
    assert!(gf::read_ascii_grid(b"ncols 2\nnrows 2\nxllcorner 0\nyllcorner 0\ncellsize 1\n1 2\n3").is_none());
    assert!(gf::read_ascii_grid(b"ncols 2\nnrows 2\nxllcorner 0\nyllcorner 0\ncellsize 1\n1 2\n3 1e").is_none());
    assert_eq!(gf::class_of(10.0, &[0.0, 10.0, 20.0, 30.0]), 1);
    assert_eq!(gf::class_of(30.0, &[0.0, 10.0, 20.0, 30.0]), 3);
    assert_eq!(gf::class_of(31.0, &[0.0, 10.0, 20.0, 30.0]), 0);
}

#[test]
fn zig_number_forms() {
    assert_eq!(zig::parse_float(b"0x1p-1"), Some(0.5));
    assert_eq!(zig::parse_float(b"0x1.8p3"), Some(12.0));
    assert_eq!(zig::parse_float(b"-0x10p-10"), Some(-0.015625));
    assert_eq!(zig::parse_float(b"0_1_2_3.5"), Some(123.5));
    assert_eq!(zig::parse_float(b"1."), Some(1.0));
    assert_eq!(zig::parse_float(b".1e-1"), Some(0.01));
    assert!(zig::parse_float(b"nAn").unwrap().is_nan());
    assert_eq!(zig::parse_float(b"-INF"), Some(f64::NEG_INFINITY));
    for bad in [&b"."[..], b".e1", b"0.e", b"_1", b"1_", b"1__2", b"1e_5", b"0x", b"+", b"1abc", b" 1", b"in_f"] {
        assert_eq!(zig::parse_float(bad), None, "{:?}", std::str::from_utf8(bad));
    }
    // Zig keeps 13 hexadecimal digits past 16 (min_n_digit_int multiplies by ten whatever the base) and a sticky
    // bit: 0xffffffffffffffff reads as 0xfffffffffffff000, 2^64 - 4096, where a correct rounding gives 2^64
    assert_eq!(zig::parse_float(b"0xffffffffffffffff.0p0"), Some(18446744073709547520.0));
    assert_eq!(zig::parse_usize(b"+10"), Some(10));
    assert_eq!(zig::parse_usize(b"-0"), Some(0));
    assert_eq!(zig::parse_usize(b"-10"), None);
    assert_eq!(zig::parse_usize(b"1__0"), Some(10));
    assert_eq!(zig::parse_usize(b"_10"), None);
    assert_eq!(zig::pow(10.0, 3.0), 1000.0);
    assert_eq!(zig::pow(2.0, -2.0), 0.25);
    assert_eq!(zig::fmod_zig(-1e-20, 360.0), 0.0);
}

#[test]
fn interpolation() {
    let mut s = Vec::new();
    for j in 0..3 {
        for i in 0..3 {
            let lon = zig::ff(i) * 2.0;
            let lat = zig::ff(j) * 2.0;
            s.extend_from_slice(&[lon, lat, 10.0 + 5.0 * lon]);
        }
    }
    assert!(near(gi::idw_at(&s, 0.0, 0.0, 2.0), 10.0, 1e-9));
    assert!(near(gi::idw_at(&s, 4.0, 4.0, 2.0), 30.0, 1e-9));
    let v = Variogram { model: Model::Spherical, nugget: 0.0, sill: 50.0, range_km: 500.0, rss: 0.0 };
    let mut kr = gi::prepare(&s, v);
    for i in 0..9 {
        let r = kr.at(s[i * 3], s[i * 3 + 1]);
        assert!(near(r.estimate, s[i * 3 + 2], 1e-6) && r.variance < 1e-6);
    }
    let v = Variogram { model: Model::Spherical, nugget: 1.0, sill: 2.0, range_km: 100.0, rss: 0.0 };
    assert_eq!(v.gamma(50.0), 2.375);
    let bins: Vec<gi::Bin> = [(10.0, 0.799), (20.0, 1.092), (30.0, 1.373), (40.0, 1.636), (60.0, 2.084), (80.0, 2.388), (150.0, 2.5)]
        .iter()
        .map(|&(h, g)| gi::Bin { h_km: h, gamma: g, pairs: 10 })
        .collect();
    let f = gi::fit_variogram(&bins, Model::Spherical);
    assert!(near(f.range_km, 100.0, 1.0) && near(f.nugget, 0.5, 0.05) && near(f.sill, 2.0, 0.05), "{f:?}");
    assert_eq!(gi::fit_best(&bins).model, Model::Spherical);
    let ev = gi::empirical_variogram(&[0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 2.0, 0.0, 3.0], 2, 300.0);
    assert_eq!((ev[0].gamma, ev[0].pairs, ev[1].gamma, ev[1].pairs), (1.25, 2, 4.5, 1));
    let cv = gi::cross_validate(&[0.0, 0.0, 5.0, 1.0, 0.0, 5.0, 0.0, 1.0, 5.0, 1.0, 1.0, 5.0], Variogram { model: Model::Spherical, nugget: 0.0, sill: 1.0, range_km: 500.0, rss: 0.0 });
    assert!(cv[0].abs() < 1e-9 && cv[1].abs() < 1e-9);
}

#[test]
fn geodesy_against_references() {
    let w = gg::WGS84;
    assert!(near(gg::quarter_meridian(w), 10001965.729312723, 0.001));
    let j = gg::inverse(w, 40.6, -73.8, 51.6, -0.5);
    assert!(near(j.s12, 5551759.4003, 0.001) && near(j.azi1, 51.1988828456, 1e-7), "{} {}", j.s12, j.azi1);
    let d = gg::direct(w, 40.6, -73.8, j.azi1, j.s12);
    assert!(near(d.lat2, 51.6, 1e-8) && near(d.lon2, -0.5, 1e-8));
    assert!(near(gg::inverse(w, 0.0, 0.0, 1.0, 1.0).s12, 156899.5683, 0.001));
    assert!(near(gg::inverse(w, 0.0, 0.0, 90.0, 0.0).s12, 10001965.729312723, 0.001));
    assert!(near(gg::inverse(w, 0.0, 0.0, 0.0, 90.0).s12, 10018754.171394622, 1e-6));
    let s = Ellipsoid::sphere(6371008.8);
    let i = gg::inverse(s, 0.0, 0.0, 0.0, 90.0);
    assert!(near(i.s12, 10007557.221017962, 1e-6) && near(i.azi1, 90.0, 1e-9) && i.iterations == 0);
    let a = gg::polygon_area(s, &[0.0, 0.0, 10.0, 0.0, 0.0, 10.0]);
    assert!(near(a.area, 621357420128.1183, 1000.0) && near(a.perimeter, 3792424.3280021017, 1e-6), "{} {}", a.area, a.perimeter);
    assert!(near(gg::inverse_meridian_arc(w, gg::meridian_arc(w, 45.0)), 45.0, 1e-9));
    let r = gg::rhumb_direct(w, 0.0, 0.0, 0.0, 1_000_000.0);
    assert!(r[0] == 0.0 && near(gg::meridian_arc(w, r[1]), 1_000_000.0, 1e-6));
    let x = gg::to_ecef(w, 45.0, 45.0, 100.0);
    let b = gg::from_ecef(w, x[0], x[1], x[2]);
    assert!(near(b[0], 45.0, 1e-9) && near(b[1], 45.0, 1e-9) && near(b[2], 100.0, 1e-6));
    assert_eq!(gg::from_ecef(w, 6378137.0, 0.0, 0.0), [0.0, 0.0, 0.0]);
}

#[test]
fn seeded_draws_match_an_independent_reimplementation() {
    let mut x = Prng::init(0);
    let _ = x.float();
    for (lam, seed, want) in [(10.0, 7, 9), (3.5, 1, 2), (1000.0, 42, 1028), (0.5, 99, 0)] {
        let mut r = Prng::init(seed);
        assert_eq!(gpr::poisson_count(&mut r, lam), want);
    }
    let pts: Vec<f64> = (0..10).flat_map(|i| [zig::ff(i), 0.0]).collect();
    let mut out = Vec::new();
    gpr::thin(&pts, 0.5, 5, 10, &mut out);
    assert_eq!(out, vec![1.0, 0.0, 2.0, 0.0, 3.0, 0.0, 7.0, 0.0, 8.0, 0.0]);
}

#[test]
fn flow_and_furniture() {
    let g = Grid { lon0: 0.0, lat0: 0.0, dlon: 1.0, dlat: 1.0, nx: 11, ny: 11 };
    let u = vec![1.0; 121];
    let v = vec![0.0; 121];
    let mut out = Vec::new();
    gfu::streamline(&g, &u, &v, 1.0, 5.0, 0.5, 100, 100, &mut out);
    let want: Vec<f64> = (0..18).flat_map(|k| [1.0 + 0.5 * zig::ff(k), 5.0]).collect();
    assert_eq!(out, want);
    let mut pts = Vec::new();
    let mut ends = Vec::new();
    let n = gfu::even_streamlines(&g, &u, &v, 0.0, 0.0, 10.0, 10.0, 2.0, 0.5, 100, 10 * 100 * 2 + 64, 10, &mut pts, &mut ends);
    assert!(n >= 1 && ends.windows(2).all(|w| w[0] < w[1]) && pts.len() == ends[n - 1] * 2 && pts[1] == 5.0);
    assert_eq!(gfu::julian_day(2000, 1, 1, 12.0), 2451545.0);
    assert_eq!(gfu::julian_day(1999, 12, 31, 0.0), 2451543.5);
    assert_eq!(gfu::julian_day(2000, 2, 29, 6.0), 2451603.75);
    let sx = gfu::sun_at(2451545.0);
    assert!(near(sx.lat, -23.033428611270647, 1e-9) && near(sx.lon, 0.825221469785447, 1e-9));
    let mut p = Projection::from_kind(Kind::Equirectangular);
    p.scale = 150.0;
    let sb = gfu::scale_bar(&p, 100.0, 0.0, 0.0, 0.0, 0.0, 960.0, 500.0);
    assert!(sb.km == 5000.0 && near(sb.pixels, 117.58919571654049, 1e-6) && sb.variation >= 1.0);
    let z = gdi::utm_zone_of(-58.4, -34.6);
    assert!(z.zone == 21 && !z.north && z.central_meridian == -57.0 && z.band == b'H');
    assert_eq!(gdi::utm_zone_of(5.0, 60.0).zone, 32);
    assert_eq!(gdi::utm_zone_of(10.0, 78.0).zone, 33);
}

#[test]
fn the_scalar_names() {
    assert_eq!(geo::deg_to_rad(180.0), PI);
    assert_eq!(geo::rad_to_deg(PI), 180.0);
    assert!(near(geo::haversine(0.0, 0.0, 0.0, 90.0), 10007.543398010288, 1e-9));
    let km = geo::haversine(51.5074, -0.1278, 48.8566, 2.3522);
    assert!(km > 340.0 && km < 345.0);
    assert_eq!(geo::bearing(0.0, 0.0, 10.0, 0.0), 0.0);
    assert!(near(geo::destination_lat(0.0, 0.0, 0.0, 1000.0), 8.993216059187306, 1e-9));
    let _ = gpr::Kind::at(0);
    let _ = gf::stats(&[1.0]);
}
