//! The document: every object found, loaded on demand, ported from "The document" part of pdf.zig at stzlib
//! 9f08c4dec (`Doc`, `eq`, `numOf`).
//!
//! Differences from the Zig, in the group's report:
//! * the object streams are read in the order of their object numbers; the Zig reads them in its hash map's order
//!   (the same objects, unless two object streams hold the same number);
//! * a number of the file that no integer can hold (a /N, a /First, an offset, a predictor's /Columns) skips what it
//!   names; the Zig's conversion stops the host on it;
//! * loading follows at most MAX_LOAD_DEPTH objects inside one another (a /Length that is a reference, whose object
//!   holds another...); the Zig recurses until its stack runs out.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use super::filters;
use super::model::PdfError;
use super::num;
use super::syntax::{is_delim, is_ws, Bytes, Dict, Obj, Parser, Stream};

/// The deepest chain of objects loaded inside one another.
pub const MAX_LOAD_DEPTH: u32 = 64;

/// An object stream, decoded: its data, where its objects start, and each object's offset after that.
pub struct StmCache {
    pub data: Bytes,
    pub first: usize,
    pub offs: Vec<usize>,
}

pub struct Doc {
    pub s: Bytes,
    pub offsets: BTreeMap<u32, usize>,
    pub instm: BTreeMap<u32, (u32, u32)>,
    pub stms: HashMap<u32, StmCache>,
    pub cache: HashMap<u32, Obj>,
    pub loading: HashSet<u32>,
    pub encrypted: bool,
    pub tagged: bool,
    pub version: Vec<u8>,
    load_depth: u32,
}

pub fn eq(a: &[u8], b: &[u8]) -> bool {
    a == b
}

pub fn num_of(o: &Obj) -> Option<f64> {
    o.as_num()
}

impl Doc {
    /// Doc.init: the version from the header, every object found, and whether the file is encrypted.
    pub fn new(s: Bytes) -> Doc {
        let mut d = Doc {
            s: s.clone(),
            offsets: BTreeMap::new(),
            instm: BTreeMap::new(),
            stms: HashMap::new(),
            cache: HashMap::new(),
            loading: HashSet::new(),
            encrypted: false,
            tagged: false,
            version: Vec::new(),
            load_depth: 0,
        };
        if s.len() >= 8 && &s[0..5] == b"%PDF-" {
            let mut e: usize = 5;
            while e < s.len() && e < 12 && !is_ws(s[e]) {
                e += 1;
            }
            d.version = s[5..e].to_vec();
        }
        d.scan();
        d.encrypted = num::index_of(&s, b"/Encrypt").is_some();
        d
    }

    /// Every "N G obj" in the file; a later definition of the same number wins (incremental updates).
    fn scan(&mut self) {
        let s = self.s.clone();
        let mut i: usize = 0;
        while let Some(p) = num::index_of_pos(&s, i, b"obj") {
            i = p + 3;
            if p + 3 < s.len() && !is_ws(s[p + 3]) && !is_delim(s[p + 3]) {
                continue;
            }
            if p == 0 || !is_ws(s[p - 1]) {
                continue;
            }
            let mut k = p;
            while k > 0 && is_ws(s[k - 1]) {
                k -= 1;
            }
            let ge = k;
            while k > 0 && s[k - 1].is_ascii_digit() {
                k -= 1;
            }
            if k == ge {
                continue;
            }
            while k > 0 && is_ws(s[k - 1]) {
                k -= 1;
            }
            let ne = k;
            while k > 0 && s[k - 1].is_ascii_digit() {
                k -= 1;
            }
            if k == ne {
                continue;
            }
            if k > 0 && !is_ws(s[k - 1]) && !is_delim(s[k - 1]) {
                continue;
            }
            let Some(num) = std::str::from_utf8(&s[k..ne]).ok().and_then(|t| t.parse::<u32>().ok()) else { continue };
            self.offsets.insert(num, k);
        }
        // object streams
        let mut stm_nums: Vec<u32> = Vec::new();
        for (&n, &off) in &self.offsets {
            let win = &s[off..s.len().min(off + 600)];
            if num::index_of(win, b"/ObjStm").is_some() {
                stm_nums.push(n);
            }
        }
        for sn in stm_nums {
            let o = self.load(sn);
            let Obj::Stream(st) = o else { continue };
            let n_o = st.dict.get(b"N").unwrap_or(Obj::Nul);
            let Some(n) = num_of(&self.resolve(&n_o)) else { continue };
            let f_o = st.dict.get(b"First").unwrap_or(Obj::Nul);
            let Some(first) = num_of(&self.resolve(&f_o)) else { continue };
            let Ok(data) = self.decode(&st) else { continue };
            let data: Bytes = Rc::from(data);
            let mut offs: Vec<usize> = Vec::new();
            {
                let Some(n) = num::try_u32(n) else { continue };
                let mut p = Parser::new(data.clone(), 0, None);
                let mut idx: u32 = 0;
                while idx < n {
                    let Ok(on) = p.parse() else { break };
                    let Ok(oo) = p.parse() else { break };
                    let (Obj::Num(onv), Obj::Num(oov)) = (on, oo) else { break };
                    let (Some(onum), Some(off)) = (num::try_u32(onv), num::try_usize(oov)) else { break };
                    offs.push(off);
                    if !self.offsets.contains_key(&onum) {
                        self.instm.insert(onum, (sn, idx));
                    }
                    idx += 1;
                }
            }
            let Some(first) = num::try_usize(first) else { continue };
            self.stms.insert(sn, StmCache { data, first, offs });
        }
    }

    /// Object `num`, loaded once and kept; Nul for no such object, one being loaded, or a chain too deep.
    pub fn load(&mut self, num: u32) -> Obj {
        if let Some(o) = self.cache.get(&num) {
            return o.clone();
        }
        if self.loading.contains(&num) || self.load_depth >= MAX_LOAD_DEPTH {
            return Obj::Nul;
        }
        self.loading.insert(num);
        self.load_depth += 1;
        let mut result = Obj::Nul;
        if let Some(&off) = self.offsets.get(&num) {
            let s = self.s.clone();
            let mut p = Parser::new(s, off, Some(self));
            let _ = p.regular_range();
            p.skip_ws();
            let _ = p.regular_range();
            p.skip_ws();
            let kw = p.regular_range();
            if &p.s[kw] == b"obj" {
                result = p.parse().unwrap_or(Obj::Nul);
            }
        } else if let Some(&(sn, idx)) = self.instm.get(&num) {
            let found = self.stms.get(&sn).and_then(|sc| {
                let k = usize::try_from(idx).ok()?;
                let off = *sc.offs.get(k)?;
                let at = sc.first.checked_add(off)?;
                if at < sc.data.len() { Some((sc.data.clone(), at)) } else { None }
            });
            if let Some((data, at)) = found {
                let mut p = Parser::new(data, at, Some(self));
                result = p.parse().unwrap_or(Obj::Nul);
            }
        }
        self.load_depth -= 1;
        self.loading.remove(&num);
        self.cache.insert(num, result.clone());
        result
    }

    /// The object a reference names (through at most 32 references); Nul for one that still names another.
    pub fn resolve(&mut self, o: &Obj) -> Obj {
        let mut x = o.clone();
        let mut n = 0;
        while let Obj::Ref(r) = x {
            if n >= 32 {
                return Obj::Nul;
            }
            x = self.load(r.num);
            n += 1;
        }
        x
    }

    /// The dictionary of an object: a dictionary's own, a stream's.
    pub fn dict_of(&mut self, o: &Obj) -> Option<Rc<Dict>> {
        match self.resolve(o) {
            Obj::Dict(d) => Some(d),
            Obj::Stream(st) => Some(st.dict.clone()),
            _ => None,
        }
    }

    /// The value of key `k` of `dict`, resolved (Nul when the key is not there).
    pub fn get(&mut self, dict: &Dict, k: &[u8]) -> Obj {
        let v = dict.get(k).unwrap_or(Obj::Nul);
        self.resolve(&v)
    }

    /// The stream's bytes through its filters. An image filter (DCT, JPX, CCITT, JBIG2) is UnsupportedFilter.
    pub fn decode(&mut self, st: &Stream) -> Result<Vec<u8>, PdfError> {
        let mut data: Vec<u8> = st.raw().to_vec();
        let f = self.get(&st.dict, b"Filter");
        let parms = self.get(&st.dict, b"DecodeParms");
        let mut names: Vec<Bytes> = Vec::new();
        let mut pars: Vec<Option<Rc<Dict>>> = Vec::new();
        match &f {
            Obj::Name(nm) => {
                names.push(nm.clone());
                pars.push(self.dict_of(&parms));
            }
            Obj::Arr(arr) => {
                for (k, x) in arr.iter().enumerate() {
                    if names.len() >= 8 {
                        break;
                    }
                    let Obj::Name(nm) = self.resolve(x) else { continue };
                    names.push(nm);
                    let pd = match &parms {
                        Obj::Arr(pa) if k < pa.len() => {
                            let pk = pa[k].clone();
                            self.dict_of(&pk)
                        }
                        _ => None,
                    };
                    pars.push(pd);
                }
            }
            _ => {}
        }
        for (k, nm) in names.iter().enumerate() {
            let nm: &[u8] = nm;
            if eq(nm, b"FlateDecode") || eq(nm, b"Fl") {
                data = filters::flate(&data)?;
                data = self.predict(data, pars[k].as_deref())?;
            } else if eq(nm, b"ASCIIHexDecode") || eq(nm, b"AHx") {
                data = filters::ascii_hex(&data);
            } else if eq(nm, b"ASCII85Decode") || eq(nm, b"A85") {
                data = filters::ascii85(&data);
            } else if eq(nm, b"LZWDecode") || eq(nm, b"LZW") {
                let mut early = true;
                if let Some(pd) = pars[k].as_deref() {
                    if let Some(v) = num_of(&self.get(pd, b"EarlyChange")) {
                        early = v != 0.0;
                    }
                }
                data = filters::lzw(&data, early)?;
                data = self.predict(data, pars[k].as_deref())?;
            } else if eq(nm, b"RunLengthDecode") || eq(nm, b"RL") {
                data = filters::run_length(&data)?;
            } else {
                return Err(PdfError::UnsupportedFilter);
            }
        }
        Ok(data)
    }

    fn predict(&mut self, data: Vec<u8>, parms: Option<&Dict>) -> Result<Vec<u8>, PdfError> {
        let Some(pd) = parms else { return Ok(data) };
        let Some(pred) = num_of(&self.get(pd, b"Predictor")) else { return Ok(data) };
        if pred < 10.0 {
            return Ok(data);
        }
        let colors = num::try_usize(num_of(&self.get(pd, b"Colors")).unwrap_or(1.0)).ok_or(PdfError::TooLarge)?;
        let bpc = num::try_usize(num_of(&self.get(pd, b"BitsPerComponent")).unwrap_or(8.0)).ok_or(PdfError::TooLarge)?;
        let cols = num::try_usize(num_of(&self.get(pd, b"Columns")).unwrap_or(1.0)).ok_or(PdfError::TooLarge)?;
        filters::png_predict(&data, colors, bpc, cols)
    }

    /// The catalog: the trailer's /Root (latest first), else an XRef stream's /Root, else any /Type /Catalog.
    pub fn catalog(&mut self) -> Option<Rc<Dict>> {
        let s = self.s.clone();
        let mut i: usize = s.len();
        while i > 0 {
            let Some(p) = num::last_index_of(&s[..i], b"trailer") else { break };
            let parsed = {
                let mut ps = Parser::new(s.clone(), p + 7, Some(self));
                ps.parse()
            };
            if let Ok(Obj::Dict(o)) = parsed {
                if let Some(r) = o.get(b"Root") {
                    if let Some(c) = self.dict_of(&r) {
                        return Some(c);
                    }
                }
            }
            i = p;
        }
        let mut best: Option<Rc<Dict>> = None;
        let mut best_off: usize = 0;
        let entries: Vec<(u32, usize)> = self.offsets.iter().map(|(&k, &v)| (k, v)).collect();
        for (key, off) in entries {
            let win = &s[off..s.len().min(off + 1200)];
            let is_cat = num::index_of(win, b"/Catalog").is_some();
            let is_x = num::index_of(win, b"/XRef").is_some();
            if !is_cat && !is_x {
                continue;
            }
            let o = self.load(key);
            let Some(dd) = self.dict_of(&o) else { continue };
            let mut cand: Option<Rc<Dict>> = None;
            if is_x {
                if let Some(r) = dd.get(b"Root") {
                    cand = self.dict_of(&r);
                }
            }
            if cand.is_none() {
                let t = self.get(&dd, b"Type");
                if t.is_name(b"Catalog") {
                    cand = Some(dd.clone());
                }
            }
            if cand.is_some() && off >= best_off {
                best = cand;
                best_off = off;
            }
        }
        if best.is_none() {
            let keys: Vec<u32> = self.instm.keys().copied().collect();
            for key in keys {
                let o = self.load(key);
                let Some(dd) = self.dict_of(&o) else { continue };
                let t = self.get(&dd, b"Type");
                if t.is_name(b"Catalog") {
                    return Some(dd);
                }
            }
        }
        best
    }
}
