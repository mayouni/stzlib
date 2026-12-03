//! The graph group, ported from `engine/src/graph.zig` at stzlib 9f08c4dec, function for function: the same
//! traversals in the same order and the same arithmetic in the same order, so a graph the Zig handles gets the same
//! answer here, to the last bit of every double.
//!
//! A graph crosses as a handle in Haro's one table. The Zig functions take an optional pointer and answer a neutral
//! value for a null one, which is what the null handle 0 gives them; here the seam hands `None` for the null handle
//! and refuses a stale one (the Zig reads a stale handle as a null one). The Zig graph is changed through the pointer
//! the table holds; here the seam lends the graph for the call, so its state sits behind a Mutex.
//!
//! Where this file does not follow the Zig, each case is in the group's report:
//! * names are answered whole. The Zig bridge joins a list of names with newlines and splits it again, so a name
//!   holding a newline comes back as two names and a list of one empty name comes back empty; it copies every name
//!   it puts in a nested list through a 256-byte buffer, so a longer name comes back cut, and an `...Of` query never
//!   finds a node whose name is longer than 256 bytes; and A* writes its path into 8 KB (16 KB for the explored
//!   order) and cuts it there, half a name included.
//! * `dfs`: the Zig stack holds n entries and drops a push when it is full, which can leave a reachable node out of
//!   the visit order; here the stack grows.
//! * articulation points and bridges: the Zig recursion (one frame per node on a path) is a loop here, in the same
//!   order, so a long path cannot overflow the host's stack.
//! * min-cost max-flow: a residual cycle of negative cost makes the Zig's queue grow for ever; here the search is
//!   refused once it has relaxed more edges than a search with no such cycle can.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

type NodeId = u32;

/// The Zig's `std.math.maxInt(u32)`: "no node" in prev and label arrays.
const NONE_ID: u32 = u32::MAX;

/// Past this many nodes the impact metrics refuse (answer an empty list), as the Zig does: the bitset is n*n/8 bytes.
pub const MAX_REACH_NODES: usize = 20000;

#[derive(Clone, Copy)]
struct Edge {
    to: NodeId,
    weight: f64,
    cost: f64,
}

struct Node {
    id: Vec<u8>,
    edges: Vec<Edge>,
    x: f64,
    y: f64,
}

struct State {
    nodes: Vec<Node>,
    /// name -> index, so a lookup is not a scan; names are unique, so it finds what the Zig's first-match scan finds
    index: HashMap<Vec<u8>, NodeId>,
    directed: bool,
}

/// A graph, as `stzenginegraphcreate` makes it and the other names take it.
pub struct Graph {
    state: Mutex<State>,
}

impl Graph {
    fn lock(&self) -> MutexGuard<'_, State> {
        // every change completes before the lock is released or fails before it starts, so a poisoned lock holds a
        // whole graph and is taken back
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A node id as an index (u32 to usize widens on every target this engine is built for).
fn ix(v: u32) -> usize {
    v as usize
}

/// An index as a node id: the Zig's `@intCast`, which stops the host past u32; here a panic, refused at the seam.
fn node_id(i: usize) -> u32 {
    u32::try_from(i).expect("a node index past the largest u32")
}

impl State {
    fn n(&self) -> usize {
        self.nodes.len()
    }

    fn find(&self, id: &[u8]) -> Option<NodeId> {
        self.index.get(id).copied()
    }

    fn add_internal(&mut self, id: &[u8]) -> NodeId {
        if let Some(existing) = self.find(id) {
            return existing;
        }
        // the new index is checked before anything is kept
        let idx = node_id(self.nodes.len());
        self.nodes.push(Node { id: id.to_vec(), edges: Vec::new(), x: f64::NAN, y: f64::NAN });
        self.index.insert(id.to_vec(), idx);
        idx
    }

    fn has_edge(&self, from: NodeId, to: NodeId) -> bool {
        if ix(from) >= self.nodes.len() {
            return false;
        }
        self.nodes[ix(from)].edges.iter().any(|e| e.to == to)
    }

    fn edges(&self, v: NodeId) -> &[Edge] {
        &self.nodes[ix(v)].edges
    }

    fn name(&self, v: NodeId) -> Vec<u8> {
        self.nodes[ix(v)].id.clone()
    }

    fn names(&self, ids: &[NodeId]) -> Vec<Vec<u8>> {
        ids.iter().map(|&v| self.name(v)).collect()
    }
}

// ---- building ----------------------------------------------------------------------------------------------------

pub fn create(directed: i32) -> Graph {
    Graph { state: Mutex::new(State { nodes: Vec::new(), index: HashMap::new(), directed: directed != 0 }) }
}

/// The graph's memory is freed when the released object is dropped; the null or a stale handle releases nothing.
pub fn free(g: Option<Graph>) {
    drop(g);
}

/// The node's index, a new node added at the end; -1 for no graph.
pub fn add_node(g: Option<&Graph>, id: &[u8]) -> i32 {
    let Some(g) = g else { return -1 };
    let mut s = g.lock();
    let idx = match s.find(id) {
        Some(existing) => ix(existing),
        None => s.n(),
    };
    // the answer is known before the node is kept: an index past i32 is refused with nothing added
    let answer = i32::try_from(idx).expect("a node index past the largest i32");
    s.add_internal(id);
    answer
}

/// 1 once the edge is there (an edge already there is kept as it is); 0 for no graph. An undirected graph stores both
/// directions.
pub fn add_edge(g: Option<&Graph>, from: &[u8], to: &[u8], weight: f64) -> i32 {
    let Some(g) = g else { return 0 };
    let mut s = g.lock();
    let f = s.add_internal(from);
    let t = s.add_internal(to);
    if s.has_edge(f, t) {
        return 1;
    }
    s.nodes[ix(f)].edges.push(Edge { to: t, weight, cost: 0.0 });
    if !s.directed {
        s.nodes[ix(t)].edges.push(Edge { to: f, weight, cost: 0.0 });
    }
    1
}

pub fn set_coords(g: Option<&Graph>, id: &[u8], x: f64, y: f64) -> i32 {
    let Some(g) = g else { return 0 };
    let mut s = g.lock();
    let Some(v) = s.find(id) else { return 0 };
    s.nodes[ix(v)].x = x;
    s.nodes[ix(v)].y = y;
    1
}

/// Sets the cost of the first edge from -> to (that direction only); 1, or 0 when there is no such edge.
pub fn set_edge_cost(g: Option<&Graph>, from: &[u8], to: &[u8], c: f64) -> i32 {
    let Some(g) = g else { return 0 };
    let mut s = g.lock();
    let (Some(f), Some(t)) = (s.find(from), s.find(to)) else { return 0 };
    match s.nodes[ix(f)].edges.iter_mut().find(|e| e.to == t) {
        Some(e) => {
            e.cost = c;
            1
        }
        None => 0,
    }
}

/// Sets the weight of the first edge from -> to (that direction only); 1, or 0 when there is no such edge.
pub fn set_edge_weight(g: Option<&Graph>, from: &[u8], to: &[u8], w: f64) -> i32 {
    let Some(g) = g else { return 0 };
    let mut s = g.lock();
    let (Some(f), Some(t)) = (s.find(from), s.find(to)) else { return 0 };
    match s.nodes[ix(f)].edges.iter_mut().find(|e| e.to == t) {
        Some(e) => {
            e.weight = w;
            1
        }
        None => 0,
    }
}

// ---- reading, one node -------------------------------------------------------------------------------------------

pub fn neighbors(g: Option<&Graph>, id: &[u8]) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let Some(v) = s.find(id) else { return Vec::new() };
    s.edges(v).iter().map(|e| s.name(e.to)).collect()
}

pub fn out_degree(g: Option<&Graph>, id: &[u8]) -> usize {
    let Some(g) = g else { return 0 };
    let s = g.lock();
    let Some(v) = s.find(id) else { return 0 };
    s.edges(v).len()
}

pub fn in_degree(g: Option<&Graph>, id: &[u8]) -> usize {
    let Some(g) = g else { return 0 };
    let s = g.lock();
    let Some(v) = s.find(id) else { return 0 };
    s.nodes.iter().map(|node| node.edges.iter().filter(|e| e.to == v).count()).sum()
}

// ---- traversals --------------------------------------------------------------------------------------------------

/// A shortest path by hops (BFS), from first to last; one name when from = to; empty when there is none.
pub fn shortest_path(g: Option<&Graph>, from: &[u8], to: &[u8]) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let Some(f) = s.find(from) else { return Vec::new() };
    let Some(t) = s.find(to) else { return Vec::new() };
    if f == t {
        return vec![s.name(f)];
    }
    let n = s.n();
    let mut prev = vec![NONE_ID; n];
    let mut visited = vec![false; n];
    let mut queue = vec![0u32; n];
    let mut qhead = 0usize;
    let mut qtail = 0usize;
    queue[qtail] = f;
    qtail += 1;
    visited[ix(f)] = true;
    let mut found = false;
    while qhead < qtail {
        let cur = queue[qhead];
        qhead += 1;
        for e in s.edges(cur) {
            if !visited[ix(e.to)] {
                visited[ix(e.to)] = true;
                prev[ix(e.to)] = cur;
                if e.to == t {
                    found = true;
                    break;
                }
                if qtail < n {
                    queue[qtail] = e.to;
                    qtail += 1;
                }
            }
        }
        if found {
            break;
        }
    }
    if !found {
        return Vec::new();
    }
    let mut path: Vec<NodeId> = Vec::new();
    let mut cur = t;
    while cur != NONE_ID {
        path.push(cur);
        if cur == f {
            break;
        }
        cur = prev[ix(cur)];
    }
    path.reverse();
    s.names(&path)
}

pub fn path_exists(g: Option<&Graph>, from: &[u8], to: &[u8]) -> i32 {
    let Some(g) = g else { return 0 };
    let s = g.lock();
    let Some(f) = s.find(from) else { return 0 };
    let Some(t) = s.find(to) else { return 0 };
    if f == t {
        return 1;
    }
    i32::from(bfs_reach(&s, f, t))
}

fn bfs_reach(s: &State, from: NodeId, to: NodeId) -> bool {
    let n = s.n();
    let mut visited = vec![false; n];
    let mut queue = vec![0u32; n];
    let mut qh = 0usize;
    let mut qt = 0usize;
    queue[qt] = from;
    qt += 1;
    visited[ix(from)] = true;
    while qh < qt {
        let cur = queue[qh];
        qh += 1;
        for e in s.edges(cur) {
            if e.to == to {
                return true;
            }
            if !visited[ix(e.to)] {
                visited[ix(e.to)] = true;
                if qt < n {
                    queue[qt] = e.to;
                    qt += 1;
                }
            }
        }
    }
    false
}

/// Every node reachable from id, id itself left out, in node order.
pub fn reachable(g: Option<&Graph>, id: &[u8]) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let Some(start) = s.find(id) else { return Vec::new() };
    let n = s.n();
    let mut visited = vec![false; n];
    let mut stack: Vec<NodeId> = Vec::with_capacity(n);
    stack.push(start);
    visited[ix(start)] = true;
    while let Some(cur) = stack.pop() {
        for e in s.edges(cur) {
            if !visited[ix(e.to)] {
                visited[ix(e.to)] = true;
                stack.push(e.to);
            }
        }
    }
    (0..n).filter(|&i| visited[i] && i != ix(start)).map(|i| s.nodes[i].id.clone()).collect()
}

/// Breadth-first visit order from id.
pub fn bfs(g: Option<&Graph>, id: &[u8]) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let Some(start) = s.find(id) else { return Vec::new() };
    let n = s.n();
    let mut visited = vec![false; n];
    let mut order: Vec<NodeId> = Vec::with_capacity(n);
    let mut queue = vec![0u32; n];
    let mut qh = 0usize;
    let mut qt = 0usize;
    queue[qt] = start;
    qt += 1;
    visited[ix(start)] = true;
    while qh < qt {
        let cur = queue[qh];
        qh += 1;
        order.push(cur);
        for e in s.edges(cur) {
            if !visited[ix(e.to)] {
                visited[ix(e.to)] = true;
                if qt < n {
                    queue[qt] = e.to;
                    qt += 1;
                }
            }
        }
    }
    s.names(&order)
}

/// Depth-first visit order from id, the first edge explored first. The Zig's stack holds n entries and drops a
/// push when full (a reachable node can then be left out); this one grows.
pub fn dfs(g: Option<&Graph>, id: &[u8]) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let Some(start) = s.find(id) else { return Vec::new() };
    let n = s.n();
    let mut visited = vec![false; n];
    let mut order: Vec<NodeId> = Vec::with_capacity(n);
    let mut stack: Vec<NodeId> = vec![start];
    while let Some(cur) = stack.pop() {
        if visited[ix(cur)] {
            continue;
        }
        visited[ix(cur)] = true;
        order.push(cur);
        // neighbours pushed in reverse, so the first edge is explored first
        for e in s.edges(cur).iter().rev() {
            if !visited[ix(e.to)] {
                stack.push(e.to);
            }
        }
    }
    s.names(&order)
}

/// The number of components, following out-edges from each unlabelled node in node order.
pub fn connected_components(g: Option<&Graph>) -> u32 {
    let Some(g) = g else { return 0 };
    let s = g.lock();
    let n = s.n();
    if n == 0 {
        return 0;
    }
    let mut labels = vec![NONE_ID; n];
    let mut component: u32 = 0;
    let mut stack: Vec<NodeId> = Vec::with_capacity(n);
    for i in 0..n {
        if labels[i] != NONE_ID {
            continue;
        }
        stack.push(node_id(i));
        labels[i] = component;
        while let Some(cur) = stack.pop() {
            for e in s.edges(cur) {
                if labels[ix(e.to)] == NONE_ID {
                    labels[ix(e.to)] = component;
                    stack.push(e.to);
                }
            }
        }
        component += 1;
    }
    component
}

/// Kahn's order of a directed graph; empty for an undirected graph or one with a cycle.
pub fn topological_sort(g: Option<&Graph>) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let n = s.n();
    if n == 0 || !s.directed {
        return Vec::new();
    }
    let mut in_deg = vec![0u32; n];
    for node in &s.nodes {
        for e in &node.edges {
            in_deg[ix(e.to)] += 1;
        }
    }
    let mut queue: Vec<NodeId> = Vec::with_capacity(n);
    for (i, d) in in_deg.iter().enumerate() {
        if *d == 0 {
            queue.push(node_id(i));
        }
    }
    let mut result: Vec<NodeId> = Vec::with_capacity(n);
    let mut qh = 0usize;
    while qh < queue.len() {
        let cur = queue[qh];
        qh += 1;
        result.push(cur);
        for e in s.edges(cur) {
            in_deg[ix(e.to)] -= 1;
            if in_deg[ix(e.to)] == 0 {
                queue.push(e.to);
            }
        }
    }
    if result.len() == n { s.names(&result) } else { Vec::new() }
}

/// 1 when a directed graph has a cycle (a self-loop included); 0 otherwise, and 0 for an undirected graph.
pub fn has_cycle(g: Option<&Graph>) -> i32 {
    const WHITE: u8 = 0;
    const GRAY: u8 = 1;
    const BLACK: u8 = 2;
    let Some(g) = g else { return 0 };
    let s = g.lock();
    if !s.directed {
        return 0;
    }
    let n = s.n();
    if n == 0 {
        return 0;
    }
    let mut color = vec![WHITE; n];
    // (node, next edge to look at)
    let mut stack: Vec<(NodeId, usize)> = Vec::with_capacity(n);
    for start in 0..n {
        if color[start] != WHITE {
            continue;
        }
        stack.push((node_id(start), 0));
        color[start] = GRAY;
        while let Some(&(cur, ei)) = stack.last() {
            let edges = s.edges(cur);
            if ei < edges.len() {
                if let Some(top) = stack.last_mut() {
                    top.1 = ei + 1;
                }
                let next = edges[ei].to;
                if color[ix(next)] == GRAY {
                    return 1;
                }
                if color[ix(next)] == WHITE {
                    color[ix(next)] = GRAY;
                    stack.push((next, 0));
                }
            } else {
                color[ix(cur)] = BLACK;
                stack.pop();
            }
        }
    }
    0
}

// ---- weighted paths ----------------------------------------------------------------------------------------------

/// Dijkstra over the out-edges, the unvisited node of least distance taken first (the lowest index on a tie).
fn dijkstra_run(s: &State, from: NodeId) -> (Vec<f64>, Vec<u32>) {
    let n = s.n();
    let mut visited = vec![false; n];
    let mut prev = vec![NONE_ID; n];
    let mut dist = vec![f64::INFINITY; n];
    dist[ix(from)] = 0.0;
    for _done in 0..n {
        let mut u: Option<usize> = None;
        let mut best = f64::INFINITY;
        for i in 0..n {
            if !visited[i] && dist[i] < best {
                best = dist[i];
                u = Some(i);
            }
        }
        let Some(cur) = u else { break };
        visited[cur] = true;
        for e in &s.nodes[cur].edges {
            let nd = dist[cur] + e.weight;
            if nd < dist[ix(e.to)] {
                dist[ix(e.to)] = nd;
                prev[ix(e.to)] = node_id(cur);
            }
        }
    }
    (dist, prev)
}

/// The minimum-weight path from -> to; empty when there is none.
pub fn dijkstra(g: Option<&Graph>, from: &[u8], to: &[u8]) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let Some(f) = s.find(from) else { return Vec::new() };
    let Some(t) = s.find(to) else { return Vec::new() };
    let n = s.n();
    let (_dist, prev) = dijkstra_run(&s, f);
    if f != t && prev[ix(t)] == NONE_ID {
        return Vec::new();
    }
    let mut path: Vec<NodeId> = Vec::new();
    let mut cur = t;
    loop {
        path.push(cur);
        if cur == f {
            break;
        }
        cur = prev[ix(cur)];
        if path.len() >= n {
            break;
        }
    }
    path.reverse();
    s.names(&path)
}

/// The total minimum weight from -> to; -1 when unreachable, unknown, or no graph.
pub fn dijkstra_distance(g: Option<&Graph>, from: &[u8], to: &[u8]) -> f64 {
    let Some(g) = g else { return -1.0 };
    let s = g.lock();
    let Some(f) = s.find(from) else { return -1.0 };
    let Some(t) = s.find(to) else { return -1.0 };
    let (dist, _prev) = dijkstra_run(&s, f);
    if dist[ix(t)].is_infinite() {
        return -1.0;
    }
    dist[ix(t)]
}

// ---- structure ---------------------------------------------------------------------------------------------------

/// 1 when the nodes can be coloured with two colours along every edge, read in both directions.
pub fn is_bipartite(g: Option<&Graph>) -> i32 {
    let Some(g) = g else { return 0 };
    let s = g.lock();
    let n = s.n();
    if n == 0 {
        return 1;
    }
    let mut color = vec![-1i8; n];
    let mut queue = vec![0u32; n];
    for start in 0..n {
        if color[start] != -1 {
            continue;
        }
        color[start] = 0;
        let mut qh = 0usize;
        let mut qt = 0usize;
        queue[qt] = node_id(start);
        qt += 1;
        while qh < qt {
            let cur = queue[qh];
            qh += 1;
            for e in s.edges(cur) {
                if color[ix(e.to)] == -1 {
                    color[ix(e.to)] = 1 - color[ix(cur)];
                    if qt < n {
                        queue[qt] = e.to;
                        qt += 1;
                    }
                } else if color[ix(e.to)] == color[ix(cur)] {
                    return 0;
                }
            }
            for (ni, node) in s.nodes.iter().enumerate() {
                for e in &node.edges {
                    if e.to == cur {
                        let v = node_id(ni);
                        if color[ix(v)] == -1 {
                            color[ix(v)] = 1 - color[ix(cur)];
                            if qt < n {
                                queue[qt] = v;
                                qt += 1;
                            }
                        } else if color[ix(v)] == color[ix(cur)] {
                            return 0;
                        }
                    }
                }
            }
        }
    }
    1
}

/// Kosaraju: the number of strongly connected components and each node's component.
fn scc(s: &State) -> (u32, Vec<u32>) {
    let n = s.n();
    let mut visited = vec![false; n];
    // 1. finish order over the forward graph
    let mut order: Vec<NodeId> = Vec::with_capacity(n);
    let mut st: Vec<(NodeId, usize)> = Vec::with_capacity(n);
    for start in 0..n {
        if visited[start] {
            continue;
        }
        st.push((node_id(start), 0));
        visited[start] = true;
        while let Some(&(u, ci)) = st.last() {
            let edges = s.edges(u);
            if ci < edges.len() {
                let e = edges[ci];
                if let Some(top) = st.last_mut() {
                    top.1 = ci + 1;
                }
                if !visited[ix(e.to)] {
                    visited[ix(e.to)] = true;
                    st.push((e.to, 0));
                }
            } else {
                order.push(u);
                st.pop();
            }
        }
    }
    // 2. the reverse adjacency, as CSR
    let mut rstart = vec![0usize; n + 1];
    let mut total = 0usize;
    for node in &s.nodes {
        for e in &node.edges {
            rstart[ix(e.to) + 1] += 1;
            total += 1;
        }
    }
    for i in 0..n {
        rstart[i + 1] += rstart[i];
    }
    let mut radj = vec![0u32; total];
    let mut fillpos: Vec<usize> = rstart[..n].to_vec();
    for (u, node) in s.nodes.iter().enumerate() {
        for e in &node.edges {
            radj[fillpos[ix(e.to)]] = node_id(u);
            fillpos[ix(e.to)] += 1;
        }
    }
    // 3. components in reverse finish order, a DFS on the transpose
    let mut labels = vec![NONE_ID; n];
    let mut comp: u32 = 0;
    let mut stack: Vec<NodeId> = Vec::with_capacity(n);
    for &root in order.iter().rev() {
        if labels[ix(root)] != NONE_ID {
            continue;
        }
        stack.push(root);
        labels[ix(root)] = comp;
        while let Some(u) = stack.pop() {
            for &v in &radj[rstart[ix(u)]..rstart[ix(u) + 1]] {
                if labels[ix(v)] == NONE_ID {
                    labels[ix(v)] = comp;
                    stack.push(v);
                }
            }
        }
        comp += 1;
    }
    (comp, labels)
}

pub fn number_of_scc(g: Option<&Graph>) -> u32 {
    let Some(g) = g else { return 0 };
    let s = g.lock();
    if s.n() == 0 {
        return 0;
    }
    scc(&s).0
}

/// The components as lists of names: component k holds the nodes labelled k, in node order.
pub fn strongly_connected_components(g: Option<&Graph>) -> Vec<Vec<Vec<u8>>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let n = s.n();
    if n == 0 {
        return Vec::new();
    }
    let (nc, labels) = scc(&s);
    (0..nc).map(|comp| (0..n).filter(|&i| labels[i] == comp).map(|i| s.nodes[i].id.clone()).collect()).collect()
}

#[derive(Clone, Copy)]
struct KEdge {
    u: u32,
    v: u32,
    w: f64,
}

/// The edges Kruskal reads: each u < v pair once from u, and a directed v -> u with v > u as (u, v) too.
fn kruskal_edges(s: &State) -> Vec<KEdge> {
    let mut edges: Vec<KEdge> = Vec::new();
    for (u, node) in s.nodes.iter().enumerate() {
        let uu = node_id(u);
        for e in &node.edges {
            if uu < e.to {
                edges.push(KEdge { u: uu, v: e.to, w: e.weight });
            } else if s.directed && e.to < uu {
                edges.push(KEdge { u: e.to, v: uu, w: e.weight });
            }
        }
    }
    // the Zig's std.mem.sort is a stable sort on `a.w < b.w`; the weights are finite (the seam refuses NaN), so this
    // order is total and a stable sort here gives the same sequence
    edges.sort_by(|a, b| {
        if a.w < b.w {
            std::cmp::Ordering::Less
        } else if b.w < a.w {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    edges
}

fn uf_find(parent: &mut [u32], x: u32) -> u32 {
    let mut r = x;
    while parent[ix(r)] != r {
        r = parent[ix(r)];
    }
    let mut cur = x;
    while parent[ix(cur)] != r {
        let nxt = parent[ix(cur)];
        parent[ix(cur)] = r;
        cur = nxt;
    }
    r
}

/// Kruskal's selection: the chosen edges, up to n - 1.
fn kruskal(s: &State) -> Vec<KEdge> {
    let n = s.n();
    let edges = kruskal_edges(s);
    let mut parent: Vec<u32> = (0..n).map(node_id).collect();
    let mut chosen: Vec<KEdge> = Vec::new();
    for e in edges {
        let ru = uf_find(&mut parent, e.u);
        let rv = uf_find(&mut parent, e.v);
        if ru != rv {
            parent[ix(ru)] = rv;
            chosen.push(e);
            if chosen.len() == n - 1 {
                break;
            }
        }
    }
    chosen
}

/// The weight of a minimum spanning tree of the undirected view; -1 for an empty or disconnected graph.
pub fn mst_weight(g: Option<&Graph>) -> f64 {
    let Some(g) = g else { return -1.0 };
    let s = g.lock();
    let n = s.n();
    if n == 0 {
        return -1.0;
    }
    if n == 1 {
        return 0.0;
    }
    let chosen = kruskal(&s);
    let mut total = 0.0f64;
    for e in &chosen {
        total += e.w;
    }
    if chosen.len() != n - 1 {
        return -1.0;
    }
    total
}

/// The chosen edges as (name, name, weight), in the order Kruskal takes them; a partial forest when disconnected.
pub fn mst_edges(g: Option<&Graph>) -> Vec<(Vec<u8>, Vec<u8>, f64)> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    if s.n() < 2 {
        return Vec::new();
    }
    kruskal(&s).iter().map(|e| (s.name(e.u), s.name(e.v), e.w)).collect()
}

/// The undirected view, deduped: each unordered pair {u, v} (u != v) once in adj[u] and once in adj[v], as CSR.
fn build_undirected(s: &State) -> (Vec<usize>, Vec<u32>) {
    let n = s.n();
    let nn = u64::try_from(n).expect("a node count past u64");
    let mut seen: HashSet<u64> = HashSet::new();
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for (u, node) in s.nodes.iter().enumerate() {
        let uu = node_id(u);
        for e in &node.edges {
            let a = uu.min(e.to);
            let b = uu.max(e.to);
            if a == b {
                continue;
            }
            let key = u64::from(a) * nn + u64::from(b);
            if !seen.insert(key) {
                continue;
            }
            pairs.push((a, b));
        }
    }
    let mut start = vec![0usize; n + 1];
    for &(x, y) in &pairs {
        start[ix(x) + 1] += 1;
        start[ix(y) + 1] += 1;
    }
    for i in 0..n {
        start[i + 1] += start[i];
    }
    let mut adj = vec![0u32; pairs.len() * 2];
    let mut fillpos: Vec<usize> = start[..n].to_vec();
    for &(x, y) in &pairs {
        adj[fillpos[ix(x)]] = y;
        fillpos[ix(x)] += 1;
        adj[fillpos[ix(y)]] = x;
        fillpos[ix(y)] += 1;
    }
    (start, adj)
}

/// Tarjan's low-link over the undirected view: which nodes are articulation points, and the bridges (u, v) in the
/// order they are found. The Zig recurses; this loop keeps one frame per node on the current path, and does at each
/// step what the recursion does, in the same order.
fn tarjan(s: &State) -> (Vec<bool>, Vec<(u32, u32)>) {
    struct Frame {
        node: u32,
        parent: i64,
        k: usize,
        children: u32,
    }
    let n = s.n();
    let (start, adj) = build_undirected(s);
    let mut disc = vec![0u32; n];
    let mut low = vec![0u32; n];
    let mut is_ap = vec![false; n];
    let mut bridges: Vec<(u32, u32)> = Vec::new();
    let mut timer: u32 = 0;
    for s0 in 0..n {
        if disc[s0] != 0 {
            continue;
        }
        timer += 1;
        disc[s0] = timer;
        low[s0] = timer;
        let mut stack: Vec<Frame> = vec![Frame { node: node_id(s0), parent: -1, k: start[s0], children: 0 }];
        loop {
            let Some(top) = stack.last_mut() else { break };
            let node = ix(top.node);
            if top.k < start[node + 1] {
                let v = adj[top.k];
                top.k += 1;
                if disc[ix(v)] == 0 {
                    top.children += 1;
                    let parent = i64::from(top.node);
                    timer += 1;
                    disc[ix(v)] = timer;
                    low[ix(v)] = timer;
                    stack.push(Frame { node: v, parent, k: start[ix(v)], children: 0 });
                } else if i64::from(v) != top.parent && disc[ix(v)] < low[node] {
                    low[node] = disc[ix(v)];
                }
                continue;
            }
            // the frame is done: the root's own test, then what its caller does after the call returns
            let Some(done) = stack.pop() else { break };
            if done.parent == -1 && done.children > 1 {
                is_ap[ix(done.node)] = true;
            }
            if let Some(up) = stack.last() {
                let p = ix(up.node);
                let v = ix(done.node);
                if low[v] < low[p] {
                    low[p] = low[v];
                }
                if up.parent != -1 && low[v] >= disc[p] {
                    is_ap[p] = true;
                }
                if low[v] > disc[p] {
                    bridges.push((up.node, done.node));
                }
            }
        }
    }
    (is_ap, bridges)
}

pub fn articulation_points(g: Option<&Graph>) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    if s.n() == 0 {
        return Vec::new();
    }
    let (is_ap, _) = tarjan(&s);
    (0..s.n()).filter(|&i| is_ap[i]).map(|i| s.nodes[i].id.clone()).collect()
}

pub fn bridges(g: Option<&Graph>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    if s.n() == 0 {
        return Vec::new();
    }
    let (_, br) = tarjan(&s);
    br.iter().map(|&(u, v)| (s.name(u), s.name(v))).collect()
}

// ---- flows -------------------------------------------------------------------------------------------------------

/// The n*n residual capacities from the edge weights; a weight that is not positive counts 1; parallel edges sum.
fn build_capacity(s: &State, n: usize) -> Vec<f64> {
    let mut cap = vec![0.0f64; n * n];
    for (u, node) in s.nodes.iter().enumerate() {
        for e in &node.edges {
            let c = if e.weight > 0.0 { e.weight } else { 1.0 };
            cap[u * n + ix(e.to)] += c;
        }
    }
    cap
}

fn residual_bfs(cap: &[f64], n: usize, src: usize, sink: usize, parent: &mut [i64], queue: &mut [u32]) -> bool {
    for p in parent.iter_mut().take(n) {
        *p = -1;
    }
    parent[src] = i64::try_from(src).expect("an index past i64");
    let mut qh = 0usize;
    let mut qt = 0usize;
    queue[qt] = node_id(src);
    qt += 1;
    while qh < qt {
        let u = ix(queue[qh]);
        qh += 1;
        for v in 0..n {
            if parent[v] < 0 && cap[u * n + v] > 0.0 {
                parent[v] = i64::try_from(u).expect("an index past i64");
                if v == sink {
                    return true;
                }
                queue[qt] = node_id(v);
                qt += 1;
            }
        }
    }
    false
}

fn parent_index(parent: &[i64], v: usize) -> usize {
    usize::try_from(parent[v]).expect("a residual path through an unreached node")
}

/// Edmonds-Karp until no augmenting path is left; the flow, and the residual capacities.
fn edmonds_karp(s: &State, src: usize, sink: usize) -> (f64, Vec<f64>) {
    let n = s.n();
    let mut cap = build_capacity(s, n);
    let mut parent = vec![0i64; n];
    let mut queue = vec![0u32; n];
    let mut total = 0.0f64;
    while residual_bfs(&cap, n, src, sink, &mut parent, &mut queue) {
        let mut pf = f64::INFINITY;
        let mut v = sink;
        while v != src {
            let u = parent_index(&parent, v);
            let c = cap[u * n + v];
            if c < pf {
                pf = c;
            }
            v = u;
        }
        v = sink;
        while v != src {
            let u = parent_index(&parent, v);
            cap[u * n + v] -= pf;
            cap[v * n + u] += pf;
            v = u;
        }
        total += pf;
    }
    (total, cap)
}

/// The maximum flow from src to sink, edge weights as capacities; 0 when src = sink or either is unknown.
pub fn max_flow(g: Option<&Graph>, src: &[u8], sink: &[u8]) -> f64 {
    let Some(g) = g else { return 0.0 };
    let s = g.lock();
    if s.n() == 0 {
        return 0.0;
    }
    let Some(a) = s.find(src) else { return 0.0 };
    let Some(b) = s.find(sink) else { return 0.0 };
    if a == b {
        return 0.0;
    }
    edmonds_karp(&s, ix(a), ix(b)).0
}

/// The cut edges (u, v): original edges from the side src still reaches in the residual graph to the other side.
pub fn min_cut(g: Option<&Graph>, src: &[u8], sink: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let n = s.n();
    if n == 0 {
        return Vec::new();
    }
    let Some(a) = s.find(src) else { return Vec::new() };
    let Some(b) = s.find(sink) else { return Vec::new() };
    if a == b {
        return Vec::new();
    }
    let (_, cap) = edmonds_karp(&s, ix(a), ix(b));
    let mut in_s = vec![false; n];
    in_s[ix(a)] = true;
    let mut queue: Vec<usize> = vec![ix(a)];
    let mut qh = 0usize;
    while qh < queue.len() {
        let u = queue[qh];
        qh += 1;
        for w in 0..n {
            if !in_s[w] && cap[u * n + w] > 0.0 {
                in_s[w] = true;
                queue.push(w);
            }
        }
    }
    let mut out = Vec::new();
    for (u, node) in s.nodes.iter().enumerate() {
        if !in_s[u] {
            continue;
        }
        for e in &node.edges {
            if !in_s[ix(e.to)] {
                out.push((node.id.clone(), s.name(e.to)));
            }
        }
    }
    out
}

/// Successive shortest paths (SPFA): the maximum flow and its least total cost; weights are capacities.
pub fn min_cost_max_flow(g: Option<&Graph>, src: &[u8], sink: &[u8]) -> (f64, f64) {
    let Some(g) = g else { return (0.0, 0.0) };
    let s = g.lock();
    let n = s.n();
    if n == 0 {
        return (0.0, 0.0);
    }
    let Some(a) = s.find(src) else { return (0.0, 0.0) };
    let Some(b) = s.find(sink) else { return (0.0, 0.0) };
    if a == b {
        return (0.0, 0.0);
    }
    let (src, sink) = (ix(a), ix(b));
    // the residual edges: forward at an even index, its reverse at the odd one after (pair = e ^ 1)
    let ne: usize = s.nodes.iter().map(|node| node.edges.len()).sum();
    let cap2 = ne * 2;
    let mut eto = vec![0u32; cap2];
    let mut ecap = vec![0.0f64; cap2];
    let mut ecost = vec![0.0f64; cap2];
    let mut enext = vec![-1i64; cap2];
    let mut head = vec![-1i64; n];
    let mut ec = 0usize;
    for (uidx, node) in s.nodes.iter().enumerate() {
        for e in &node.edges {
            let c = if e.weight > 0.0 { e.weight } else { 1.0 };
            eto[ec] = e.to;
            ecap[ec] = c;
            ecost[ec] = e.cost;
            enext[ec] = head[uidx];
            head[uidx] = i64::try_from(ec).expect("an edge index past i64");
            ec += 1;
            eto[ec] = node_id(uidx);
            ecap[ec] = 0.0;
            ecost[ec] = -e.cost;
            enext[ec] = head[ix(e.to)];
            head[ix(e.to)] = i64::try_from(ec).expect("an edge index past i64");
            ec += 1;
        }
    }
    let mut dist = vec![0.0f64; n];
    let mut inq = vec![false; n];
    let mut preve = vec![-1i64; n];
    let mut q: Vec<u32> = Vec::new();
    let inf = f64::INFINITY;
    // a search with no residual cycle of negative cost relaxes each edge at most once per round, and runs at most n
    // rounds; past that the Zig's queue grows for ever, and here the call is refused
    let budget = (n + 1) * (cap2 + 1);
    let mut total_flow = 0.0f64;
    let mut total_cost = 0.0f64;
    loop {
        for i in 0..n {
            dist[i] = inf;
            inq[i] = false;
            preve[i] = -1;
        }
        dist[src] = 0.0;
        q.clear();
        q.push(node_id(src));
        inq[src] = true;
        let mut relaxed = 0usize;
        let mut qh = 0usize;
        while qh < q.len() {
            let uq = ix(q[qh]);
            qh += 1;
            inq[uq] = false;
            let mut e = head[uq];
            while e >= 0 {
                let ei = usize::try_from(e).expect("an edge index below 0");
                let to = ix(eto[ei]);
                if ecap[ei] > 0.0 && dist[uq] + ecost[ei] < dist[to] {
                    relaxed += 1;
                    assert!(relaxed <= budget, "the residual graph holds a cycle of negative cost");
                    dist[to] = dist[uq] + ecost[ei];
                    preve[to] = e;
                    if !inq[to] {
                        q.push(eto[ei]);
                        inq[to] = true;
                    }
                }
                e = enext[ei];
            }
        }
        if dist[sink] == inf {
            break;
        }
        let mut f = inf;
        let mut v = sink;
        while v != src {
            let ei = usize::try_from(preve[v]).expect("an augmenting path through an unreached node");
            if ecap[ei] < f {
                f = ecap[ei];
            }
            v = ix(eto[ei ^ 1]);
        }
        v = sink;
        while v != src {
            let ei = usize::try_from(preve[v]).expect("an augmenting path through an unreached node");
            ecap[ei] -= f;
            ecap[ei ^ 1] += f;
            v = ix(eto[ei ^ 1]);
        }
        total_flow += f;
        total_cost += f * dist[sink];
    }
    (total_flow, total_cost)
}

// ---- communities -------------------------------------------------------------------------------------------------

/// One level of Louvain over the undirected view: the number of communities, and each node's community (0.. in
/// order of first appearance).
fn louvain(s: &State) -> (usize, Vec<u32>) {
    let n = s.n();
    let (start, adj) = build_undirected(s);
    let mut comm: Vec<u32> = (0..n).map(node_id).collect();
    let mut deg = vec![0.0f64; n];
    let mut sigma = vec![0.0f64; n];
    for i in 0..n {
        // @floatFromInt of a degree
        deg[i] = (start[i + 1] - start[i]) as f64;
        sigma[i] = deg[i];
    }
    // @floatFromInt of 2m
    let m2 = adj.len() as f64;
    if m2 == 0.0 {
        return (n, (0..n).map(node_id).collect());
    }
    let mut kin = vec![0.0f64; n];
    let mut touched = vec![0u32; n];
    let mut pass = 0usize;
    let mut improved = true;
    while improved && pass < 100 {
        improved = false;
        for v in 0..n {
            let (sv, ev) = (start[v], start[v + 1]);
            if ev == sv {
                continue;
            }
            let ci = comm[v];
            let mut nt = 0usize;
            for &w in &adj[sv..ev] {
                let c = comm[ix(w)];
                if kin[ix(c)] == 0.0 {
                    touched[nt] = c;
                    nt += 1;
                }
                kin[ix(c)] += 1.0;
            }
            sigma[ix(ci)] -= deg[v];
            let mut best = ci;
            let mut best_gain = kin[ix(ci)] - sigma[ix(ci)] * deg[v] / m2;
            for &c in &touched[..nt] {
                let gain = kin[ix(c)] - sigma[ix(c)] * deg[v] / m2;
                if gain > best_gain || (gain == best_gain && c < best) {
                    best_gain = gain;
                    best = c;
                }
                kin[ix(c)] = 0.0;
            }
            sigma[ix(best)] += deg[v];
            comm[v] = best;
            if best != ci {
                improved = true;
            }
        }
        pass += 1;
    }
    let mut remap = vec![-1i64; n];
    let mut k = 0usize;
    let mut labels = vec![0u32; n];
    for i in 0..n {
        let raw = ix(comm[i]);
        if remap[raw] < 0 {
            remap[raw] = i64::try_from(k).expect("a community count past i64");
            k += 1;
        }
        labels[i] = u32::try_from(remap[raw]).expect("a community id past u32");
    }
    (k, labels)
}

pub fn number_of_communities(g: Option<&Graph>) -> usize {
    let Some(g) = g else { return 0 };
    let s = g.lock();
    if s.n() == 0 {
        return 0;
    }
    louvain(&s).0
}

pub fn communities(g: Option<&Graph>) -> Vec<Vec<Vec<u8>>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    let n = s.n();
    if n == 0 {
        return Vec::new();
    }
    let (k, labels) = louvain(&s);
    (0..k)
        .map(|comp| (0..n).filter(|&i| ix(labels[i]) == comp).map(|i| s.nodes[i].id.clone()).collect())
        .collect()
}

// ---- per-node metrics --------------------------------------------------------------------------------------------
//
// Each answers one value per node, or None where the Zig answers 0 (a refusal: impact above MAX_REACH_NODES,
// layers on a graph that does not settle). They are called with n > 0.

type Metric = fn(&State) -> Option<Vec<f64>>;

/// Closeness: reachable / sum of hop distances, over out-edge BFS; 0 for a node that reaches nothing.
fn closeness(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    let mut out = vec![0.0f64; n];
    let mut dist = vec![-1i64; n];
    let mut queue = vec![0u32; n];
    for start in 0..n {
        dist.fill(-1);
        dist[start] = 0;
        let mut qh = 0usize;
        let mut qt = 0usize;
        queue[qt] = node_id(start);
        qt += 1;
        let mut total: i64 = 0;
        let mut reach: i64 = 0;
        while qh < qt {
            let w = queue[qh];
            qh += 1;
            for e in s.edges(w) {
                if dist[ix(e.to)] < 0 {
                    dist[ix(e.to)] = dist[ix(w)] + 1;
                    total += dist[ix(e.to)];
                    reach += 1;
                    queue[qt] = e.to;
                    qt += 1;
                }
            }
        }
        // @floatFromInt of both counts
        out[start] = if total > 0 { reach as f64 / total as f64 } else { 0.0 };
    }
    Some(out)
}

/// Brandes' betweenness, unweighted and unnormalised; halved for an undirected graph.
fn betweenness(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    let mut out = vec![0.0f64; n];
    let mut sigma = vec![0.0f64; n];
    let mut dist = vec![-1i64; n];
    let mut delta = vec![0.0f64; n];
    let mut order: Vec<NodeId> = Vec::with_capacity(n);
    let mut queue = vec![0u32; n];
    let mut preds: Vec<Vec<u32>> = vec![Vec::new(); n];
    for start in 0..n {
        for i in 0..n {
            sigma[i] = 0.0;
            dist[i] = -1;
            delta[i] = 0.0;
            preds[i].clear();
        }
        order.clear();
        sigma[start] = 1.0;
        dist[start] = 0;
        let mut qh = 0usize;
        let mut qt = 0usize;
        queue[qt] = node_id(start);
        qt += 1;
        while qh < qt {
            let w = queue[qh];
            qh += 1;
            order.push(w);
            for e in s.edges(w) {
                let t = ix(e.to);
                if dist[t] < 0 {
                    dist[t] = dist[ix(w)] + 1;
                    queue[qt] = e.to;
                    qt += 1;
                }
                if dist[t] == dist[ix(w)] + 1 {
                    sigma[t] += sigma[ix(w)];
                    preds[t].push(w);
                }
            }
        }
        for &w in order.iter().rev() {
            let wi = ix(w);
            let (sw, dw) = (sigma[wi], delta[wi]);
            for &pv in &preds[wi] {
                delta[ix(pv)] += (sigma[ix(pv)] / sw) * (1.0 + dw);
            }
            if wi != start {
                out[wi] += delta[wi];
            }
        }
    }
    if !s.directed {
        for o in &mut out {
            *o /= 2.0;
        }
    }
    Some(out)
}

/// Each node's eccentricity (the largest hop distance it reaches; 0 when it reaches nothing), and the sum and count
/// of the distances of every reachable ordered pair.
fn ecc_and_stats(s: &State) -> (Vec<f64>, f64, f64) {
    let n = s.n();
    let mut ecc = vec![0.0f64; n];
    let mut dist = vec![-1i64; n];
    let mut queue = vec![0u32; n];
    let mut sum = 0.0f64;
    let mut count = 0.0f64;
    for start in 0..n {
        dist.fill(-1);
        dist[start] = 0;
        let mut qh = 0usize;
        let mut qt = 0usize;
        queue[qt] = node_id(start);
        qt += 1;
        let mut maxd: i64 = 0;
        while qh < qt {
            let w = queue[qh];
            qh += 1;
            for e in s.edges(w) {
                let t = ix(e.to);
                if dist[t] < 0 {
                    dist[t] = dist[ix(w)] + 1;
                    if dist[t] > maxd {
                        maxd = dist[t];
                    }
                    // @floatFromInt of a hop count
                    sum += dist[t] as f64;
                    count += 1.0;
                    queue[qt] = e.to;
                    qt += 1;
                }
            }
        }
        // @floatFromInt of a hop count
        ecc[start] = maxd as f64;
    }
    (ecc, sum, count)
}

fn eccentricities(s: &State) -> Option<Vec<f64>> {
    Some(ecc_and_stats(s).0)
}

pub fn diameter(g: Option<&Graph>) -> f64 {
    let Some(g) = g else { return 0.0 };
    let s = g.lock();
    if s.n() == 0 {
        return 0.0;
    }
    let (ecc, _, _) = ecc_and_stats(&s);
    let mut mx = 0.0f64;
    for e in ecc {
        if e > mx {
            mx = e;
        }
    }
    mx
}

pub fn radius(g: Option<&Graph>) -> f64 {
    let Some(g) = g else { return 0.0 };
    let s = g.lock();
    if s.n() == 0 {
        return 0.0;
    }
    let (ecc, _, _) = ecc_and_stats(&s);
    let mut mn = -1.0f64;
    for e in ecc {
        if e > 0.0 && (mn < 0.0 || e < mn) {
            mn = e;
        }
    }
    if mn < 0.0 { 0.0 } else { mn }
}

pub fn average_path_length(g: Option<&Graph>) -> f64 {
    let Some(g) = g else { return 0.0 };
    let s = g.lock();
    if s.n() == 0 {
        return 0.0;
    }
    let (_, sum, count) = ecc_and_stats(&s);
    if count == 0.0 {
        return 0.0;
    }
    sum / count
}

/// The local clustering coefficient over the undirected view; 0 for fewer than two neighbours.
fn clustering(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    let (start, adj) = build_undirected(s);
    let mut out = vec![0.0f64; n];
    let mut is_nbr = vec![false; n];
    for v in 0..n {
        let (vs, ve) = (start[v], start[v + 1]);
        let k = ve - vs;
        if k < 2 {
            out[v] = 0.0;
            continue;
        }
        for &w in &adj[vs..ve] {
            is_nbr[ix(w)] = true;
        }
        let mut links = 0usize;
        for &nb in &adj[vs..ve] {
            for &w in &adj[start[ix(nb)]..start[ix(nb) + 1]] {
                if ix(w) != v && is_nbr[ix(w)] {
                    links += 1;
                }
            }
        }
        for &w in &adj[vs..ve] {
            is_nbr[ix(w)] = false;
        }
        // @floatFromInt of the two counts
        let kf = k as f64;
        out[v] = (links as f64 / 2.0) / (kf * (kf - 1.0) / 2.0);
    }
    Some(out)
}

/// Batagelj-Zaversnik core numbers over the undirected view.
fn core_numbers(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    let (start, adj) = build_undirected(s);
    let mut deg = vec![0usize; n];
    let mut md = 0usize;
    for i in 0..n {
        deg[i] = start[i + 1] - start[i];
        if deg[i] > md {
            md = deg[i];
        }
    }
    let mut bin = vec![0usize; md + 1];
    for &d in &deg {
        bin[d] += 1;
    }
    let mut acc = 0usize;
    for b in bin.iter_mut() {
        let tmp = *b;
        *b = acc;
        acc += tmp;
    }
    let mut vert = vec![0u32; n];
    let mut pos = vec![0usize; n];
    for i in 0..n {
        pos[i] = bin[deg[i]];
        vert[pos[i]] = node_id(i);
        bin[deg[i]] += 1;
    }
    let mut d = md;
    while d >= 1 {
        bin[d] = bin[d - 1];
        d -= 1;
    }
    bin[0] = 0;
    for ii in 0..n {
        let v = ix(vert[ii]);
        for &wid in &adj[start[v]..start[v + 1]] {
            let w = ix(wid);
            if deg[w] > deg[v] {
                let dw = deg[w];
                let pw = pos[w];
                let pf = bin[dw];
                let fv = ix(vert[pf]);
                if w != fv {
                    pos[w] = pf;
                    vert[pw] = node_id(fv);
                    pos[fv] = pw;
                    vert[pf] = node_id(w);
                }
                bin[dw] += 1;
                deg[w] -= 1;
            }
        }
    }
    // @floatFromInt of each core number
    Some(deg.iter().map(|&d| d as f64).collect())
}

/// PageRank by 100 rounds of power iteration, damping 0.85, a dangling node's mass shared by all.
fn pagerank(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    let dmp = 0.85f64;
    let rounds = 100usize;
    // @floatFromInt of the node count
    let nf = n as f64;
    let mut out = vec![0.0f64; n];
    let mut tmp = vec![0.0f64; n];
    let mut outdeg = vec![0.0f64; n];
    for i in 0..n {
        out[i] = 1.0 / nf;
        // @floatFromInt of an out-degree
        outdeg[i] = s.nodes[i].edges.len() as f64;
    }
    for _r in 0..rounds {
        let mut dangling = 0.0f64;
        for i in 0..n {
            tmp[i] = (1.0 - dmp) / nf;
            if outdeg[i] == 0.0 {
                dangling += out[i];
            }
        }
        let dshare = dmp * dangling / nf;
        for t in tmp.iter_mut() {
            *t += dshare;
        }
        for uu in 0..n {
            if outdeg[uu] == 0.0 {
                continue;
            }
            let share = dmp * out[uu] / outdeg[uu];
            for e in &s.nodes[uu].edges {
                tmp[ix(e.to)] += share;
            }
        }
        out.copy_from_slice(&tmp);
    }
    Some(out)
}

/// How many other nodes each node reaches, by bitset propagation in descending node order.
fn impact_all(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    if n > MAX_REACH_NODES {
        return None;
    }
    let w = n.div_ceil(32);
    let mut reach = vec![0u32; n * w];
    for i in 0..n {
        reach[i * w + i / 32] |= 1u32 << (i % 32);
    }
    let mut passes = 0usize;
    while passes <= n {
        let mut changed = false;
        for i in (0..n).rev() {
            for e in &s.nodes[i].edges {
                let v = ix(e.to);
                if v >= n {
                    continue;
                }
                for k in 0..w {
                    let before = reach[i * w + k];
                    let after = before | reach[v * w + k];
                    if after != before {
                        reach[i * w + k] = after;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
        passes += 1;
    }
    let mut out = vec![0.0f64; n];
    for (i, o) in out.iter_mut().enumerate() {
        let mut c: u32 = 0;
        for k in 0..w {
            c += reach[i * w + k].count_ones();
        }
        // never counts itself
        *o = f64::from(c - 1);
    }
    Some(out)
}

/// The same answer as impact_all, by one BFS per node: the Zig's measurement instrument, kept naive.
fn impact_all_naive(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    if n > MAX_REACH_NODES {
        return None;
    }
    let mut out = vec![0.0f64; n];
    let mut seen = vec![false; n];
    let mut queue = vec![0u32; n];
    for start in 0..n {
        seen.fill(false);
        seen[start] = true;
        let mut head = 0usize;
        let mut tail = 0usize;
        queue[tail] = node_id(start);
        tail += 1;
        let mut count = 0usize;
        while head < tail {
            let cur = queue[head];
            head += 1;
            for e in s.edges(cur) {
                let v = ix(e.to);
                if v >= n || seen[v] {
                    continue;
                }
                seen[v] = true;
                count += 1;
                queue[tail] = e.to;
                tail += 1;
            }
        }
        // @floatFromInt of a count
        out[start] = count as f64;
    }
    Some(out)
}

/// Longest-path layer of every node (a self-loop ignored); None when the propagation does not settle (a cycle).
fn layers_all(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    let mut lay = vec![0u32; n];
    let mut passes = 0usize;
    let mut settled = false;
    while passes <= n {
        let mut changed = false;
        for (u, node) in s.nodes.iter().enumerate() {
            for e in &node.edges {
                let v = ix(e.to);
                if v >= n || v == u {
                    continue;
                }
                if lay[u] + 1 > lay[v] {
                    lay[v] = lay[u] + 1;
                    changed = true;
                }
            }
        }
        if !changed {
            settled = true;
            break;
        }
        passes += 1;
    }
    if !settled {
        return None;
    }
    Some(lay.iter().map(|&l| f64::from(l)).collect())
}

fn in_degree_all(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    let mut out = vec![0.0f64; n];
    for node in &s.nodes {
        for e in &node.edges {
            if ix(e.to) < n {
                out[ix(e.to)] += 1.0;
            }
        }
    }
    Some(out)
}

fn out_degree_all(s: &State) -> Option<Vec<f64>> {
    // @floatFromInt of each out-degree
    Some(s.nodes.iter().map(|node| node.edges.len() as f64).collect())
}

fn degree_all(s: &State) -> Option<Vec<f64>> {
    let n = s.n();
    // @floatFromInt of each out-degree
    let mut out: Vec<f64> = s.nodes.iter().map(|node| node.edges.len() as f64).collect();
    for node in &s.nodes {
        for e in &node.edges {
            if ix(e.to) < n {
                out[ix(e.to)] += 1.0;
            }
        }
    }
    Some(out)
}

/// A metric for every node, as (name, value) in node order; empty for no graph, no node, or a refusal.
fn metric_all(g: Option<&Graph>, f: Metric) -> Vec<(Vec<u8>, f64)> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    if s.n() == 0 {
        return Vec::new();
    }
    match f(&s) {
        None => Vec::new(),
        Some(vals) => s.nodes.iter().zip(vals).map(|(node, v)| (node.id.clone(), v)).collect(),
    }
}

/// A metric for the node named query; 0 for no graph, no node, or an unknown name.
fn metric_of(g: Option<&Graph>, query: &[u8], f: Metric) -> f64 {
    let Some(g) = g else { return 0.0 };
    let s = g.lock();
    if s.n() == 0 {
        return 0.0;
    }
    let Some(vals) = f(&s) else { return 0.0 };
    match s.find(query) {
        Some(v) => vals[ix(v)],
        None => 0.0,
    }
}

pub fn closeness_all(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, closeness)
}
pub fn closeness_of(g: Option<&Graph>, query: &[u8]) -> f64 {
    metric_of(g, query, closeness)
}
pub fn betweenness_all(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, betweenness)
}
pub fn betweenness_of(g: Option<&Graph>, query: &[u8]) -> f64 {
    metric_of(g, query, betweenness)
}
pub fn clustering_all(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, clustering)
}
pub fn clustering_of(g: Option<&Graph>, query: &[u8]) -> f64 {
    metric_of(g, query, clustering)
}
pub fn eccentricities_all(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, eccentricities)
}
pub fn eccentricity_of(g: Option<&Graph>, query: &[u8]) -> f64 {
    metric_of(g, query, eccentricities)
}
pub fn core_numbers_all(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, core_numbers)
}
pub fn core_number_of(g: Option<&Graph>, query: &[u8]) -> f64 {
    metric_of(g, query, core_numbers)
}
pub fn pagerank_all(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, pagerank)
}
pub fn pagerank_of(g: Option<&Graph>, query: &[u8]) -> f64 {
    metric_of(g, query, pagerank)
}
pub fn impact_all_of(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, impact_all)
}
pub fn impact_all_naive_of(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, impact_all_naive)
}
pub fn layers_all_of(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, layers_all)
}
pub fn degree_all_of(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, degree_all)
}
pub fn in_degree_all_of(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, in_degree_all)
}
pub fn out_degree_all_of(g: Option<&Graph>) -> Vec<(Vec<u8>, f64)> {
    metric_all(g, out_degree_all)
}

// ---- A* ----------------------------------------------------------------------------------------------------------

/// The coordinate distance for mode 1 (Euclidean) or 2 (Manhattan); 0 for any other mode or a node with no
/// coordinates.
fn coord_dist(s: &State, a: NodeId, b: NodeId, mode: i32) -> f64 {
    let na = &s.nodes[ix(a)];
    let nb = &s.nodes[ix(b)];
    if na.x.is_nan() || na.y.is_nan() || nb.x.is_nan() || nb.y.is_nan() {
        return 0.0;
    }
    let dx = na.x - nb.x;
    let dy = na.y - nb.y;
    match mode {
        1 => (dx * dx + dy * dy).sqrt(),
        2 => dx.abs() + dy.abs(),
        _ => 0.0,
    }
}

/// The least weight-per-distance over the edges with coordinates at both ends; 1 when there is none.
fn admissible_scale(s: &State, mode: i32) -> f64 {
    let mut best = f64::INFINITY;
    for (u, node) in s.nodes.iter().enumerate() {
        for e in &node.edges {
            let d = coord_dist(s, node_id(u), e.to, mode);
            if d > 0.0 {
                let w = if e.weight > 0.0 { e.weight } else { 1.0 };
                let r = w / d;
                if r < best {
                    best = r;
                }
            }
        }
    }
    if best.is_infinite() { 1.0 } else { best }
}

/// The A* search the three entry points share. `scaled` multiplies the heuristic by `scale` (the plain and weighted
/// searches); the plan's search uses it unscaled. Answers the path from src to dst (empty when there is none) and
/// the closed order (the plan's explored list).
fn astar_run(s: &State, src: NodeId, dst: NodeId, mode: i32, scale: Option<f64>, record: bool) -> (Vec<NodeId>, Vec<NodeId>) {
    let n = s.n();
    let h = |a: NodeId| match scale {
        Some(k) => coord_dist(s, a, dst, mode) * k,
        None => coord_dist(s, a, dst, mode),
    };
    let inf = f64::INFINITY;
    let mut gscore = vec![inf; n];
    let mut fscore = vec![inf; n];
    let mut came = vec![-1i64; n];
    let mut open = vec![false; n];
    let mut closed = vec![false; n];
    let mut explored: Vec<NodeId> = Vec::new();
    gscore[ix(src)] = 0.0;
    fscore[ix(src)] = h(src);
    open[ix(src)] = true;
    let mut found = false;
    loop {
        let mut cur: Option<usize> = None;
        let mut best = inf;
        for i in 0..n {
            if open[i] && fscore[i] < best {
                best = fscore[i];
                cur = Some(i);
            }
        }
        let Some(c) = cur else { break };
        if record {
            // the plan's search closes the node and records it before it tests for the goal
            open[c] = false;
            closed[c] = true;
            explored.push(node_id(c));
            if c == ix(dst) {
                found = true;
                break;
            }
        } else {
            if c == ix(dst) {
                found = true;
                break;
            }
            open[c] = false;
            closed[c] = true;
        }
        for e in &s.nodes[c].edges {
            let t = ix(e.to);
            if closed[t] {
                continue;
            }
            let w = if e.weight > 0.0 { e.weight } else { 1.0 };
            let tentative = gscore[c] + w;
            if tentative < gscore[t] {
                came[t] = i64::try_from(c).expect("an index past i64");
                gscore[t] = tentative;
                fscore[t] = tentative + h(e.to);
                open[t] = true;
            }
        }
    }
    if !found {
        return (Vec::new(), explored);
    }
    let mut path: Vec<NodeId> = Vec::new();
    let mut w = i64::from(dst);
    while w >= 0 {
        let wi = usize::try_from(w).expect("a node index below 0");
        path.push(node_id(wi));
        w = came[wi];
    }
    path.reverse();
    (path, explored)
}

/// The A* path from -> to, edge weights plus the coordinate heuristic of `mode`; empty when there is none.
pub fn astar(g: Option<&Graph>, from: &[u8], to: &[u8], mode: i32) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    if s.n() == 0 {
        return Vec::new();
    }
    let Some(a) = s.find(from) else { return Vec::new() };
    let Some(b) = s.find(to) else { return Vec::new() };
    let (path, _) = astar_run(&s, a, b, mode, Some(1.0), false);
    s.names(&path)
}

/// A* with the heuristic scaled down to stay admissible when weights are not geometric distances.
pub fn astar_weighted(g: Option<&Graph>, from: &[u8], to: &[u8], mode: i32) -> Vec<Vec<u8>> {
    let Some(g) = g else { return Vec::new() };
    let s = g.lock();
    if s.n() == 0 {
        return Vec::new();
    }
    let Some(a) = s.find(from) else { return Vec::new() };
    let Some(b) = s.find(to) else { return Vec::new() };
    let scale = admissible_scale(&s, mode);
    let (path, _) = astar_run(&s, a, b, mode, Some(scale), false);
    s.names(&path)
}

/// The planner's A*: the path, and every node closed, in the order closed (the goal last when it is reached).
pub fn astar_plan(g: Option<&Graph>, from: &[u8], to: &[u8], mode: i32) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let Some(g) = g else { return (Vec::new(), Vec::new()) };
    let s = g.lock();
    if s.n() == 0 {
        return (Vec::new(), Vec::new());
    }
    let Some(a) = s.find(from) else { return (Vec::new(), Vec::new()) };
    let Some(b) = s.find(to) else { return (Vec::new(), Vec::new()) };
    let (path, explored) = astar_run(&s, a, b, mode, None, true);
    (s.names(&path), s.names(&explored))
}
