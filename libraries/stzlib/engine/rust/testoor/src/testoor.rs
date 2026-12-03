//! The 14 names of the testoor group, as ring_bridge_testoor.zig at stzlib 9f08c4dec answers them.
//!
//! The group is ported in five units (TESTOOR-SPLIT-01). Every name is registered from unit T1, in the Reg table's
//! order; a name whose unit is not yet ported refuses with "<name>: not ported until unit T<n>". Ported in T1: world,
//! nodeslot, nodehit, nodehitid, nodes, routes, routesprose; in T2: property; in T3: impact; in T4: verdict. To come:
//! runjson, runprose, runexit and tourprose (T5).
//!
//! The world of one tour and the node counters are kept per thread, as the Zig keeps them (`threadlocal`): Haro keeps
//! one of each per virtual machine, and they live in the engine, never in a Haro object.

use crate::api;
use crate::clock::World;
use crate::counters::Counters;
use crate::text::Buf;
use std::cell::RefCell;

thread_local! {
    static WORLD: RefCell<World> = RefCell::new(World::default());
    static NODES: RefCell<Counters> = RefCell::new(Counters::default());
}

/// The node counters of this thread, for the hand-written natives.
pub fn with_nodes<R>(f: impl FnOnce(&mut Counters) -> R) -> R {
    NODES.with(|n| f(&mut n.borrow_mut()))
}

fn not_ported(unit: &str) -> String {
    format!("not ported until unit {unit}")
}

// ---- T1 ------------------------------------------------------------------------------------------------------------

/// world(operation, text, a, b): the seed, the stepped clock and the weather of this thread's tour (testoor_clock.zig)
pub fn world(op: &[u8], text: &[u8], na: f64, nb: f64) -> Result<Vec<u8>, String> {
    WORLD.with(|w| crate::clock::call(&mut w.borrow_mut(), op, text, na, nb))
        .ok_or_else(|| String::from("Testoor: unknown world operation"))
}

/// nodeslot(id): the slot of a node, registering it; 0 when the id cannot be a node line's
pub fn node_slot(id: &[u8]) -> u32 {
    with_nodes(|n| n.slot(id))
}

/// nodes(operation, text): report, registered, get (the count of the id in text) or reset
pub fn nodes(op: &[u8], text: &[u8]) -> Result<Vec<u8>, String> {
    with_nodes(|n| match op {
        b"report" => {
            let mut b = Buf::new();
            n.report(&mut b);
            Ok(b.done())
        }
        b"registered" => Ok(n.registered().to_string().into_bytes()),
        b"get" => Ok(n.count(text).to_string().into_bytes()),
        b"reset" => {
            n.reset();
            Ok(b"1".to_vec())
        }
        _ => Err(String::from("Testoor: unknown nodes operation")),
    })
}

pub fn routes(request: &[u8]) -> Result<Vec<u8>, String> {
    api::routes_json(request).map_err(|e| e.message())
}

pub fn routes_prose(request: &[u8]) -> Result<Vec<u8>, String> {
    api::routes_prose(request).map_err(|e| e.message())
}

// ---- T2 ------------------------------------------------------------------------------------------------------------

/// property(request): the inputs of a domain, the shrink candidates of a failing input, or a record's line
pub fn property(request: &[u8]) -> Result<Vec<u8>, String> {
    api::property_json(request).map_err(|e| e.message())
}

// ---- T3 ------------------------------------------------------------------------------------------------------------

/// impact(request): which tours a change obliges to walk again, over the program's own graph
pub fn impact(request: &[u8]) -> Result<Vec<u8>, String> {
    api::impact_json(request).map_err(|e| e.message())
}

// ---- T4 ------------------------------------------------------------------------------------------------------------

/// verdict(request): the whole judgement of one walked tour, as the logbook writes it
pub fn verdict(request: &[u8]) -> Result<Vec<u8>, String> {
    api::verdict_json(request).map_err(|e| e.message())
}

// ---- T5, not yet ported ----------------------------------------------------------------------------------------------

pub fn run_json(_request: &[u8]) -> Result<Vec<u8>, String> {
    Err(not_ported("T5"))
}

pub fn run_prose(_request: &[u8]) -> Result<Vec<u8>, String> {
    Err(not_ported("T5"))
}

pub fn run_exit(_request: &[u8]) -> Result<i64, String> {
    Err(not_ported("T5"))
}

pub fn tour_prose(_request: &[u8]) -> Result<Vec<u8>, String> {
    Err(not_ported("T5"))
}
