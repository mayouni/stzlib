//! The natives of the group written by hand. 34 of the 61 names answer a LIST, and five of them take lists, and
//! stz_seam answers and reads numbers, texts and handles only. Each reads its arguments through `stz_seam::call` like
//! a generated native -- the count is checked, a graph is a nullable handle, a refusal names the native, a panic is a
//! refusal -- and reads a list, or builds its answer, through the host's own list callbacks, the only way Haro lets an
//! engine see or make one (haro vm/src/native.zig, HostApi: list_len, list_tag, list_num, list_new, list_push_num,
//! list_push_str, list_push_list; a list argument is lent for the call, a pushed list passes its reference to its
//! parent, and the list placed in `out` passes its reference to the VM).
//!
//! A list argument holds numbers only, and each must fit what the Zig makes of it: a whole number from 0 to 2^32 - 1
//! where the Zig reads a u32 (it reads a negative number as 0 and cuts a fraction), a number a f32 holds where it reads
//! a f32. Anything else is refused, where the Zig read a text or a list item as 0. A Haro integer in a list reaches the
//! engine as the double nearest it (Haro's list_num).
//!
//! When the seam gains list types, these natives become declarations in seam.decl and this file goes.

use crate::graph::{self, Graph};
use crate::layout::{self, Layered};
use std::ffi::{c_int, c_void};
use stz_seam::{Answer, Args, HostApi, Refusal, RppList, RppVal, TAG_INT, TAG_LIST, TAG_NIL, TAG_NUM, TAG_STR, call, host};

/// One item of a list answer.
pub enum Item {
    Num(f64),
    Text(Vec<u8>),
    List(Vec<Item>),
}

fn kind(tag: u32) -> &'static str {
    match tag {
        TAG_NIL => "nothing",
        TAG_INT | TAG_NUM => "a number",
        TAG_STR => "a text",
        TAG_LIST => "a list",
        _ => "a value of another kind",
    }
}

/// The arguments of a call as Haro passes them, for reading a list.
///
/// # Safety
/// `args` and `argc` are as Haro passes them to a native: `argc` values at `args`, valid for the call.
unsafe fn raw<'a>(args: *const RppVal, argc: u32) -> &'a [RppVal] {
    let n = usize::try_from(argc).unwrap_or(0);
    if n == 0 || args.is_null() {
        return &[];
    }
    // SAFETY: as this function's contract says.
    unsafe { std::slice::from_raw_parts(args, n) }
}

// ---- list arguments ----------------------------------------------------------------------------------------------

/// The numbers of list argument `k` (1-based); refused when it is no list, or holds anything but numbers.
fn numbers(a: &Args, vals: &[RppVal], k: usize) -> Result<Vec<f64>, Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Err(a.refuse(format!("argument {k} is {} where a list of numbers is wanted", kind(v.tag))));
    }
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    let list = std::ptr::with_exposed_provenance_mut::<c_void>(addr);
    // SAFETY: list_len is Haro's; the list is lent for the call (native.zig: a list argument is BORROWED).
    let n = unsafe { (h.list_len)(list) };
    let mut out = Vec::with_capacity(usize::try_from(n).unwrap_or(0));
    for i in 1..=n {
        // SAFETY: as above; i is 1-based and inside the list, as list_len counts.
        let tag = unsafe { (h.list_tag)(list, i) };
        if tag != TAG_INT && tag != TAG_NUM {
            return Err(a.refuse(format!("argument {k}, item {i}, is {} where a number is wanted", kind(tag))));
        }
        // SAFETY: as above.
        out.push(unsafe { (h.list_num)(list, i) });
    }
    Ok(out)
}

/// List argument `k` as u32s: each item a whole number from 0 to 2^32 - 1.
fn whole_u32s(a: &Args, vals: &[RppVal], k: usize) -> Result<Vec<u32>, Refusal> {
    let mut out = Vec::new();
    for (i, f) in numbers(a, vals, k)?.into_iter().enumerate() {
        let item = i + 1;
        if f.is_finite() && f.fract() != 0.0 {
            return Err(a.refuse(format!("argument {k}, item {item}, is {f}, which is no whole number")));
        }
        let x = stz_seam::exact_u64(f).and_then(|x| u32::try_from(x).ok()).ok_or_else(|| {
            a.refuse(format!("argument {k}, item {item}, is {f}, outside the range of an unsigned 32-bit integer"))
        })?;
        out.push(x);
    }
    Ok(out)
}

/// A double as the f32 the Zig's `@floatCast` makes of it (the nearest f32); refused when it is not finite or a f32
/// cannot hold it.
fn to_f32(a: &Args, f: f64, what: &str) -> Result<f32, Refusal> {
    // @floatCast: rounded to the nearest f32
    let g = f as f32;
    if !f.is_finite() || !g.is_finite() {
        return Err(a.refuse(format!("{what} is {f}, outside the range of a 32-bit float")));
    }
    Ok(g)
}

/// List argument `k` as f32s.
fn f32s(a: &Args, vals: &[RppVal], k: usize) -> Result<Vec<f32>, Refusal> {
    let mut out = Vec::new();
    for (i, f) in numbers(a, vals, k)?.into_iter().enumerate() {
        out.push(to_f32(a, f, &format!("argument {k}, item {}", i + 1))?);
    }
    Ok(out)
}

/// A flag carried as a list: empty is false; otherwise its first item, a number, is true when it is not 0.
fn flag(a: &Args, vals: &[RppVal], k: usize) -> Result<bool, Refusal> {
    let v = k.checked_sub(1).and_then(|i| vals.get(i)).ok_or_else(|| a.refuse(format!("argument {k} is missing")))?;
    if v.tag != TAG_LIST {
        return Err(a.refuse(format!("argument {k} is {} where a list holding a flag is wanted", kind(v.tag))));
    }
    let h = host().ok_or_else(|| a.refuse(String::from("no host: rpp_init has not run")))?;
    let addr = usize::try_from(v.bits).map_err(|_| a.refuse(format!("argument {k} is a list this machine cannot address")))?;
    let list = std::ptr::with_exposed_provenance_mut::<c_void>(addr);
    // SAFETY: list_len is Haro's; the list is lent for the call.
    if unsafe { (h.list_len)(list) } == 0 {
        return Ok(false);
    }
    // SAFETY: as above; item 1 exists.
    let tag = unsafe { (h.list_tag)(list, 1) };
    if tag != TAG_INT && tag != TAG_NUM {
        return Err(a.refuse(format!("argument {k}, item 1, is {} where a number is wanted", kind(tag))));
    }
    // SAFETY: as above.
    Ok(unsafe { (h.list_num)(list, 1) } != 0.0)
}

// ---- list answers ------------------------------------------------------------------------------------------------

/// Pushes the items into `list`.
///
/// # Safety
/// `list` is a list the host made during this call.
unsafe fn push_items(h: &HostApi, list: RppList, items: &[Item]) {
    for item in items {
        match item {
            // SAFETY: list_push_num is Haro's, given a list it made.
            Item::Num(x) => unsafe { (h.list_push_num)(list, *x) },
            Item::Text(bytes) => {
                let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
                // SAFETY: list_push_str copies `len` bytes of the text, which this function holds for the call.
                unsafe { (h.list_push_str)(list, bytes.as_ptr(), len) };
            }
            Item::List(sub) => {
                // SAFETY: list_new is Haro's; the list holds one reference, which list_push_list moves to `list`.
                let inner = unsafe { (h.list_new)() };
                if inner.is_null() {
                    continue;
                }
                // SAFETY: inner is a list the host made during this call.
                unsafe { push_items(h, inner, sub) };
                // SAFETY: moves inner's reference into `list`; inner is not touched after.
                unsafe { (h.list_push_list)(list, inner) };
            }
        }
    }
}

/// Writes a list of these items into `out`, which holds a finished answer; leaves `out` as it is when the host cannot
/// make a list.
///
/// # Safety
/// `out` is the answer slot Haro passed to the native, and the call is still running.
unsafe fn answer_list(out: *mut RppVal, items: &[Item]) {
    let Some(h) = host() else {
        return;
    };
    // SAFETY: list_new is Haro's; the list holds one reference, which `out` passes to the VM.
    let list = unsafe { (h.list_new)() };
    if list.is_null() {
        return;
    }
    // SAFETY: list is a list the host made during this call.
    unsafe { push_items(h, list, items) };
    let Ok(bits) = u64::try_from(list.expose_provenance()) else {
        return;
    };
    // SAFETY: as this function's contract says.
    unsafe { *out = RppVal { bits, tag: TAG_LIST, len: 0 } };
}

/// Runs a native whose answer is a list: `body` reads the arguments (and lists, from the raw values) and answers the
/// items, or None to answer nothing (Haro reads it as an empty text), as the Zig bridge does when a list it needs is
/// empty.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn list_call(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    body: impl FnOnce(&Args, &[RppVal]) -> Result<Option<Vec<Item>>, Refusal>,
) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    let mut items: Option<Vec<Item>> = None;
    // SAFETY: as this function's contract says.
    let rc = unsafe {
        call(name, args, argc, out, |a| {
            items = body(a, vals)?;
            Ok(Answer::Nil)
        })
    };
    if rc == 0
        && let Some(v) = items
    {
        // SAFETY: `out` is this call's answer slot, as this function's contract says.
        unsafe { answer_list(out, &v) };
    }
    rc
}

fn names(v: Vec<Vec<u8>>) -> Vec<Item> {
    v.into_iter().map(Item::Text).collect()
}

fn groups(v: Vec<Vec<Vec<u8>>>) -> Vec<Item> {
    v.into_iter().map(|g| Item::List(names(g))).collect()
}

fn name_values(v: Vec<(Vec<u8>, f64)>) -> Vec<Item> {
    v.into_iter().map(|(name, x)| Item::List(vec![Item::Text(name), Item::Num(x)])).collect()
}

fn name_pairs(v: Vec<(Vec<u8>, Vec<u8>)>) -> Vec<Item> {
    v.into_iter().map(|(p, q)| Item::List(vec![Item::Text(p), Item::Text(q)])).collect()
}

fn nums<T: Copy + Into<f64>>(v: &[T]) -> Vec<Item> {
    v.iter().map(|&x| Item::Num(x.into())).collect()
}

/// One native answering a list: its name, the name it registers, and the body that reads the arguments.
macro_rules! list_native {
    ($(#[$doc:meta])* $f:ident, $name:literal, |$a:ident, $v:ident| $body:block) => {
        $(#[$doc])*
        ///
        /// # Safety
        /// `args`, `argc` and `out` are as Haro passes them to every native.
        pub unsafe extern "C" fn $f(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
            // SAFETY: as this function's contract says.
            unsafe { list_call($name, args, argc, out, |$a, $v| $body) }
        }
    };
}

// ---- the graph's lists -------------------------------------------------------------------------------------------

list_native!(
    /// neighbors(graph, id): the names of id's out-neighbours, in edge order.
    neighbors, "stzenginegraphneighbors", |a, _v| {
        a.expect(2)?;
        Ok(Some(names(graph::neighbors(a.nullable::<Graph>(1)?, a.bytes(2)?))))
    }
);

list_native!(
    /// shortestpath(graph, from, to): a fewest-hops path.
    shortest_path, "stzenginegraphshortestpath", |a, _v| {
        a.expect(3)?;
        Ok(Some(names(graph::shortest_path(a.nullable::<Graph>(1)?, a.bytes(2)?, a.bytes(3)?))))
    }
);

list_native!(
    /// bfs(graph, id): the breadth-first visit order.
    bfs, "stzenginegraphbfs", |a, _v| {
        a.expect(2)?;
        Ok(Some(names(graph::bfs(a.nullable::<Graph>(1)?, a.bytes(2)?))))
    }
);

list_native!(
    /// dfs(graph, id): the depth-first visit order.
    dfs, "stzenginegraphdfs", |a, _v| {
        a.expect(2)?;
        Ok(Some(names(graph::dfs(a.nullable::<Graph>(1)?, a.bytes(2)?))))
    }
);

list_native!(
    /// dijkstra(graph, from, to): a minimum-weight path.
    dijkstra, "stzenginegraphdijkstra", |a, _v| {
        a.expect(3)?;
        Ok(Some(names(graph::dijkstra(a.nullable::<Graph>(1)?, a.bytes(2)?, a.bytes(3)?))))
    }
);

list_native!(
    /// stronglyconnectedcomponents(graph): one list of names per component.
    strongly_connected_components, "stzenginegraphstronglyconnectedcomponents", |a, _v| {
        a.expect(1)?;
        Ok(Some(groups(graph::strongly_connected_components(a.nullable::<Graph>(1)?))))
    }
);

list_native!(
    /// mstedges(graph): [from, to, weight] for each edge of a minimum spanning tree.
    mst_edges, "stzenginegraphmstedges", |a, _v| {
        a.expect(1)?;
        let edges = graph::mst_edges(a.nullable::<Graph>(1)?);
        Ok(Some(
            edges.into_iter().map(|(p, q, w)| Item::List(vec![Item::Text(p), Item::Text(q), Item::Num(w)])).collect(),
        ))
    }
);

list_native!(
    /// articulationpoints(graph): the names, in node order.
    articulation_points, "stzenginegrapharticulationpoints", |a, _v| {
        a.expect(1)?;
        Ok(Some(names(graph::articulation_points(a.nullable::<Graph>(1)?))))
    }
);

list_native!(
    /// bridges(graph): [u, v] for each bridge edge, in the order found.
    bridges, "stzenginegraphbridges", |a, _v| {
        a.expect(1)?;
        Ok(Some(name_pairs(graph::bridges(a.nullable::<Graph>(1)?))))
    }
);

list_native!(
    /// mincostmaxflow(graph, source, sink): [flow, cost].
    min_cost_max_flow, "stzenginegraphmincostmaxflow", |a, _v| {
        a.expect(3)?;
        let (flow, cost) = graph::min_cost_max_flow(a.nullable::<Graph>(1)?, a.bytes(2)?, a.bytes(3)?);
        Ok(Some(vec![Item::Num(flow), Item::Num(cost)]))
    }
);

list_native!(
    /// communities(graph): one list of names per community.
    communities, "stzenginegraphcommunities", |a, _v| {
        a.expect(1)?;
        Ok(Some(groups(graph::communities(a.nullable::<Graph>(1)?))))
    }
);

list_native!(
    /// mincut(graph, source, sink): [u, v] for each cut edge.
    min_cut, "stzenginegraphmincut", |a, _v| {
        a.expect(3)?;
        Ok(Some(name_pairs(graph::min_cut(a.nullable::<Graph>(1)?, a.bytes(2)?, a.bytes(3)?))))
    }
);

list_native!(
    /// astar(graph, from, to, mode): the A* path.
    astar, "stzenginegraphastar", |a, _v| {
        a.expect(4)?;
        Ok(Some(names(graph::astar(a.nullable::<Graph>(1)?, a.bytes(2)?, a.bytes(3)?, a.i32(4)?))))
    }
);

list_native!(
    /// astarweighted(graph, from, to, mode): the A* path under the admissible-scaled heuristic.
    astar_weighted, "stzenginegraphastarweighted", |a, _v| {
        a.expect(4)?;
        Ok(Some(names(graph::astar_weighted(a.nullable::<Graph>(1)?, a.bytes(2)?, a.bytes(3)?, a.i32(4)?))))
    }
);

list_native!(
    /// astarplan(graph, from, to, mode): [route, explored].
    astar_plan, "stzenginegraphastarplan", |a, _v| {
        a.expect(4)?;
        let (route, explored) = graph::astar_plan(a.nullable::<Graph>(1)?, a.bytes(2)?, a.bytes(3)?, a.i32(4)?);
        Ok(Some(vec![Item::List(names(route)), Item::List(names(explored))]))
    }
);

list_native!(
    /// reachable(graph, id): every node id reaches, itself left out, in node order.
    reachable, "stzenginegraphreachable", |a, _v| {
        a.expect(2)?;
        Ok(Some(names(graph::reachable(a.nullable::<Graph>(1)?, a.bytes(2)?))))
    }
);

list_native!(
    /// topologicalsort(graph): Kahn's order; empty for an undirected graph or a cycle.
    topological_sort, "stzenginegraphtopologicalsort", |a, _v| {
        a.expect(1)?;
        Ok(Some(names(graph::topological_sort(a.nullable::<Graph>(1)?))))
    }
);

/// A per-node metric of the whole graph, as [name, value] pairs.
macro_rules! metric_native {
    ($f:ident, $name:literal, $g:path) => {
        list_native!(
            /// [name, value] for every node, in node order; empty for no graph, no node, or a refusal.
            $f, $name, |a, _v| {
                a.expect(1)?;
                Ok(Some(name_values($g(a.nullable::<Graph>(1)?))))
            }
        );
    };
}

metric_native!(closeness_all, "stzenginegraphclosenessall", graph::closeness_all);
metric_native!(betweenness_all, "stzenginegraphbetweennessall", graph::betweenness_all);
metric_native!(clustering_all, "stzenginegraphclusteringall", graph::clustering_all);
metric_native!(eccentricities_all, "stzenginegrapheccentricitiesall", graph::eccentricities_all);
metric_native!(core_numbers_all, "stzenginegraphcorenumbersall", graph::core_numbers_all);
metric_native!(pagerank_all, "stzenginegraphpagerankall", graph::pagerank_all);
metric_native!(impact_all, "stzenginegraphimpactall", graph::impact_all_of);
metric_native!(impact_all_naive, "stzenginegraphimpactallnaive", graph::impact_all_naive_of);
metric_native!(layers_all, "stzenginegraphlayersall", graph::layers_all_of);
metric_native!(degree_all, "stzenginegraphdegreeall", graph::degree_all_of);
metric_native!(in_degree_all, "stzenginegraphindegreeall", graph::in_degree_all_of);
metric_native!(out_degree_all, "stzenginegraphoutdegreeall", graph::out_degree_all_of);

// ---- the layout ----------------------------------------------------------------------------------------------------

list_native!(
    /// layoutforce(aOff, aSrc, aSeedXY, nIters, nK): the seed after the iterations, as [x1, y1, x2, y2, ...]. An empty
    /// list answers nothing, as the Zig does. The device serves it at or above its line (GS3, layout_gpu.rs).
    layout_force, "stzenginegraphlayoutforce", |a, vals| {
        a.expect(5)?;
        layout_force_with(a, vals, 0)
    }
);

list_native!(
    /// layoutforceon(aOff, aSrc, aSeed, nIters, nK, nMode): as layoutforce, with the route named: 0 as layoutforce,
    /// 1 the processor always (the same bytes on every machine), 2 the device whenever it can serve.
    layout_force_on, "stzenginegraphlayoutforceon", |a, vals| {
        a.expect(6)?;
        let mode = a.u32(6)?;
        layout_force_with(a, vals, mode)
    }
);

/// 1.0 when the last force layout ran on the device (graphforcelastroute)
static LAST_ROUTE: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);

/// graphforcelastroute() -> 1 when the last force layout ran on the device, 0 on the processor
pub fn last_route() -> f64 {
    *LAST_ROUTE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn layout_force_with(a: &Args, vals: &[RppVal], mode: u32) -> Result<Option<Vec<Item>>, Refusal> {
    let off = whole_u32s(a, vals, 1)?;
    let src = whole_u32s(a, vals, 2)?;
    let mut seed = f32s(a, vals, 3)?;
    let iters = a.u32(4)?;
    let k = to_f32(a, a.finite(5)?, "argument 5")?;
    if off.is_empty() || src.is_empty() || seed.is_empty() {
        return Ok(None);
    }
    let n = seed.len() / 2;
    let try_gpu = match mode {
        0 => crate::layout_gpu::wants(n),
        2 => true,
        _ => false,
    };
    let mut route = LAST_ROUTE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    *route = 0.0;
    if try_gpu && crate::layout_gpu::force(&off, &src, &mut seed, iters, k) {
        *route = 1.0;
    } else {
        let _ = layout::force(&off, &src, &mut seed, iters, k);
    }
    drop(route);
    Ok(Some(nums(&seed)))
}

list_native!(
    /// layoutsweep(aOff, aSrc, aLayer, aOrder, aStarts, nSweeps, aU, aV): the order after the sweeps. An empty list
    /// answers nothing, as the Zig does.
    layout_sweep, "stzenginegraphlayoutsweep", |a, vals| {
        a.expect(8)?;
        let off = whole_u32s(a, vals, 1)?;
        let src = whole_u32s(a, vals, 2)?;
        let layer = whole_u32s(a, vals, 3)?;
        let mut order = whole_u32s(a, vals, 4)?;
        let starts = whole_u32s(a, vals, 5)?;
        let nsweeps = a.u32(6)?;
        let eu = whole_u32s(a, vals, 7)?;
        let ev = whole_u32s(a, vals, 8)?;
        if [&off, &src, &layer, &order, &starts, &eu, &ev].iter().any(|l| l.is_empty()) {
            return Ok(None);
        }
        let _ = layout::sweep(&off, &src, &layer, &mut order, &starts, nsweeps, &eu, &ev);
        Ok(Some(nums(&order)))
    }
);

/// The six lists every coordinate pass reads; None when one is empty (the Zig answers nothing then).
struct Csr {
    in_off: Vec<u32>,
    in_src: Vec<u32>,
    out_off: Vec<u32>,
    out_dst: Vec<u32>,
    order: Vec<u32>,
    starts: Vec<u32>,
}

impl Csr {
    fn read(a: &Args, vals: &[RppVal]) -> Result<Option<Csr>, Refusal> {
        let c = Csr {
            in_off: whole_u32s(a, vals, 1)?,
            in_src: whole_u32s(a, vals, 2)?,
            out_off: whole_u32s(a, vals, 3)?,
            out_dst: whole_u32s(a, vals, 4)?,
            order: whole_u32s(a, vals, 5)?,
            starts: whole_u32s(a, vals, 6)?,
        };
        let lists = [&c.in_off, &c.in_src, &c.out_off, &c.out_dst, &c.order, &c.starts];
        Ok(if lists.iter().any(|l| l.is_empty()) { None } else { Some(c) })
    }

    fn layered(&self) -> Layered<'_> {
        Layered {
            in_off: &self.in_off,
            in_src: &self.in_src,
            out_off: &self.out_off,
            out_dst: &self.out_dst,
            order: &self.order,
            starts: &self.starts,
        }
    }
}

fn index(v: u32) -> usize {
    // u32 to usize widens on every target this engine is built for
    v as usize
}

list_native!(
    /// layoutcoords(aInOff, aInSrc, aOutOff, aOutDst, aOrder, aStarts, nSep, nIters [, aExtra [, aPins [, aPeers]]]):
    /// one x per node. The tenth argument, the pins the Zig no longer reads, is not read. A malformed CSR answers the
    /// even spread, as the Zig does.
    layout_coords, "stzenginegraphlayoutcoords", |a, vals| {
        let n = a.count();
        if !(8..=11).contains(&n) {
            return Err(a.refuse(format!("takes 8 to 11 arguments, and {n} were given")));
        }
        let csr = Csr::read(a, vals)?;
        let sep = a.finite(7)?;
        let iters = a.u32(8)?;
        let extra = if n >= 9 { numbers(a, vals, 9)? } else { Vec::new() };
        let peers = if n >= 11 { flag(a, vals, 11)? } else { false };
        let Some(c) = csr else { return Ok(None) };
        let (order, starts) = (&c.order, &c.starts);
        let mut x = vec![0.0f64; order.len()];
        if layout::coords(&c.layered(), sep, iters, &extra, peers, &mut x) != layout::OK {
            // the even spread the face used before the engine placed nodes
            for l in 0..starts.len().saturating_sub(1) {
                if index(starts[l + 1]) > order.len() || starts[l] > starts[l + 1] {
                    break;
                }
                let mut k = 0usize;
                while index(starts[l]) + k < index(starts[l + 1]) {
                    let v = index(order[index(starts[l]) + k]);
                    if v < x.len() {
                        // @floatFromInt of the position in the rank
                        x[v] = (k as f64) * sep;
                    }
                    k += 1;
                }
            }
        }
        Ok(Some(nums(&x)))
    }
);

list_native!(
    /// layoutsnapalign(aInOff, aInSrc, aOutOff, aOutDst, aOrder, aStarts, nSep, aExtra, aX [, aPeers]): aX after the
    /// alignment snap; unchanged when its length is not the order's. An empty list (aExtra aside) answers nothing.
    layout_snap_align, "stzenginegraphlayoutsnapalign", |a, vals| {
        let n = a.count();
        if !(9..=10).contains(&n) {
            return Err(a.refuse(format!("takes 9 or 10 arguments, and {n} were given")));
        }
        let csr = Csr::read(a, vals)?;
        let sep = a.finite(7)?;
        let extra = numbers(a, vals, 8)?;
        let mut x = numbers(a, vals, 9)?;
        let peers = if n >= 10 { flag(a, vals, 10)? } else { false };
        let Some(c) = csr else { return Ok(None) };
        if x.is_empty() {
            return Ok(None);
        }
        if x.len() == c.order.len() {
            layout::snap_align(&c.layered(), sep, &extra, peers, &mut x);
        }
        Ok(Some(nums(&x)))
    }
);

/// layoutcrossings(aU, aV, aLayer, aPos, aStarts): the number of edge crossings between adjacent layers; -1 when a
/// list is empty, as the Zig answers.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn layout_crossings(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    let vals = unsafe { raw(args, argc) };
    // SAFETY: as this function's contract says.
    unsafe {
        call("stzenginegraphlayoutcrossings", args, argc, out, |a| {
            a.expect(5)?;
            let eu = whole_u32s(a, vals, 1)?;
            let ev = whole_u32s(a, vals, 2)?;
            let layer = whole_u32s(a, vals, 3)?;
            let pos = whole_u32s(a, vals, 4)?;
            let starts = whole_u32s(a, vals, 5)?;
            if [&eu, &ev, &layer, &pos, &starts].iter().any(|l| l.is_empty()) {
                return Ok(Answer::Num(-1.0));
            }
            Ok(Answer::Num(layout::crossings(&eu, &ev, &layer, &pos, &starts)))
        })
    }
}
