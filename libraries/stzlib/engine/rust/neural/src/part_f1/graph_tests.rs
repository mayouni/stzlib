//! Part F1 run end to end on graph files written here, byte by byte, by a writer of the GGUF format of its own (not
//! the library's export): each program's output worked out by hand, every value a small integer whose f32 arithmetic is
//! exact; the sentences the Zig writes; the weights instruments and the remove-direction patch against the values an
//! independent reference computed (the guard's, neural_guard_f1.haro).

use super::ocr_graph::{self, GraphError};
use super::weights;
use crate::model_digest;
use std::path::PathBuf;

enum Kv {
    S(&'static str),
    U32(u32),
    A(Vec<&'static str>),
}

fn str_bytes(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&u64::try_from(s.len()).expect("small").to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn pad32(out: &mut Vec<u8>) {
    while out.len() % 32 != 0 {
        out.push(0);
    }
}

/// A GGUF v3 file: the keys, then each tensor [name, ne, ggml type, data] (data padded to 32, the last one too).
fn gguf(kv: &[(&str, Kv)], tensors: &[(&str, Vec<i64>, u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"GGUF".to_vec();
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&i64::try_from(tensors.len()).expect("small").to_le_bytes());
    out.extend_from_slice(&i64::try_from(kv.len()).expect("small").to_le_bytes());
    for (k, v) in kv {
        str_bytes(&mut out, k);
        match v {
            Kv::S(s) => {
                out.extend_from_slice(&8u32.to_le_bytes());
                str_bytes(&mut out, s);
            }
            Kv::U32(x) => {
                out.extend_from_slice(&4u32.to_le_bytes());
                out.extend_from_slice(&x.to_le_bytes());
            }
            Kv::A(items) => {
                out.extend_from_slice(&9u32.to_le_bytes());
                out.extend_from_slice(&8u32.to_le_bytes());
                out.extend_from_slice(&u64::try_from(items.len()).expect("small").to_le_bytes());
                for s in items {
                    str_bytes(&mut out, s);
                }
            }
        }
    }
    let mut off = 0usize;
    for (name, ne, ty, data) in tensors {
        str_bytes(&mut out, name);
        out.extend_from_slice(&u32::try_from(ne.len()).expect("small").to_le_bytes());
        for d in ne {
            out.extend_from_slice(&d.to_le_bytes());
        }
        out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(&u64::try_from(off).expect("small").to_le_bytes());
        off += data.len().div_ceil(32) * 32;
    }
    pad32(&mut out);
    for (_, _, _, data) in tensors {
        out.extend_from_slice(data);
        pad32(&mut out);
    }
    out
}

fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn work() -> PathBuf {
    let d = std::env::temp_dir().join(format!("stz_neural_f1_{}", std::process::id()));
    std::fs::create_dir_all(&d).expect("a temp folder");
    d
}

/// The file written, trusted in this process, and its path as bytes.
fn put(name: &str, bytes: &[u8]) -> Vec<u8> {
    let p = work().join(name);
    std::fs::write(&p, bytes).expect("written");
    let b = p.to_str().expect("UTF-8").as_bytes().to_vec();
    model_digest::trust_written(&b);
    b
}

fn graph(output: &'static str, program: Vec<&'static str>, extra: Vec<(&'static str, Kv)>, tensors: &[(&str, Vec<i64>, u32, Vec<u8>)]) -> Vec<u8> {
    let mut kv = vec![
        ("general.architecture", Kv::S("stz-ocr-graph")),
        ("stz.ocr.kind", Kv::S("probe")),
        ("stz.ocr.output", Kv::S(output)),
        ("stz.ocr.program", Kv::A(program)),
    ];
    kv.extend(extra);
    gguf(&kv, tensors)
}

/// A parity file: "STZT", the rank, four dims, the values.
fn stzt(rank: u32, dims: [i64; 4], v: &[f32]) -> Vec<u8> {
    let mut out = b"STZT".to_vec();
    out.extend_from_slice(&rank.to_le_bytes());
    for d in dims {
        out.extend_from_slice(&d.to_le_bytes());
    }
    out.extend_from_slice(&f32s(v));
    out
}

fn dummy() -> (&'static str, Vec<i64>, u32, Vec<u8>) {
    ("c9", vec![1], 0, f32s(&[0.0]))
}

/// The error text is one per process, as in the Zig: the tests that read it run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn run_of(file: &str, bytes: &[u8], dims: [i64; 4], input: &[f32]) -> Result<Vec<f32>, (GraphError, String)> {
    let p = put(file, bytes);
    let m = ocr_graph::load(&p).map_err(|e| (e, String::from_utf8_lossy(&ocr_graph::last_error()).into_owned()))?;
    ocr_graph::clear_error();
    ocr_graph::run(&m, input, dims, 2)
        .map(|o| o.data)
        .map_err(|e| (e, String::from_utf8_lossy(&ocr_graph::last_error()).into_owned()))
}

#[test]
fn hand_graphs_compute_exactly() {
    let _serial = crate::ocr_error::serial();
    let _one = serial();
    let g1 = graph(
        "b",
        vec!["a=add(x,c0;r=4)", "b=relu(a;r=4)"],
        vec![],
        &[("c0", vec![4], 0, f32s(&[1.0, 2.0, 3.0, 4.0]))],
    );
    assert_eq!(run_of("g1.gguf", &g1, [1, 1, 1, 4], &[-5.0, 0.0, 1.0, 2.0]), Ok(vec![0.0, 2.0, 4.0, 6.0]));
    let g2 = graph(
        "g",
        vec![
            "a=abs(x;r=4)",
            "b=sb(a;s=2;b=1;r=4)",
            "c=permute(b;p=0,1,3,2;r=4)",
            "d=concat(c,c;d=1;r=4)",
            "e=reshape(d;d=1,1,4,3;r=4)",
            "f=slice(e;d=1;o=1;n=2;r=4)",
            "g=pool(f;kind=max;k=2,2;s=1,1;r=4)",
        ],
        vec![],
        &[dummy()],
    );
    assert_eq!(run_of("g2.gguf", &g2, [1, 1, 2, 3], &[1.0, -2.0, 3.0, -4.0, 5.0, -6.0]), Ok(vec![11.0, 13.0]));
    let g3 = graph(
        "e",
        vec![
            "a=conv(x,c0;s=1,1;p=0,0;dw=0;r=4)",
            "b=pad(a;q=0,1,0,1,0,0,0,0;r=4)",
            "c=linear(b,c1;r=4)",
            "d=clamp(c;lo=1;hi=20;r=4)",
            "e=gap(d;r=4)",
        ],
        vec![("stz.ocr.output_rank", Kv::U32(2))],
        &[
            ("c0", vec![2, 2, 1, 1], 0, f32s(&[1.0, 0.0, 0.0, 1.0])),
            ("c1", vec![3, 2], 0, f32s(&[1.0, 1.0, 1.0, 1.0, 0.0, -1.0])),
        ],
    );
    let nine: Vec<f32> = (1..=9u8).map(f32::from).collect();
    assert_eq!(run_of("g3.gguf", &g3, [1, 1, 3, 3], &nine), Ok(vec![9.0]));
    let g4 = graph(
        "i",
        vec![
            "a=up(x;f=2;r=4)",
            "b=step2(a;a=0;o=1;r=4)",
            "c=step2(b;a=1;o=0;r=4)",
            "d=sqr(c;r=4)",
            "e=mul(d,c;r=4)",
            "f=sub(e,c;r=4)",
            "g=matmul(f,c;r=4)",
            "h=repeat(g;q=4,2,1,1;r=4)",
            "i=div(h,c0;r=4)",
        ],
        vec![],
        &[("c0", vec![4], 0, f32s(&[1.0, 2.0, 3.0, 6.0]))],
    );
    assert_eq!(
        run_of("g4.gguf", &g4, [1, 1, 2, 2], &[1.0, 2.0, 3.0, 4.0]),
        Ok(vec![18.0, 12.0, 6.0, 4.0, 204.0, 144.0, 68.0, 48.0])
    );
}

#[test]
fn parity_files_and_inputs_of_fixed_dims() {
    let _serial = crate::ocr_error::serial();
    let _one = serial();
    let g5 = graph(
        "y",
        vec!["y=add(x,x1;r=4)"],
        vec![("stz.graph.inputs", Kv::A(vec!["x:4:a:1,1,1,2", "x1:4:b:1,1,1,2"]))],
        &[dummy()],
    );
    let model = put("g5.gguf", &g5);
    let a = put("g5_a.bin", &stzt(4, [1, 1, 1, 2], &[1.0, 2.0]));
    let b = put("g5_b.bin", &stzt(4, [1, 1, 1, 2], &[3.0, 4.0]));
    let exp = put("g5_exp.bin", &stzt(4, [1, 1, 1, 2], &[4.0, 6.0]));
    let outp = work().join("g5_out.bin");
    let outb = outp.to_str().expect("UTF-8").as_bytes().to_vec();
    let both = [a.clone(), b";".to_vec(), b.clone()].concat();
    let r = ocr_graph::parity(&model, &both, &exp, &outb, 2).expect("ran");
    assert_eq!((r.n, r.max_abs, r.mean_abs, r.argmax_agree), (2, 0.0, 0.0, 1.0));
    // 16 + 36 = 52 = |a|^2 = |e|^2; cosine 52 / (sqrt 52 * sqrt 52), as the Zig divides
    assert_eq!(r.cosine.to_bits(), (52.0 / (52.0f64.sqrt() * 52.0f64.sqrt())).to_bits());
    assert_eq!(std::fs::read(&outp).expect("written"), stzt(4, [1, 1, 1, 2], &[4.0, 6.0]));
    assert_eq!(ocr_graph::parity(&model, &a, &exp, b"", 2).map(|r| r.n), Err(GraphError("InputSizeMismatch")));
    assert_eq!(ocr_graph::last_error(), b"the graph takes 2 inputs, 1 were given".to_vec());
    let three = put("g5_c.bin", &stzt(4, [1, 1, 1, 3], &[1.0, 2.0, 3.0]));
    let bad = [a.clone(), b";".to_vec(), three].concat();
    assert!(ocr_graph::parity(&model, &bad, &exp, b"", 2).is_err());
    assert_eq!(ocr_graph::last_error(), b"input x1 wants 2 values, 3 were given".to_vec());
    let short = put("g5_short.bin", &stzt(4, [1, 1, 1, 3], &[4.0, 6.0, 0.0]));
    assert_eq!(ocr_graph::parity(&model, &both, &short, b"", 2).map(|r| r.n), Err(GraphError("ShapeMismatch")));
    assert_eq!(ocr_graph::last_error(), b"the output has 2 values, the expected 3".to_vec());
    let junk = put("g5_junk.bin", b"abc");
    assert_eq!(ocr_graph::parity(&model, &both, &junk, b"", 2).map(|r| r.n), Err(GraphError("NotTensorFile")));
    assert_eq!(ocr_graph::last_error(), Vec::<u8>::new());
}

#[test]
fn the_sentences_of_a_refused_program() {
    let _serial = crate::ocr_error::serial();
    let _one = serial();
    let one = |prog: &'static str| graph("y", vec![prog], vec![], &[("c0", vec![3], 0, f32s(&[1.0, 2.0, 3.0]))]);
    let x4 = [1.0f32, 2.0, 3.0, 4.0];
    let cases: [(&str, &str); 8] = [
        ("y=frob(x;r=4)", "op frob is not one the runner knows"),
        ("y=add(x,q;r=4)", "program reads q before it is produced"),
        ("y=add(x,c0;r=4)", "graph: add: c0 does not broadcast to x"),
        ("y relu(x)", "line failed (BadLine): y relu(x)"),
        ("y=pool(x;kind=max;k=99999999999999999999,1;s=1,1;r=4)", "line failed (Overflow): y=pool(x;kind=max;k=99999999999999999999,1;s=1,1;r=4)"),
        ("y=pool(x;kind=max;k=0,1;s=1,1;r=4)", "graph: attribute k[0] = 0 is outside 1..65536"),
        ("y=reshape(x;d=2,1,1,1,2;r=4)", "a rank-5 reshape whose outer axis is 2, not 1: ggml has four dimensions"),
        ("y=relu(x;r=9)", "graph: rank 9"),
    ];
    for (k, (prog, want)) in cases.iter().enumerate() {
        let got = run_of(&format!("e{k}.gguf"), &one(prog), [1, 1, 1, 4], &x4);
        assert_eq!(got.map_err(|e| e.1), Err((*want).to_string()), "{prog}");
    }
    let lost = graph("zz", vec!["y=relu(x;r=4)"], vec![], &[dummy()]);
    assert_eq!(run_of("lost.gguf", &lost, [1, 1, 1, 4], &x4).map_err(|e| e.1), Err("the output zz was not produced".into()));
    let g1 = graph("y", vec!["y=relu(x;r=4)"], vec![], &[dummy()]);
    assert_eq!(run_of("dims.gguf", &g1, [1, 1, 1, 5], &x4).map_err(|e| e.0), Err(GraphError("InputSizeMismatch")));
    assert_eq!(run_of("zero.gguf", &g1, [1, 1, 0, 4], &x4).map_err(|e| e.0), Err(GraphError("InputSizeMismatch")));
    let llama = gguf(&[("general.architecture", Kv::S("llama"))], &[dummy()]);
    let p = put("llama.gguf", &llama);
    assert_eq!(ocr_graph::info(&p).map(|i| i.ops), Err(GraphError("WrongArchitecture")));
    assert_eq!(ocr_graph::last_error(), b"the GGUF is a llama, not an stz-ocr-graph".to_vec());
    let none = gguf(&[("general.name", Kv::S("x"))], &[dummy()]);
    let p = put("none.gguf", &none);
    assert_eq!(ocr_graph::info(&p).map(|i| i.ops), Err(GraphError("MissingKey")));
    assert_eq!(ocr_graph::last_error(), Vec::<u8>::new());
    let absent = work().join("absent.gguf");
    let ab = absent.to_str().expect("UTF-8").as_bytes().to_vec();
    assert_eq!(ocr_graph::info(&ab).map(|i| i.ops), Err(GraphError("NotGguf")));
    assert_eq!(ocr_graph::last_error(), [&b"the file could not be read: "[..], &ab].concat());
    let p = put("abc.gguf", b"abc");
    assert_eq!(ocr_graph::info(&p).map(|i| i.ops), Err(GraphError("NotGguf")));
    assert_eq!(ocr_graph::last_error(), [&b"the file could not be read as GGUF: "[..], &p].concat());
    let ok = put("info.gguf", &one("y=relu(x;r=4)"));
    let i = ocr_graph::info(&ok).expect("a graph");
    assert_eq!((i.kind, i.ops, i.consts, i.params), (b"probe".to_vec(), 1, 1, 3));
}

#[test]
fn the_weights_instruments_and_the_patch() {
    let _serial = crate::ocr_error::serial();
    let _one = serial();
    let f16: Vec<u8> = vec![0x00, 0x3c, 0x00, 0xc0];
    let w1 = graph(
        "y",
        vec!["y=relu(x;r=4)"],
        vec![],
        &[
            ("c0", vec![3, 2], 0, f32s(&[3.0, 4.0, 0.0, 1.0, 0.0, 0.0])),
            ("c1", vec![4], 0, f32s(&[1.0, 2.0, 3.0, 4.0])),
            ("c2", vec![2], 1, f16),
        ],
    );
    let p = put("w1.gguf", &w1);
    assert_eq!(weights::names(&p), Ok(vec![b"c0".to_vec(), b"c1".to_vec(), b"c2".to_vec()]));
    let i = weights::info(&p, b"c0").expect("c0");
    assert_eq!((i.rank, i.ne, i.ty, i.n), (2, [3, 2, 1, 1], 0, 6));
    let i = weights::info(&p, b"c2").expect("c2");
    assert_eq!((i.rank, i.ne, i.ty, i.n), (1, [2, 1, 1, 1], 1, 2));
    assert_eq!(weights::slice(&p, b"c0", 4, 10), Ok(vec![0.0, 0.0]));
    assert_eq!(weights::slice(&p, b"c0", 6, 1), Err(GraphError("OutOfRange")));
    assert_eq!(weights::slice(&p, b"c2", 0, 1), Err(GraphError("NotF32")));
    assert_eq!(ocr_graph::last_error(), b"weights: c2 is not F32 (type 1)".to_vec());
    assert_eq!(weights::digest(&p, b"c0").as_deref(), Ok("a0e96c08341f356640877a644285906421bcbd8d59efa68203cc0698ba123449"));
    assert_eq!(weights::digest(&p, b"c2").as_deref(), Ok("0c82e2008d4b1c37a2604f1dee0db584daf39b6ab140aaa834d3eac1df0b9458"));
    assert_eq!(weights::digest(&p, b"nope"), Err(GraphError("NoSuchTensor")));
    assert_eq!(ocr_graph::last_error(), b"weights: no tensor named nope".to_vec());
    let out1 = work().join("w1_out1.gguf");
    let o1 = out1.to_str().expect("UTF-8").as_bytes().to_vec();
    let r = weights::remove_direction(&p, &o1, b"c0", 0, 2, &[1.0, 1.0, 0.0]).expect("patched");
    assert_eq!((r.changed, r.cols, r.wd_first, r.wd_abs_sum), (6, 2, 3.5, 4.0));
    assert_eq!(weights::slice(&o1, b"c0", 0, 6), Ok(vec![-0.5, 0.5, 0.0, 0.5, -0.5, 0.0]));
    assert_eq!(weights::digest(&o1, b"c0").as_deref(), Ok("720c4e5a325e46b4c1595e0f57f30ba1e6cc4441b20fc523ff90c85e444ec764"));
    assert_eq!(weights::digest(&o1, b"c1").as_deref(), Ok("ad73b9acd6e4a74b2f5bb5386658ce3bb146cd040a1867646ab3b973fb6632b1"));
    let out2 = work().join("w1_out2.gguf");
    let o2 = out2.to_str().expect("UTF-8").as_bytes().to_vec();
    let r = weights::remove_direction(&p, &o2, b"c0", 1, 1, &[0.5, 0.25, 0.0]).expect("patched");
    assert_eq!((r.changed, r.cols, r.wd_first.to_bits(), r.wd_abs_sum), (3, 1, 1.6f32.to_bits(), 1.6));
    assert_eq!(weights::digest(&o2, b"c0").as_deref(), Ok("17c81b5a0d3f78c1e6078397ad9407ce5591e42b6232aaa0f29987cffc19b248"));
    let refused = |dir: &[f32], c0: usize, n: usize, name: &[u8]| {
        ocr_graph::clear_error();
        let e = weights::remove_direction(&p, &o2, name, c0, n, dir).map(|r| r.cols);
        (e, String::from_utf8_lossy(&ocr_graph::last_error()).into_owned())
    };
    assert_eq!(
        refused(&[1.0, 1.0], 0, 1, b"c0"),
        (Err(GraphError("DirectionLength")), "weights: the direction has 2 values, the tensor's columns have 3".into())
    );
    assert_eq!(refused(&[1.0, 0.0, 0.0], 1, 2, b"c0"), (Err(GraphError("OutOfRange")), "weights: columns 1..3 are outside the tensor's 2".into()));
    assert_eq!(refused(&[0.0, 0.0, 0.0], 0, 1, b"c0"), (Err(GraphError("ZeroDirection")), String::new()));
    assert_eq!(refused(&[1.0, 0.0], 0, 1, b"c2"), (Err(GraphError("NotF32")), "weights: c2 is not F32".into()));
}

/// The PP-OCR graphs on this machine against onnxruntime's outputs, in the band the Ring parity guard held
/// (ocr_model_parity_narrated.ring): STZ_NEURAL_OCR_MODELS names the folder of ppocr_{cls,det,rec}.gguf and their
/// SHA256SUMS, STZ_NEURAL_OCR_PARITY the folder of the fixtures (base/test/ocr/_data/parity). Without them the test
/// says it skipped, by name.
#[test]
fn the_ppocr_graphs_agree_with_onnxruntime() {
    let _serial = crate::ocr_error::serial();
    let _one = serial();
    let (Some(models), Some(fixtures)) = (std::env::var_os("STZ_NEURAL_OCR_MODELS"), std::env::var_os("STZ_NEURAL_OCR_PARITY")) else {
        println!("SKIPPED the_ppocr_graphs_agree_with_onnxruntime: STZ_NEURAL_OCR_MODELS or STZ_NEURAL_OCR_PARITY is not set");
        return;
    };
    let at = |dir: &std::ffi::OsString, f: &str| PathBuf::from(dir).join(f).to_str().expect("UTF-8").as_bytes().to_vec();
    for (kind, n, ops) in [("cls", 2usize, 277usize), ("det", 49152, 281), ("rec", 299_360, 285)] {
        let model = at(&models, &format!("ppocr_{kind}.gguf"));
        let i = ocr_graph::info(&model).expect("the graph loads");
        assert_eq!((i.kind, i.ops), (kind.as_bytes().to_vec(), ops));
        let r = ocr_graph::parity(&model, &at(&fixtures, &format!("{kind}_in.bin")), &at(&fixtures, &format!("{kind}_exp.bin")), b"", 4)
            .unwrap_or_else(|e| panic!("{kind}: {e:?} {}", String::from_utf8_lossy(&ocr_graph::last_error())));
        println!("{kind}: n {} max|d| {} mean|d| {} cosine {} argmax {} ms {}", r.n, r.max_abs, r.mean_abs, r.cosine, r.argmax_agree, r.ms);
        assert_eq!(r.n, n);
        assert!(r.cosine > 0.9999, "{kind}: cosine {}", r.cosine);
        // (the vendored ggml builds a convolution's im2col in f16 since ee2663143, ggml.c line 4825: the detector is held
        // to the recogniser's band, the classifier's two saturated probabilities to the Ring guard's 1e-3)
        if kind == "rec" {
            assert_eq!(r.argmax_agree, 1.0);
        }
        let band = if kind == "cls" { 0.001 } else { 0.01 };
        assert!(r.max_abs < band, "{kind}: max |d| {}", r.max_abs);
    }
}
