//! The accessibility tree, handed to the platform (G4b), ported from `engine/src/a11y.zig` and `ring_bridge_a11y.zig`
//! at stzlib 9f08c4dec, function for function.
//!
//! accesskit.dll is LOADED AT RUN TIME by path, never linked, as the Zig loads it, so this library always loads and a
//! machine without the DLL has no screen-reader bridge (load answers 0). A tree crosses as the JSON text
//! stzAccessibilityTree publishes: `{"nodes":[{"id","role","name","description","focusable","focused","bounds",
//! "actions","children"}, ...]}`; nodes take the ids 1, 2, ... in document order, the first is the root, and a child is
//! named by its "id" text. An adapter is a number: its slot (from 1) in the low 16 bits, its generation above.
//!
//! Differences from the Zig, each in the report:
//! * a tree whose JSON parses but is not shaped as a tree (the root not an object, "nodes" not a list, a node not an
//!   object, an "id", "role", "name" or "description" that is not a text, a child that is not a text) is refused with
//!   BAD_ARG and a message: the Zig reads the wrong kind of value and stops the host;
//! * an adapter number whose slot bits are 0, or whose generation passes 32 bits, names no adapter: the Zig's casts
//!   stop the host;
//! * the activation handler finds its adapter by number, under the table's lock: the Zig hands AccessKit the slot's
//!   address, which moves when the table grows;
//! * JSON nesting deeper than 512 levels is refused (json.rs);
//! * the last error is answered whole: the Zig keeps 512 bytes of it.
//! Kept as in the Zig: a label or description holding a NUL byte reaches AccessKit up to that byte (a C text), and an
//! action a screen reader requests is dropped without being freed.

use crate::ffi;
use crate::json::{self, Value};
use std::ffi::{c_char, c_void};
use std::sync::{Mutex, MutexGuard};

pub const OK: i64 = 0;
pub const BAD_ARG: i64 = -1;
pub const UNAVAILABLE: i64 = -2;
pub const REFUSED: i64 = -3;

/// Every AccessKit entry point this module uses: the load fails by name when one is missing.
#[derive(Clone, Copy)]
struct Fns {
    node_new: ffi::NodeNew,
    // the Zig requires these three entry points and calls none of them: kept, so a runtime without one fails the load
    #[allow(dead_code)]
    node_free: ffi::NodeFree,
    node_set_label: ffi::NodeSetText,
    node_set_description: ffi::NodeSetText,
    node_set_bounds: ffi::NodeSetBounds,
    node_push_child: ffi::NodePushChild,
    node_add_action: ffi::NodeAddAction,
    tree_new: ffi::TreeNew,
    #[allow(dead_code)]
    tree_update_with_focus: ffi::UpdateWithFocus,
    tree_update_with_capacity_and_focus: ffi::UpdateWithCapacityAndFocus,
    tree_update_push_node: ffi::UpdatePushNode,
    tree_update_set_tree: ffi::UpdateSetTree,
    #[allow(dead_code)]
    tree_update_free: ffi::UpdateFree,
    adapter_new: ffi::AdapterNew,
    adapter_free: ffi::AdapterFree,
    adapter_update_if_active: ffi::AdapterUpdateIfActive,
    queued_events_raise: ffi::QueuedEventsRaise,
}

struct Node {
    id: u64,
    name: Vec<u8>,
    role: u8,
    label: Option<Vec<u8>>,
    description: Option<Vec<u8>>,
    bounds: Option<ffi::Rect>,
    focusable: bool,
    focused: bool,
    actions: Vec<u8>,
    children: Vec<Vec<u8>>,
}

struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    fn id_of(&self, name: &[u8]) -> Option<u64> {
        self.nodes.iter().find(|n| n.name == name).map(|n| n.id)
    }

    fn focus_id(&self) -> u64 {
        if let Some(n) = self.nodes.iter().find(|n| n.focused) {
            return n.id;
        }
        self.nodes.first().map_or(1, |n| n.id)
    }
}

#[derive(Default)]
struct Adapter {
    live: bool,
    generation: u32,
    /// the accesskit_windows_subclassing_adapter, by its address (0 for none)
    handle: usize,
    tree: Option<Tree>,
    updates: u64,
    activations: u64,
}

struct State {
    fns: Option<Fns>,
    adapters: Vec<Adapter>,
    last_error: Vec<u8>,
}

static STATE: Mutex<State> = Mutex::new(State { fns: None, adapters: Vec::new(), last_error: Vec::new() });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn set_err(st: &mut State, msg: &str) {
    st.last_error = msg.as_bytes().to_vec();
}

/// stzenginea11ylasterror
pub fn last_error() -> Vec<u8> {
    state().last_error.clone()
}

// ---- the runtime ---------------------------------------------------------------------------------------------------------

/// One entry point of the loaded DLL, typed as `F` (a function pointer of the header's signature).
fn lookup<F: Copy>(module: *mut c_void, name: &str) -> Option<F> {
    let z: Vec<u8> = name.bytes().chain(std::iter::once(0)).collect();
    // SAFETY: module is a loaded library; z is a NUL-terminated name.
    let p = unsafe { ffi::GetProcAddress(module, z.as_ptr().cast::<c_char>()) };
    if p.is_null() {
        return None;
    }
    // SAFETY: p is the address of the exported function `name`, whose C signature (accesskit.h) is the one F declares;
    // F is a function pointer, the size of an address.
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&p) })
}

fn lookup_all(module: *mut c_void) -> Result<Fns, &'static str> {
    const MISSING: &str = "accesskit.dll is missing an entry point this build needs";
    const NO_WINDOWS: &str = "accesskit.dll has no Windows adapter -- wrong build?";
    let portable = (|| {
        Some((
            lookup::<ffi::NodeNew>(module, "accesskit_node_new")?,
            lookup::<ffi::NodeFree>(module, "accesskit_node_free")?,
            lookup::<ffi::NodeSetText>(module, "accesskit_node_set_label")?,
            lookup::<ffi::NodeSetText>(module, "accesskit_node_set_description")?,
            lookup::<ffi::NodeSetBounds>(module, "accesskit_node_set_bounds")?,
            lookup::<ffi::NodePushChild>(module, "accesskit_node_push_child")?,
            lookup::<ffi::NodeAddAction>(module, "accesskit_node_add_action")?,
            lookup::<ffi::TreeNew>(module, "accesskit_tree_new")?,
            lookup::<ffi::UpdateWithFocus>(module, "accesskit_tree_update_with_focus")?,
            lookup::<ffi::UpdateWithCapacityAndFocus>(module, "accesskit_tree_update_with_capacity_and_focus")?,
            lookup::<ffi::UpdatePushNode>(module, "accesskit_tree_update_push_node")?,
            lookup::<ffi::UpdateSetTree>(module, "accesskit_tree_update_set_tree")?,
            lookup::<ffi::UpdateFree>(module, "accesskit_tree_update_free")?,
        ))
    })()
    .ok_or(MISSING)?;
    let windows = (|| {
        Some((
            lookup::<ffi::AdapterNew>(module, "accesskit_windows_subclassing_adapter_new")?,
            lookup::<ffi::AdapterFree>(module, "accesskit_windows_subclassing_adapter_free")?,
            lookup::<ffi::AdapterUpdateIfActive>(module, "accesskit_windows_subclassing_adapter_update_if_active")?,
            lookup::<ffi::QueuedEventsRaise>(module, "accesskit_windows_queued_events_raise")?,
        ))
    })()
    .ok_or(NO_WINDOWS)?;
    Ok(Fns {
        node_new: portable.0,
        node_free: portable.1,
        node_set_label: portable.2,
        node_set_description: portable.3,
        node_set_bounds: portable.4,
        node_push_child: portable.5,
        node_add_action: portable.6,
        tree_new: portable.7,
        tree_update_with_focus: portable.8,
        tree_update_with_capacity_and_focus: portable.9,
        tree_update_push_node: portable.10,
        tree_update_set_tree: portable.11,
        tree_update_free: portable.12,
        adapter_new: windows.0,
        adapter_free: windows.1,
        adapter_update_if_active: windows.2,
        queued_events_raise: windows.3,
    })
}

/// stzenginea11yload: the runtime loaded from this path; 1, or 0 with the reason in lasterror. Once loaded, it stays.
pub fn load(path: &[u8]) -> i32 {
    let mut st = state();
    if st.fns.is_some() {
        return 1;
    }
    const NOT_OPENED: &str = "accesskit.dll could not be opened at the given path";
    let Ok(p) = std::str::from_utf8(path) else {
        set_err(&mut st, NOT_OPENED);
        return 0;
    };
    if p.contains('\0') {
        set_err(&mut st, NOT_OPENED);
        return 0;
    }
    let wide: Vec<u16> = p.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: wide is a NUL-terminated UTF-16 path, alive for the call.
    let module = unsafe { ffi::LoadLibraryW(wide.as_ptr()) };
    if module.is_null() {
        set_err(&mut st, NOT_OPENED);
        return 0;
    }
    match lookup_all(module) {
        Ok(f) => {
            st.fns = Some(f);
            1
        }
        Err(msg) => {
            set_err(&mut st, msg);
            // SAFETY: module was loaded above and nothing from it is kept.
            unsafe { ffi::FreeLibrary(module) };
            0
        }
    }
}

/// stzenginea11yisavailable: 1 once the runtime is loaded.
pub fn is_available() -> i32 {
    i32::from(state().fns.is_some())
}

// ---- the role mapping ----------------------------------------------------------------------------------------------------

/// Our nineteen roles mapped to AccessKit's; `label` is a PARAGRAPH (measured in the Zig: LABEL loses the text,
/// TEXT_RUN loses the node); an unknown role is a GROUP.
fn role_value(name: &[u8]) -> u8 {
    match name {
        b"window" => ffi::ROLE_WINDOW,
        b"group" => ffi::ROLE_GROUP,
        b"button" => ffi::ROLE_BUTTON,
        b"link" => ffi::ROLE_LINK,
        b"heading" => ffi::ROLE_HEADING,
        b"label" => ffi::ROLE_PARAGRAPH,
        b"textbox" => ffi::ROLE_TEXT_INPUT,
        b"checkbox" => ffi::ROLE_CHECK_BOX,
        b"radio" => ffi::ROLE_RADIO_BUTTON,
        b"list" => ffi::ROLE_LIST,
        b"listitem" => ffi::ROLE_LIST_ITEM,
        b"tab" => ffi::ROLE_TAB,
        b"tablist" => ffi::ROLE_TAB_LIST,
        b"toolbar" => ffi::ROLE_TOOLBAR,
        b"status" => ffi::ROLE_STATUS,
        b"dialog" => ffi::ROLE_DIALOG,
        b"image" => ffi::ROLE_IMAGE,
        b"separator" => ffi::ROLE_SPLITTER,
        b"paragraph" => ffi::ROLE_PARAGRAPH,
        b"text" => ffi::ROLE_TEXT_RUN,
        _ => ffi::ROLE_GROUP,
    }
}

fn action_value(name: &[u8]) -> Option<u8> {
    match name {
        b"focus" => Some(ffi::ACTION_FOCUS),
        b"click" => Some(ffi::ACTION_CLICK),
        _ => None,
    }
}

// ---- the tree ------------------------------------------------------------------------------------------------------------

enum TreeError {
    /// the Zig's "the tree JSON did not parse": not JSON, or no "nodes"
    Parse,
    /// JSON the Zig reads as the wrong kind of value, and stops the host on
    Shape(&'static str),
}

fn text_of(v: &Value, what: &'static str) -> Result<Vec<u8>, TreeError> {
    match v {
        Value::Str(s) => Ok(s.clone()),
        _ => Err(TreeError::Shape(what)),
    }
}

/// numOf: an integer or a float as a double, anything else 0.
fn num_of(v: &Value) -> f64 {
    match v {
        Value::Number(Some(f)) => *f,
        _ => 0.0,
    }
}

fn parse_tree(text: &[u8]) -> Result<Tree, TreeError> {
    let root = json::parse(text).ok_or(TreeError::Parse)?;
    if !matches!(root, Value::Object(_)) {
        return Err(TreeError::Shape("the JSON is not an object"));
    }
    let list = root.get(b"nodes").ok_or(TreeError::Parse)?;
    let Value::Array(items) = list else { return Err(TreeError::Shape("\"nodes\" is not a list")) };
    let mut nodes = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if !matches!(item, Value::Object(_)) {
            return Err(TreeError::Shape("a node is not an object"));
        }
        let mut n = Node {
            id: u64::try_from(i + 1).unwrap_or(u64::MAX),
            name: Vec::new(),
            role: ffi::ROLE_GROUP,
            label: None,
            description: None,
            bounds: None,
            focusable: false,
            focused: false,
            actions: Vec::new(),
            children: Vec::new(),
        };
        if let Some(v) = item.get(b"id") {
            n.name = text_of(v, "a node's \"id\" is not a text")?;
        }
        if let Some(v) = item.get(b"role") {
            n.role = role_value(&text_of(v, "a node's \"role\" is not a text")?);
        }
        if let Some(v) = item.get(b"name") {
            let s = text_of(v, "a node's \"name\" is not a text")?;
            if !s.is_empty() {
                n.label = Some(s);
            }
        }
        if let Some(v) = item.get(b"description") {
            let s = text_of(v, "a node's \"description\" is not a text")?;
            if !s.is_empty() {
                n.description = Some(s);
            }
        }
        if let Some(v) = item.get(b"focusable") {
            n.focusable = matches!(v, Value::Bool(true));
        }
        if let Some(v) = item.get(b"focused") {
            n.focused = matches!(v, Value::Bool(true));
        }
        if let Some(Value::Array(b)) = item.get(b"bounds") {
            // null bounds stay null: a magnifier told a thing is at 0,0 goes there
            if b.len() == 4 {
                let (x, y, w, h) = (num_of(&b[0]), num_of(&b[1]), num_of(&b[2]), num_of(&b[3]));
                n.bounds = Some(ffi::Rect { x0: x, y0: y, x1: x + w, y1: y + h });
            }
        }
        if let Some(Value::Array(acts)) = item.get(b"actions") {
            for a in acts {
                if let Value::Str(s) = a {
                    if let Some(av) = action_value(s) {
                        if n.actions.len() < 4 {
                            n.actions.push(av);
                        }
                    }
                }
            }
        }
        if let Some(Value::Array(kids)) = item.get(b"children") {
            for k in kids {
                n.children.push(text_of(k, "a child is not a text")?);
            }
        }
        nodes.push(n);
    }
    Ok(Tree { nodes })
}

/// A C text of these bytes: AccessKit reads it up to its first NUL.
fn c_text(bytes: &[u8]) -> Vec<u8> {
    let mut z = bytes.to_vec();
    z.push(0);
    z
}

/// buildUpdate: a fresh accesskit tree update from a stored tree; null for no tree or an empty one.
fn build_update(f: &Fns, tree: Option<&Tree>) -> *mut c_void {
    let Some(t) = tree else { return std::ptr::null_mut() };
    if t.nodes.is_empty() {
        return std::ptr::null_mut();
    }
    // SAFETY: an entry point of the loaded runtime, called with a count and a node id.
    let upd = unsafe { (f.tree_update_with_capacity_and_focus)(t.nodes.len(), t.focus_id()) };
    if upd.is_null() {
        return upd;
    }
    for n in &t.nodes {
        // SAFETY: an entry point of the loaded runtime; the role is one of the header's.
        let node = unsafe { (f.node_new)(n.role) };
        if node.is_null() {
            continue;
        }
        if let Some(s) = &n.label {
            let z = c_text(s);
            // SAFETY: node is the one made above; z is NUL-terminated and alive for the call (AccessKit copies it).
            unsafe { (f.node_set_label)(node, z.as_ptr().cast()) };
        }
        if let Some(s) = &n.description {
            let z = c_text(s);
            // SAFETY: as for the label.
            unsafe { (f.node_set_description)(node, z.as_ptr().cast()) };
        }
        if let Some(b) = n.bounds {
            // SAFETY: node is the one made above; the rect is passed by value as the header declares.
            unsafe { (f.node_set_bounds)(node, b) };
        }
        for kid in &n.children {
            if let Some(kid_id) = t.id_of(kid) {
                // SAFETY: node is the one made above.
                unsafe { (f.node_push_child)(node, kid_id) };
            }
        }
        for &a in &n.actions {
            // SAFETY: node is the one made above; the action is one of the header's.
            unsafe { (f.node_add_action)(node, a) };
        }
        if n.focusable {
            // SAFETY: as above -- focusable is an action in AccessKit's model.
            unsafe { (f.node_add_action)(node, ffi::ACTION_FOCUS) };
        }
        // SAFETY: upd and node are the ones made above; the update takes the node.
        unsafe { (f.tree_update_push_node)(upd, n.id, node) };
    }
    // SAFETY: an entry point of the loaded runtime, given the root's id.
    let tree = unsafe { (f.tree_new)(t.nodes[0].id) };
    if !tree.is_null() {
        // SAFETY: upd is the update made above; it takes the tree.
        unsafe { (f.tree_update_set_tree)(upd, tree) };
    }
    upd
}

// ---- the adapter ---------------------------------------------------------------------------------------------------------

fn make_id(slot: usize, generation: u32) -> i64 {
    (i64::from(generation) << 16) | i64::try_from(slot + 1).unwrap_or(i64::MAX)
}

/// slotOf: the live adapter this number names, or None.
fn slot_of(st: &State, id: i64) -> Option<usize> {
    if id <= 0 {
        return None;
    }
    let slot = usize::try_from((id & 0xffff) - 1).ok()?;
    let a = st.adapters.get(slot)?;
    if !a.live {
        return None;
    }
    let generation = u32::try_from(id >> 16).ok()?;
    if a.generation != generation {
        return None;
    }
    Some(slot)
}

/// The adapter number an activation handler is given, as AccessKit's userdata.
fn userdata_of(id: i64) -> *mut c_void {
    std::ptr::without_provenance_mut(usize::try_from(id).unwrap_or(0))
}

/// onActivate: a screen reader asked for the tree; the whole stored tree, counted.
unsafe extern "C" fn on_activate(userdata: *mut c_void) -> *mut c_void {
    let Ok(id) = i64::try_from(userdata.addr()) else { return std::ptr::null_mut() };
    let mut st = state();
    let Some(slot) = slot_of(&st, id) else { return std::ptr::null_mut() };
    let Some(f) = st.fns else { return std::ptr::null_mut() };
    let a = &mut st.adapters[slot];
    a.activations += 1;
    build_update(&f, a.tree.as_ref())
}

/// onAction: a request from a reader, not routed in G4b (dropped, as in the Zig).
unsafe extern "C" fn on_action(_request: *mut c_void, _userdata: *mut c_void) {}

/// stzenginea11yattach: an adapter on this native window (hidden, adapted, shown again); its number, or a negative
/// status. The number arrives as a double: below 0 is BAD_ARG; one no u64 holds, or a fraction, is refused.
pub fn attach(bits: f64) -> Result<i64, String> {
    if bits < 0.0 {
        return Ok(BAD_ARG);
    }
    if !bits.is_finite() || bits.fract() != 0.0 || bits >= 18_446_744_073_709_551_616.0 {
        return Err(format!("argument 1 is {bits}, not a window handle"));
    }
    let hwnd_bits: u64 = format!("{bits:.0}").parse().map_err(|_| format!("argument 1 is {bits}, not a window handle"))?;
    let (id, f) = {
        let mut st = state();
        let Some(f) = st.fns else { return Ok(UNAVAILABLE) };
        if hwnd_bits == 0 {
            return Ok(BAD_ARG);
        }
        let slot = st.adapters.iter().position(|a| !a.live).unwrap_or(st.adapters.len());
        if slot == st.adapters.len() {
            st.adapters.push(Adapter::default());
        }
        let a = &mut st.adapters[slot];
        let generation = a.generation.wrapping_add(1);
        *a = Adapter { live: true, generation, ..Adapter::default() };
        (make_id(slot, generation), f)
    };
    let Ok(addr) = usize::try_from(hwnd_bits) else { return Ok(BAD_ARG) };
    let hwnd: *mut c_void = std::ptr::with_exposed_provenance_mut(addr);
    // the lock is not held here: a screen reader may ask for the tree while the window is shown
    // SAFETY: ShowWindow takes any window handle and answers 0 for one that names no window.
    unsafe { ffi::ShowWindow(hwnd, ffi::SW_HIDE) };
    // SAFETY: an entry point of the loaded runtime; the handlers have the header's signatures and the userdata is a
    // number they look up, never a pointer.
    let handle = unsafe { (f.adapter_new)(hwnd, Some(on_activate), userdata_of(id), Some(on_action), std::ptr::null_mut()) };
    // SAFETY: as for SW_HIDE.
    unsafe { ffi::ShowWindow(hwnd, ffi::SW_SHOW) };
    let mut st = state();
    let Some(slot) = slot_of(&st, id) else { return Ok(REFUSED) };
    if handle.is_null() {
        st.adapters[slot].live = false;
        set_err(&mut st, "AccessKit refused the window handle");
        return Ok(REFUSED);
    }
    st.adapters[slot].handle = handle.expose_provenance();
    Ok(id)
}

/// stzenginea11yupdate: a tree handed over; OK, or BAD_ARG (no adapter, JSON that is no tree, or no nodes -- refused
/// rather than published, the previous tree kept).
pub fn update(id: i64, json_text: &[u8]) -> i64 {
    let (handle, f) = {
        let mut st = state();
        let Some(slot) = slot_of(&st, id) else { return BAD_ARG };
        let t = match parse_tree(json_text) {
            Ok(t) => t,
            Err(TreeError::Parse) => {
                set_err(&mut st, "the tree JSON did not parse");
                return BAD_ARG;
            }
            Err(TreeError::Shape(what)) => {
                set_err(&mut st, &format!("the tree JSON is not shaped as a tree: {what}"));
                return BAD_ARG;
            }
        };
        if t.nodes.is_empty() {
            set_err(&mut st, "the tree carried no nodes -- refused rather than published");
            return BAD_ARG;
        }
        st.adapters[slot].tree = Some(t);
        let Some(f) = st.fns else { return BAD_ARG };
        (st.adapters[slot].handle, f)
    };
    // the lock is not held: AccessKit calls on_activate from inside update_if_active when a reader is active
    let adapter: *mut c_void = std::ptr::with_exposed_provenance_mut(handle);
    // SAFETY: adapter is the live adapter made at attach; on_activate has the factory's signature.
    let ev = unsafe { (f.adapter_update_if_active)(adapter, Some(on_activate), userdata_of(id)) };
    if !ev.is_null() {
        // SAFETY: ev is the queue AccessKit just answered; raising it frees it.
        unsafe { (f.queued_events_raise)(ev) };
    }
    let mut st = state();
    if let Some(slot) = slot_of(&st, id) {
        st.adapters[slot].updates += 1;
    }
    OK
}

/// stzenginea11ydetach: the adapter freed; OK, or BAD_ARG.
pub fn detach(id: i64) -> i64 {
    let (handle, f) = {
        let mut st = state();
        let Some(slot) = slot_of(&st, id) else { return BAD_ARG };
        let f = st.fns;
        let a = &mut st.adapters[slot];
        let h = a.handle;
        a.handle = 0;
        a.tree = None;
        a.live = false;
        (h, f)
    };
    if let (true, Some(f)) = (handle != 0, f) {
        // SAFETY: the adapter made at attach, freed once: its slot forgot it above.
        unsafe { (f.adapter_free)(std::ptr::with_exposed_provenance_mut(handle)) };
    }
    OK
}

/// stzenginea11yislive: 1 while the number names an attached adapter.
pub fn is_live(id: i64) -> i32 {
    i32::from(slot_of(&state(), id).is_some())
}

/// stzenginea11ystats: [ updates, activations, nodes ], or an empty list for no adapter.
pub fn stats(id: i64) -> Vec<f64> {
    let st = state();
    let Some(slot) = slot_of(&st, id) else { return Vec::new() };
    let a = &st.adapters[slot];
    let nodes = a.tree.as_ref().map_or(0, |t| t.nodes.len());
    vec![count_f64(a.updates), count_f64(a.activations), count_f64(u64::try_from(nodes).unwrap_or(u64::MAX))]
}

/// A count as the double the Zig's @floatFromInt makes: its two 32-bit halves, so the double is exact below 2^53.
fn count_f64(n: u64) -> f64 {
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xffff_ffff).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}
