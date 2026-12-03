//! The text-in, text-out surface, ported from `engine/src/testoor_api.zig` at stzlib 9f08c4dec: a request is a JSON
//! document, an answer is the bytes the reference would have written. Unit T1 carries the route join's two calls, unit
//! T2 the property's operations.

use crate::json::{self, Value};
use crate::property;
use crate::routes::{self, Finding, Item, Map, Untouched, Walk};
use crate::text::Buf;

/// Why a request is refused, with the text ring_bridge_testoor.zig's `raise` gives each.
#[derive(Debug)]
pub enum Error {
    BadRequest,
    BadJson,
    BadDomain,
    OutOfMemory,
}

impl Error {
    pub fn message(&self) -> String {
        String::from(match self {
            Error::BadRequest => "Testoor: the request is missing a field the core reads",
            Error::BadJson => "Testoor: the request is not a JSON document",
            Error::BadDomain => "Testoor: the domain cannot be read, or the input is not one of its values",
            Error::OutOfMemory => "Testoor: out of memory",
        })
    }
}

impl From<json::BadJson> for Error {
    fn from(_: json::BadJson) -> Error {
        Error::BadJson
    }
}

fn field<'a>(v: Value<'a>, key: &[u8]) -> Result<Value<'a>, Error> {
    v.get(key).ok_or(Error::BadRequest)
}

/// {"items":[{id,status,line,label}],"walks":[{id,file,stop,line}],"untouched":[{class,line,method,file}],
///  "court":[{rule,severity,where,message}]} -- what the face read and what its court said
fn read_routes(request: &[u8]) -> Result<Map, Error> {
    let doc = json::parse(request)?;
    let req = doc.root();
    let mut m = Map::default();
    if let Some(v) = req.get(b"items") {
        for x in v.items() {
            m.items.push(Item {
                id: field(x, b"id")?.str_().to_vec(),
                status: field(x, b"status")?.str_().to_vec(),
                line: field(x, b"line")?.int_(),
                label: field(x, b"label")?.str_().to_vec(),
            });
        }
    }
    if let Some(v) = req.get(b"walks") {
        for x in v.items() {
            m.walks.push(Walk {
                id: field(x, b"id")?.str_().to_vec(),
                file: field(x, b"file")?.str_().to_vec(),
                stop: field(x, b"stop")?.str_().to_vec(),
                line: field(x, b"line")?.int_(),
            });
        }
    }
    if let Some(v) = req.get(b"untouched") {
        for x in v.items() {
            m.untouched.push(Untouched {
                class: field(x, b"class")?.str_().to_vec(),
                line: field(x, b"line")?.int_(),
                method: field(x, b"method")?.str_().to_vec(),
                file: field(x, b"file")?.str_().to_vec(),
            });
        }
    }
    if let Some(v) = req.get(b"court") {
        for x in v.items() {
            m.court.push(Finding {
                rule: field(x, b"rule")?.str_().to_vec(),
                severity: field(x, b"severity")?.str_().to_vec(),
                where_: field(x, b"where")?.str_().to_vec(),
                message: field(x, b"message")?.str_().to_vec(),
            });
        }
    }
    Ok(m)
}

pub fn routes_json(request: &[u8]) -> Result<Vec<u8>, Error> {
    let m = read_routes(request)?;
    let mut b = Buf::new();
    routes::json(&mut b, &m);
    Ok(b.done())
}

/// The three operations a face asks of a property (protocol 3 section 4): the inputs of a domain, the candidates that
/// shrink a failing input, and the canonical line of a record. {"op":"inputs"|"shrink"|"line", ...} in, JSON or a
/// line out.
pub fn property_json(request: &[u8]) -> Result<Vec<u8>, Error> {
    let doc = json::parse(request)?;
    property::op(doc.root()).map_err(|e| match e {
        property::OpError::BadRequest => Error::BadRequest,
        property::OpError::BadDomain => Error::BadDomain,
        property::OpError::OutOfMemory => Error::OutOfMemory,
    })
}

pub fn routes_prose(request: &[u8]) -> Result<Vec<u8>, Error> {
    let m = read_routes(request)?;
    let mut b = Buf::new();
    routes::prose(&mut b, &m);
    Ok(b.done())
}
