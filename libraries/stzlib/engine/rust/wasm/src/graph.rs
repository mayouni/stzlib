//! The graph group: graph.zig's C ABI, the nine functions stz_wasm_entry.zig exports under their own names, carried
//! here from graph.zig at stzlib 9f08c4dec. A graph is a pointer the page holds (create answers it, free ends it); a
//! node is numbered in the order it was first named (add_node answers its number; add_edge names its two ends, adding
//! them); the components are written as one label a node into the page's array. The Rust graph crate ports the Haro
//! surface over handles, another API, so this one is carried as the Zig writes it: a linear search for a node by its
//! name, an edge list per node, an undirected edge stored both ways.

use crate::mem;

struct Edge {
    to: u32,
    #[allow(dead_code)] // kept as graph.zig keeps it; no export here reads it
    weight: f64,
}

struct Node {
    id: Vec<u8>,
    edges: Vec<Edge>,
}

pub struct Graph {
    nodes: Vec<Node>,
    directed: bool,
}

impl Graph {
    fn find(&self, id: &[u8]) -> Option<u32> {
        self.nodes.iter().position(|n| n.id == id).and_then(|i| u32::try_from(i).ok())
    }

    fn add(&mut self, id: &[u8]) -> Option<u32> {
        if let Some(i) = self.find(id) {
            return Some(i);
        }
        self.nodes.push(Node { id: id.to_vec(), edges: Vec::new() });
        u32::try_from(self.nodes.len() - 1).ok()
    }

    fn has_edge(&self, from: u32, to: u32) -> bool {
        self.node(from).is_some_and(|n| n.edges.iter().any(|e| e.to == to))
    }

    fn node(&self, i: u32) -> Option<&Node> {
        self.nodes.get(usize::try_from(i).ok()?)
    }
}

fn idx(i: u32) -> usize {
    usize::try_from(i).unwrap_or(usize::MAX)
}

/// The graph a pointer names, lent for the call (None for the null pointer).
fn graph<'a>(g: *const Graph) -> Option<&'a Graph> {
    // SAFETY: a non-null pointer is one stz_graph_create answered and stz_graph_free has not ended, as the page holds
    // it; the C ABI of graph.zig takes the same.
    unsafe { g.as_ref() }
}

fn graph_mut<'a>(g: *mut Graph) -> Option<&'a mut Graph> {
    // SAFETY: as for `graph`; the module is single-threaded, so no other reference to it lives during the call
    unsafe { g.as_mut() }
}

/// A new graph, directed when `directed` is not 0.
#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_create(directed: i32) -> *mut Graph {
    Box::into_raw(Box::new(Graph { nodes: Vec::new(), directed: directed != 0 }))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_free(g: *mut Graph) {
    if !g.is_null() {
        // SAFETY: a pointer stz_graph_create answered (Box::into_raw), freed once by the page
        drop(unsafe { Box::from_raw(g) });
    }
}

/// The node's number (added when new); -1 for no graph.
#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_add_node(g: *mut Graph, id: *const u8, id_len: usize) -> i32 {
    let Some(gr) = graph_mut(g) else { return -1 };
    gr.add(mem::bytes(id, id_len)).and_then(|i| i32::try_from(i).ok()).unwrap_or(-1)
}

/// An edge from one node to another (each added when new; both ways when undirected): 1, and 1 again for an edge
/// already there; 0 for no graph.
#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_add_edge(g: *mut Graph, from: *const u8, from_len: usize, to: *const u8, to_len: usize, weight: f64) -> i32 {
    let Some(gr) = graph_mut(g) else { return 0 };
    let (Some(f), Some(t)) = (gr.add(mem::bytes(from, from_len)), gr.add(mem::bytes(to, to_len))) else { return 0 };
    if gr.has_edge(f, t) {
        return 1;
    }
    gr.nodes[idx(f)].edges.push(Edge { to: t, weight });
    if !gr.directed {
        gr.nodes[idx(t)].edges.push(Edge { to: f, weight });
    }
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_node_count(g: *const Graph) -> usize {
    graph(g).map_or(0, |gr| gr.nodes.len())
}

/// Every edge list's length summed: an undirected edge counts twice, as graph.zig counts it.
#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_edge_count(g: *const Graph) -> usize {
    graph(g).map_or(0, |gr| gr.nodes.iter().map(|n| n.edges.len()).sum())
}

/// 1 when `to` is reached from `from` along the edges (breadth first), 1 for a node and itself, 0 otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_path_exists(g: *const Graph, from: *const u8, from_len: usize, to: *const u8, to_len: usize) -> i32 {
    let Some(gr) = graph(g) else { return 0 };
    let (Some(f), Some(t)) = (gr.find(mem::bytes(from, from_len)), gr.find(mem::bytes(to, to_len))) else { return 0 };
    if f == t {
        return 1;
    }
    let mut visited = vec![false; gr.nodes.len()];
    let mut queue: std::collections::VecDeque<u32> = std::collections::VecDeque::new();
    queue.push_back(f);
    visited[idx(f)] = true;
    while let Some(cur) = queue.pop_front() {
        for e in &gr.nodes[idx(cur)].edges {
            if e.to == t {
                return 1;
            }
            if !visited[idx(e.to)] {
                visited[idx(e.to)] = true;
                queue.push_back(e.to);
            }
        }
    }
    0
}

/// 1 when a directed graph has a cycle (an iterative depth-first search, white / gray / black); 0 for an undirected one.
#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_has_cycle(g: *const Graph) -> i32 {
    let Some(gr) = graph(g) else { return 0 };
    if !gr.directed || gr.nodes.is_empty() {
        return 0;
    }
    const WHITE: u8 = 0;
    const GRAY: u8 = 1;
    const BLACK: u8 = 2;
    let n = gr.nodes.len();
    let mut color = vec![WHITE; n];
    let mut stack: Vec<(u32, usize)> = Vec::with_capacity(n);
    for start in 0..n {
        if color[start] != WHITE {
            continue;
        }
        stack.clear();
        stack.push((u32::try_from(start).unwrap_or(0), 0));
        color[start] = GRAY;
        while let Some(&(cur, ei)) = stack.last() {
            let edges = &gr.nodes[idx(cur)].edges;
            if ei < edges.len() {
                if let Some(top) = stack.last_mut() {
                    top.1 = ei + 1;
                }
                let next = edges[ei].to;
                if color[idx(next)] == GRAY {
                    return 1;
                }
                if color[idx(next)] == WHITE {
                    color[idx(next)] = GRAY;
                    stack.push((next, 0));
                }
            } else {
                color[idx(cur)] = BLACK;
                stack.pop();
            }
        }
    }
    0
}

/// The components, each node's label written at `labels` (room for at least the node count); the count of components.
/// 0 for no graph, no node, or too little room. Labels follow the edges as stored (out-edges when directed).
#[unsafe(no_mangle)]
pub extern "C" fn stz_graph_connected_components(g: *const Graph, labels: *mut u32, labels_len: usize) -> u32 {
    let Some(gr) = graph(g) else { return 0 };
    let n = gr.nodes.len();
    if n == 0 || labels_len < n || labels.is_null() {
        return 0;
    }
    let mut lab = vec![u32::MAX; n];
    let mut component: u32 = 0;
    let mut stack: Vec<u32> = Vec::with_capacity(n);
    for i in 0..n {
        if lab[i] != u32::MAX {
            continue;
        }
        stack.clear();
        stack.push(u32::try_from(i).unwrap_or(0));
        lab[i] = component;
        while let Some(cur) = stack.pop() {
            for e in &gr.nodes[idx(cur)].edges {
                if lab[idx(e.to)] == u32::MAX {
                    lab[idx(e.to)] = component;
                    stack.push(e.to);
                }
            }
        }
        component += 1;
    }
    for (i, &l) in lab.iter().enumerate() {
        mem::write_u32(labels, i, l);
    }
    component
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_c_abi_as_graph_zig_answers() {
        let g = stz_graph_create(1);
        assert_eq!(stz_graph_add_node(g, b"a".as_ptr(), 1), 0);
        assert_eq!(stz_graph_add_edge(g, b"a".as_ptr(), 1, b"b".as_ptr(), 1, 1.0), 1);
        assert_eq!(stz_graph_add_edge(g, b"b".as_ptr(), 1, b"c".as_ptr(), 1, 1.0), 1);
        assert_eq!(stz_graph_add_edge(g, b"a".as_ptr(), 1, b"b".as_ptr(), 1, 1.0), 1);
        assert_eq!((stz_graph_node_count(g), stz_graph_edge_count(g)), (3, 2));
        assert_eq!(stz_graph_path_exists(g, b"a".as_ptr(), 1, b"c".as_ptr(), 1), 1);
        assert_eq!(stz_graph_path_exists(g, b"c".as_ptr(), 1, b"a".as_ptr(), 1), 0);
        assert_eq!(stz_graph_has_cycle(g), 0);
        stz_graph_add_edge(g, b"c".as_ptr(), 1, b"a".as_ptr(), 1, 1.0);
        assert_eq!(stz_graph_has_cycle(g), 1);
        stz_graph_add_node(g, b"z".as_ptr(), 1);
        let mut lab = [9u32; 4];
        assert_eq!(stz_graph_connected_components(g, lab.as_mut_ptr(), 4), 2);
        assert_eq!(lab, [0, 0, 0, 1]);
        stz_graph_free(g);
        let u = stz_graph_create(0);
        stz_graph_add_edge(u, b"x".as_ptr(), 1, b"y".as_ptr(), 1, 2.0);
        assert_eq!((stz_graph_edge_count(u), stz_graph_has_cycle(u)), (2, 0));
        stz_graph_free(u);
    }
}
