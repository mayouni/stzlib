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

// ---- a small file that opens into a very large picture (RADAR-READBOUND-01) ----

use crate::image::decode_for_tests as decode;

/// `n` zero bytes in the zlib format, 160 times smaller: one literal, then repeats of 258 from distance 1.
fn packed_zeros(n: usize) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let (mut acc, mut bits) = (0u32, 0u32);
    let mut put = |v: u32, len: u32, out: &mut Vec<u8>| {
        for i in 0..len {
            acc |= ((v >> i) & 1) << bits;
            bits += 1;
            if bits == 8 {
                out.push(u8::try_from(acc).unwrap());
                acc = 0;
                bits = 0;
            }
        }
    };
    put(0b011, 3, &mut out);
    put(0b0000_1100, 8, &mut out);
    let times = (n - 1) / 258;
    for _ in 0..times {
        put(0b1010_0011, 8, &mut out);
        put(0, 5, &mut out);
    }
    put(0, 7, &mut out);
    put(0, 7, &mut out);
    let made = u32::try_from((times * 258 + 1) % 65521).unwrap();
    out.extend_from_slice(&((made << 16) | 1).to_be_bytes());
    out
}

/// A PNG of w x h, 8-bit gray, whose data is `packed` (stb_image does not check the CRC).
fn png(w: u32, h: u32, packed: &[u8]) -> Vec<u8> {
    let mut f = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |t: &[u8], d: &[u8]| {
        f.extend_from_slice(&u32::try_from(d.len()).unwrap().to_be_bytes());
        f.extend_from_slice(t);
        f.extend_from_slice(d);
        f.extend_from_slice(&[0; 4]);
    };
    let mut head = Vec::new();
    head.extend_from_slice(&w.to_be_bytes());
    head.extend_from_slice(&h.to_be_bytes());
    head.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", packed);
    chunk(b"IEND", &[]);
    f
}

#[test]
fn a_picture_of_one_dot_does_not_open_into_400_mb() {
    assert_eq!(decode(&png(1, 1, &packed_zeros(600))).map(|p| p.3.len()), Ok(1));
    let small = png(1, 1, &packed_zeros(400 << 20));
    assert!(small.len() < 4 << 20);
    assert!(decode(&small).is_err());
}

#[test]
fn a_header_that_declares_too_many_dots_is_refused_at_once() {
    // a BMP of 54 bytes: stb_image fills what is missing with zeros
    let bmp = |w: i32, h: i32| {
        let mut f = b"BM".to_vec();
        for v in [54, 0, 54, 40, w, h, (24 << 16) | 1, 0, 0, 0, 0, 0, 0] {
            f.extend_from_slice(&i32::to_le_bytes(v));
        }
        f
    };
    assert_eq!(decode(&bmp(4, 4)).map(|p| p.3.len()), Ok(48));
    let t = std::time::Instant::now();
    assert!(decode(&bmp(15000, 14000)).is_err_and(|e| e.contains("too large")));
    assert!(decode(&png(20000, 20000, &packed_zeros(600))).is_err_and(|e| e.contains("too large")));
    assert!(t.elapsed().as_millis() < 200, "{:?}", t.elapsed());
}

#[test]
fn an_ordinary_picture_that_packs_well_is_read() {
    // 5000 x 4000 white: 1 + 5000 bytes a row
    assert_eq!(decode(&png(5000, 4000, &packed_zeros(5001 * 4000 + 300))).map(|p| p.3.len()), Ok(20_000_000));
}
