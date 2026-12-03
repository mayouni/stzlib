//! Checks of the port against values computed by hand (cargo test; no Haro, no guard).

use crate::geom::zig_parse_f64;

#[test]
fn parse_float_reads_as_zig() {
    assert_eq!(zig_parse_f64(b"1.5"), Some(1.5));
    assert_eq!(zig_parse_f64(b"1_000"), Some(1000.0));
    assert_eq!(zig_parse_f64(b"_1"), None);
    assert_eq!(zig_parse_f64(b"0x1p3"), Some(8.0));
    assert_eq!(zig_parse_f64(b"0x1.8p1"), Some(3.0));
    assert_eq!(zig_parse_f64(b".5"), Some(0.5));
    assert_eq!(zig_parse_f64(b"5."), Some(5.0));
    assert_eq!(zig_parse_f64(b"."), None);
    assert_eq!(zig_parse_f64(b"1e"), None);
    assert_eq!(zig_parse_f64(b"-2.5e2"), Some(-250.0));
    assert_eq!(zig_parse_f64(b"inf"), Some(f64::INFINITY));
    assert_eq!(zig_parse_f64(b"-Infinity"), Some(f64::NEG_INFINITY));
    assert!(zig_parse_f64(b"nan").is_some_and(f64::is_nan));
    assert_eq!(zig_parse_f64(b"abc"), None);
    assert_eq!(zig_parse_f64(b""), None);
    assert_eq!(zig_parse_f64(b"+"), None);
}

#[test]
fn zig_d_writes_a_nan_with_its_sign() {
    use crate::image::zig_d;
    let inf = f64::INFINITY;
    // x86's default NaN, what inf - inf gives at run time: the sign bit set
    assert_eq!(zig_d(f64::from_bits(0xfff8_0000_0000_0000)), "-nan");
    assert_eq!(zig_d(f64::from_bits(0x7ff8_0000_0000_0000)), "nan");
    assert_eq!(zig_d(-1.5), "-1.5");
    assert_eq!(zig_d(150.0), "150");
    assert_eq!(zig_d(-inf), "-inf");
}

#[test]
fn compiler_rt_trig_at_known_points() {
    let a = 90.0 * std::f64::consts::PI / 180.0;
    assert_eq!(crate::zmath::cos(a), 6.123_233_995_736_766e-17);
    assert_eq!(crate::zmath::sin(a), 1.0);
    assert_eq!(crate::zmath::cos(0.0), 1.0);
    assert!(crate::zmath::sin(1e300).abs() <= 1.0);
    assert!(crate::zmath::cos(1e22).abs() <= 1.0);
    assert_eq!(crate::zmath::cosf(0.0), 1.0);
    assert_eq!(crate::zmath::sinf(0.0), 0.0);
}
