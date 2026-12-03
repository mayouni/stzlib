//! Part D2 of GPU-SPLIT-01: the fragment stage -- a material spec transpiled into a COMPLETE WGSL render shader.
//!
//! Ported from `engine/src/gpu_wgsl.zig` at stzlib 9f08c4dec, lines 4760-5263 (GR4b). A material declares the colours,
//! scalars and textures it takes and a body of `let` statements and one `@out = ...`; a declared name is a BARE name,
//! an @name a fragment builtin (@normal @position @uv @lambert @color). The emitted shader binds the 3D contract the
//! render layer speaks (frame, instances, the material's own uniform, two bindings per texture), shades in LINEAR
//! light and encodes to sRGB once, at the return. Refusals go to D1's error slot (stzenginegpuwgslerror).
//!
//! The capacities that refuse by name are kept: a `let` of 4,096 bytes, 8,192 bytes of `let`s, an `@out` expression
//! of 4,096. The shader itself is answered whole: the Zig bridge writes it into 8,192 bytes and answers "" with
//! "material too large for the output buffer" past them.

use crate::wgsl::{self, Cursor, FUNC_WHITELIST, MAX_SCALARS, Res, fail, lower_into, msg, name_in, trim, trim_st, valid_ident};

const BUILTINS: [&[u8]; 5] = [b"normal", b"position", b"uv", b"lambert", b"color"];
pub const MAX_COLORS: usize = 6;
pub const MAX_TEXTURES: usize = 4;
pub const MAX_LOCALS: usize = 8;

fn is_swizzle(s: &[u8]) -> bool {
    !s.is_empty() && s.len() <= 4 && s.iter().all(|c| b"xyzwrgba".contains(c))
}

fn ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The names a material declares and the lets before the statement being read.
struct Names<'a> {
    colors: &'a [Vec<u8>],
    scalars: &'a [Vec<u8>],
    locals: &'a [Vec<u8>],
    textures: &'a [Vec<u8>],
}

/// Compile ONE material expression to WGSL, into `expr`.
fn compile_expr(rhs: &[u8], names: &Names, expr: &mut Cursor) -> Res<()> {
    let mut i: usize = 0;
    while i < rhs.len() {
        let ch = rhs[i];
        if ch == b'@' {
            let mut j = i + 1;
            while j < rhs.len() && ident(rhs[j]) {
                j += 1;
            }
            let nm = if j == i + 1 { None } else { lower_into(&rhs[i + 1..j]) };
            let Some(nm) = nm else {
                return fail(msg!("bad @name at '", &rhs[i..(i + 8).min(rhs.len())], "'"));
            };
            if nm == b"out" {
                return fail(msg!("'@out' cannot be read, only assigned"));
            }
            if !BUILTINS.contains(&nm.as_slice()) {
                return fail(msg!("'@", nm, "' is not a fragment builtin (@normal @position @uv @lambert @color)"));
            }
            expr.put(b"f_");
            expr.put(&nm);
            i = j;
            // an optional swizzle rides along: @normal.y
            if i < rhs.len() && rhs[i] == b'.' {
                let mut k = i + 1;
                while k < rhs.len() && rhs[k].is_ascii_alphabetic() {
                    k += 1;
                }
                let sw = &rhs[i + 1..k];
                if !is_swizzle(sw) {
                    return fail(msg!("'", sw, "' is not a swizzle (use x y z w or r g b a)"));
                }
                expr.putc(b'.');
                expr.put(sw);
                i = k;
            }
        } else if ch.is_ascii_alphabetic() || ch == b'_' {
            let mut j = i;
            while j < rhs.len() && ident(rhs[j]) {
                j += 1;
            }
            let Some(nm) = lower_into(&rhs[i..j]) else {
                return fail(msg!("name too long at '", &rhs[i..(i + 8).min(rhs.len())], "'"));
            };
            // sample(NAME, uv): its first argument names a declared texture, which expands into the texture and its
            // sampler
            if nm == b"sample" {
                let mut k = j;
                while k < rhs.len() && (rhs[k] == b' ' || rhs[k] == b'\t') {
                    k += 1;
                }
                if k >= rhs.len() || rhs[k] != b'(' {
                    return fail(msg!("sample needs '(': sample(name, @uv)"));
                }
                k += 1;
                while k < rhs.len() && (rhs[k] == b' ' || rhs[k] == b'\t') {
                    k += 1;
                }
                let mut e = k;
                while e < rhs.len() && ident(rhs[e]) {
                    e += 1;
                }
                let tnm = if e == k { None } else { lower_into(&rhs[k..e]) };
                let Some(tnm) = tnm else {
                    return fail(msg!("sample's first argument must NAME a declared texture"));
                };
                if name_in(names.textures, &tnm).is_none() {
                    return fail(msg!("'", tnm.clone(), "' is not a declared texture (say 'texture ", tnm, "')"));
                }
                let mut c2 = e;
                while c2 < rhs.len() && (rhs[c2] == b' ' || rhs[c2] == b'\t') {
                    c2 += 1;
                }
                if c2 >= rhs.len() || rhs[c2] != b',' {
                    return fail(msg!("sample takes a texture AND a coordinate: sample(", tnm, ", @uv)"));
                }
                expr.put(b"textureSample(t_");
                expr.put(&tnm);
                expr.put(b", sm_");
                expr.put(&tnm);
                expr.putc(b',');
                i = c2 + 1; // the rest of the call compiles as ordinary text
                continue;
            }
            if name_in(names.textures, &nm).is_some() {
                return fail(msg!("'", nm.clone(), "' is a texture -- read it with sample(", nm, ", @uv)"));
            }
            let mut swizzlable = false;
            if name_in(names.colors, &nm).is_some() {
                // lc_, not m.c_ -- the body works on LINEAR colour
                expr.put(b"lc_");
                expr.put(&nm);
                swizzlable = true;
            } else if name_in(names.scalars, &nm).is_some() {
                expr.put(b"m.s_");
                expr.put(&nm);
                if j < rhs.len() && rhs[j] == b'.' && j + 1 < rhs.len() && rhs[j + 1].is_ascii_alphabetic() {
                    return fail(msg!("'", nm, "' is a scalar -- it has no components to swizzle"));
                }
            } else if name_in(names.locals, &nm).is_some() {
                expr.put(b"v_");
                expr.put(&nm);
                swizzlable = true;
            } else {
                // vecN is spelled vecN<f32> in WGSL
                if nm == b"vec2" || nm == b"vec3" || nm == b"vec4" {
                    expr.put(&nm);
                    expr.put(b"<f32>");
                    i = j;
                    continue;
                }
                let Some(fname) = FUNC_WHITELIST.iter().find(|f| f.as_bytes().eq_ignore_ascii_case(&nm)) else {
                    return fail(msg!("unknown name '", nm, "' (not a declared colour or scalar, not a whitelisted function)"));
                };
                let mut k = j;
                while k < rhs.len() && (rhs[k] == b' ' || rhs[k] == b'\t') {
                    k += 1;
                }
                if k >= rhs.len() || rhs[k] != b'(' {
                    return fail(msg!("function '", nm, "' needs '('"));
                }
                expr.put(fname.as_bytes());
            }
            i = j;
            if swizzlable && i < rhs.len() && rhs[i] == b'.' {
                let mut k = i + 1;
                while k < rhs.len() && rhs[k].is_ascii_alphabetic() {
                    k += 1;
                }
                let sw = &rhs[i + 1..k];
                if !is_swizzle(sw) {
                    return fail(msg!("'", sw, "' is not a swizzle (use x y z w or r g b a)"));
                }
                expr.putc(b'.');
                expr.put(sw);
                i = k;
            }
        } else if ch.is_ascii_digit() || ch == b'.' {
            let mut j = i;
            while j < rhs.len() && (rhs[j].is_ascii_digit() || rhs[j] == b'.') {
                j += 1;
            }
            expr.put(&rhs[i..j]);
            i = j;
        } else if b"+-*/%(), \t".contains(&ch) {
            expr.putc(ch);
            i += 1;
        } else {
            return fail(msg!("character '", wgsl::Ch(ch), "' is not part of the material language"));
        }
    }
    Ok(())
}

/// A declared name, lower-cased and valid, or the refusal `what` names.
fn decl_name(nm: &[u8], what: &str) -> Res<Vec<u8>> {
    match lower_into(nm).filter(|l| valid_ident(l)) {
        Some(l) => Ok(l),
        None => fail(msg!("bad ", what, " name: '", nm, "'")),
    }
}

/// Transpile a material spec into a complete WGSL render shader, or refuse with the reason in the error slot.
pub fn fragment(text: &[u8]) -> Res<Vec<u8>> {
    wgsl::clear_error();
    let mut colors: Vec<Vec<u8>> = Vec::new();
    let mut scalars: Vec<Vec<u8>> = Vec::new();
    let mut textures: Vec<Vec<u8>> = Vec::new();
    let mut body: &[u8] = b"";
    for raw in text.split(|&c| c == b'\n') {
        let line = trim(raw, b" \t\r");
        if line.is_empty() {
            continue;
        }
        if line.starts_with(b"color ") {
            let l = decl_name(trim_st(&line[6..]), "colour")?;
            if colors.len() == MAX_COLORS {
                return fail(msg!("too many colours (max ", MAX_COLORS, ")"));
            }
            colors.push(l);
        } else if line.starts_with(b"scalar ") {
            let l = decl_name(trim_st(&line[7..]), "scalar")?;
            if scalars.len() == MAX_SCALARS {
                return fail(msg!("too many scalars (max ", MAX_SCALARS, ")"));
            }
            scalars.push(l);
        } else if line.starts_with(b"texture ") {
            let l = decl_name(trim_st(&line[8..]), "texture")?;
            if textures.len() == MAX_TEXTURES {
                return fail(msg!("too many textures (max ", MAX_TEXTURES, ")"));
            }
            if name_in(&colors, &l).is_some() || name_in(&scalars, &l).is_some() || name_in(&textures, &l).is_some() {
                return fail(msg!("'", l, "' is already a name in this material"));
            }
            textures.push(l);
        } else if line.starts_with(b"body ") {
            body = trim_st(&line[5..]);
        } else {
            return fail(msg!("unknown spec line: '", line, "'"));
        }
    }
    if body.is_empty() {
        return fail(msg!("no body (ForEachFragment missing)"));
    }
    let mut b = body;
    if b.len() >= 2 && b[0] == b'{' && b[b.len() - 1] == b'}' {
        b = trim_st(&b[1..b.len() - 1]);
    }
    if b.is_empty() {
        return fail(msg!("empty body"));
    }

    // MULTI-STATEMENT BODIES, separated by ';': each let is visible to every statement after it and to none before
    let mut locals: Vec<Vec<u8>> = Vec::new();
    let mut lets = Cursor::new(8192);
    let mut expr = Cursor::new(4096);
    let mut saw_out = false;
    for raw_st in b.split(|&c| c == b';') {
        let st = trim(raw_st, b" \t\r\n");
        if st.is_empty() {
            continue;
        }
        if saw_out {
            return fail(msg!("'@out' must be the LAST statement"));
        }
        if st.starts_with(b"let ") {
            let rest = trim_st(&st[4..]);
            let Some(eq2) = rest.iter().position(|&c| c == b'=') else {
                return fail(msg!("a let needs '=': 'let name = expression'"));
            };
            let lname = trim_st(&rest[..eq2]);
            let Some(lnm) = lower_into(lname).filter(|l| valid_ident(l)) else {
                return fail(msg!("bad let name: '", lname, "'"));
            };
            if locals.len() == MAX_LOCALS {
                return fail(msg!("too many lets (max ", MAX_LOCALS, ")"));
            }
            if name_in(&colors, &lnm).is_some()
                || name_in(&scalars, &lnm).is_some()
                || name_in(&textures, &lnm).is_some()
                || name_in(&locals, &lnm).is_some()
            {
                return fail(msg!("'", lnm, "' is already a name in this material"));
            }
            let lrhs = trim_st(&rest[eq2 + 1..]);
            if lrhs.is_empty() {
                return fail(msg!("let '", lnm, "' has no expression"));
            }
            let mut one = Cursor::new(4096);
            let names = Names { colors: &colors, scalars: &scalars, locals: &locals, textures: &textures };
            compile_expr(lrhs, &names, &mut one)?;
            if one.overflow {
                return fail(msg!("let '", lnm, "' is too long"));
            }
            lets.put(b"  let v_");
            lets.put(&lnm);
            lets.put(b" = ");
            lets.put(one.items());
            lets.put(b";\n");
            locals.push(lnm);
        } else if st[0] == b'@' {
            let Some(eq) = st.iter().position(|&c| c == b'=') else {
                return fail(msg!("body has no '='"));
            };
            let lhs = trim_st(&st[1..eq]);
            if !lower_into(lhs).is_some_and(|l| l == b"out") {
                return fail(msg!("a material assigns '@out', not '@", lhs, "'"));
            }
            let rhs = trim_st(&st[eq + 1..]);
            if rhs.is_empty() {
                return fail(msg!("empty expression"));
            }
            let names = Names { colors: &colors, scalars: &scalars, locals: &locals, textures: &textures };
            compile_expr(rhs, &names, &mut expr)?;
            saw_out = true;
        } else {
            return fail(msg!("a statement is 'let name = ...' or '@out = ...'"));
        }
    }
    if !saw_out {
        return fail(msg!("no '@out = ...' -- a material must produce a colour"));
    }
    if lets.overflow {
        return fail(msg!("too much material code"));
    }
    if expr.overflow {
        return fail(msg!("expression too long"));
    }

    // ---- a COMPLETE shader on the render layer's 3D contract, answered whole
    let mut w = Cursor::unbounded();
    w.put(b"struct Frame { viewProj : mat4x4<f32>, lightDir : vec4<f32>, lightColor : vec4<f32>, ambient : vec4<f32> }\n");
    w.put(b"struct Instance { model : mat4x4<f32>, normalMat : mat4x4<f32>, color : vec4<f32> }\n");
    w.put(b"struct M {");
    let mut first = true;
    for c in &colors {
        if !first {
            w.put(b",");
        }
        w.put(b" c_");
        w.put(c);
        w.put(b" : vec4<f32>");
        first = false;
    }
    for s in &scalars {
        if !first {
            w.put(b",");
        }
        w.put(b" s_");
        w.put(s);
        w.put(b" : f32");
        first = false;
    }
    if first {
        w.put(b" unused : f32"); // WGSL has no empty struct
    }
    w.put(b" }\n");
    w.put(b"@group(0) @binding(0) var<storage, read> frame : Frame;\n");
    w.put(b"@group(0) @binding(1) var<storage, read> instances : array<Instance>;\n");
    w.put(b"@group(0) @binding(2) var<storage, read> m : M;\n");
    // textures take group(0) bindings from 3 up, two apiece, in declaration order
    for (t, nm) in textures.iter().enumerate() {
        w.put(b"@group(0) @binding(");
        w.put((3 + 2 * t).to_string().as_bytes());
        w.put(b") var t_");
        w.put(nm);
        w.put(b" : texture_2d<f32>;\n@group(0) @binding(");
        w.put((4 + 2 * t).to_string().as_bytes());
        w.put(b") var sm_");
        w.put(nm);
        w.put(b" : sampler;\n");
    }
    // the sRGB transfer pair as the standard defines it
    w.put(b"fn stzToLinear3(c : vec3<f32>) -> vec3<f32> {\n");
    w.put(b"  let hi = pow((c + vec3<f32>(0.055)) / vec3<f32>(1.055), vec3<f32>(2.4));\n");
    w.put(b"  let lo = c / vec3<f32>(12.92);\n");
    w.put(b"  return select(hi, lo, c <= vec3<f32>(0.04045));\n}\n");
    w.put(b"fn stzToLinear4(c : vec4<f32>) -> vec4<f32> {\n");
    w.put(b"  return vec4<f32>(stzToLinear3(c.rgb), c.a);\n}\n");
    w.put(b"fn stzToSrgb3(c : vec3<f32>) -> vec3<f32> {\n");
    w.put(b"  let v = max(c, vec3<f32>(0.0));\n");
    w.put(b"  let hi = vec3<f32>(1.055) * pow(v, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);\n");
    w.put(b"  let lo = v * vec3<f32>(12.92);\n");
    w.put(b"  return select(hi, lo, v <= vec3<f32>(0.0031308));\n}\n");
    w.put(b"struct VSOut { @builtin(position) pos : vec4<f32>, @location(0) nrm : vec3<f32>, @location(1) col : vec4<f32>, @location(2) uv : vec2<f32>, @location(3) wpos : vec3<f32> }\n");
    w.put(b"@vertex\n");
    w.put(b"fn vmain(@location(0) position : vec3<f32>, @location(1) normal : vec3<f32>, @location(2) uv : vec2<f32>, @builtin(instance_index) ii : u32) -> VSOut {\n");
    w.put(b"  let inst = instances[ii];\n");
    w.put(b"  let world = inst.model * vec4<f32>(position, 1.0);\n");
    w.put(b"  var o : VSOut;\n");
    w.put(b"  o.pos = frame.viewProj * world;\n");
    w.put(b"  o.nrm = normalize((inst.normalMat * vec4<f32>(normal, 0.0)).xyz);\n");
    w.put(b"  o.col = inst.color;\n  o.uv = uv;\n  o.wpos = world.xyz;\n  return o;\n}\n");
    w.put(b"@fragment\n");
    w.put(b"fn fmain(in : VSOut) -> @location(0) vec4<f32> {\n");
    w.put(b"  let f_normal = normalize(in.nrm);\n");
    w.put(b"  let f_position = in.wpos;\n");
    w.put(b"  let f_uv = in.uv;\n");
    w.put(b"  let f_color = stzToLinear4(in.col);\n");
    w.put(b"  let f_lambert = max(dot(f_normal, -normalize(frame.lightDir.xyz)), 0.0);\n");
    // linearised copies of every declared colour: the body's arithmetic is meaningful on linear light only
    for c in &colors {
        w.put(b"  let lc_");
        w.put(c);
        w.put(b" = stzToLinear4(m.c_");
        w.put(c);
        w.put(b");\n");
    }
    // keep the material binding alive: a comparison always false for real data, which READS the struct
    w.put(b"  if (");
    if let Some(c) = colors.first() {
        w.put(b"m.c_");
        w.put(c);
        w.put(b".a");
    } else if let Some(s) = scalars.first() {
        w.put(b"m.s_");
        w.put(s);
    } else {
        w.put(b"m.unused");
    }
    w.put(b" < -1.0e30) { discard; }\n");
    // the same keep-alive for every declared texture
    for nm in &textures {
        w.put(b"  if (textureSample(t_");
        w.put(nm);
        w.put(b", sm_");
        w.put(nm);
        w.put(b", vec2<f32>(0.5, 0.5)).a < -1.0e30) { discard; }\n");
    }
    w.put(lets.items()); // the material's own let bindings, in order
    // encode on the way out; alpha is coverage, not light
    w.put(b"  let stz_out = ");
    w.put(expr.items());
    w.put(b";\n");
    w.put(b"  return vec4<f32>(stzToSrgb3(stz_out.rgb), stz_out.a);\n}\n");
    Ok(w.buf)
}

/// stzenginegpuwgslfragment(cSpec) -> the generated material shader, or "" with the reason in stzenginegpuwgslerror()
pub fn wgsl_fragment(spec: &[u8]) -> Vec<u8> {
    fragment(spec).unwrap_or_default()
}
