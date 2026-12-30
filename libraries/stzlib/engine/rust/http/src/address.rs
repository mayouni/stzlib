//! Whether an address is one of the public internet, and which connections a request may make when it asks for public
//! addresses only (options `public=1` and `publicexcept=<host>:<port>`; RADAR-AGENTDOOR-01 (d)).
//!
//! A URL chosen by a stranger, or a redirect a public site answers, can name this machine, the local network or a
//! cloud's own service at 169.254.169.254. The address judged is the one connected to, after the name is resolved, so a
//! name that resolves differently a moment later gains nothing.
//!
//! Limits: a machine of the local network that has a global IPv6 address, and this machine's own public address, are
//! public here. A NAT64 network that uses a prefix of its own is not recognised. The name is looked up before the
//! address is judged. This file uses std only, so another crate can take it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The words of the refusal.
pub const NOT_PUBLIC: &str = "the address is not public";

/// The IPv4 ranges that are not the public internet: (first address, prefix length).
const PRIVATE_V4: [([u8; 4], u32); 15] = [
    ([0, 0, 0, 0], 8),       // this network
    ([10, 0, 0, 0], 8),      // private
    ([100, 64, 0, 0], 10),   // shared by a provider's customers
    ([127, 0, 0, 0], 8),     // this machine
    ([169, 254, 0, 0], 16),  // link-local, and the clouds' metadata service
    ([172, 16, 0, 0], 12),   // private
    ([192, 0, 0, 0], 24),    // protocol assignments
    ([192, 0, 2, 0], 24),    // documentation
    ([192, 88, 99, 0], 24),  // the former 6to4 relays
    ([192, 168, 0, 0], 16),  // private
    ([198, 18, 0, 0], 15),   // benchmarks
    ([198, 51, 100, 0], 24), // documentation
    ([203, 0, 113, 0], 24),  // documentation
    ([224, 0, 0, 0], 4),     // multicast
    ([240, 0, 0, 0], 4),     // reserved, and broadcast
];

fn public_v4(a: Ipv4Addr) -> bool {
    let n = u32::from(a);
    PRIVATE_V4.iter().all(|&(first, len)| (n ^ u32::from(Ipv4Addr::from(first))) >> (32 - len) != 0)
}

/// The IPv4 address made of two groups of an IPv6 one.
fn inner(hi: u16, lo: u16) -> Ipv4Addr {
    Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo))
}

fn public_v6(a: Ipv6Addr) -> bool {
    match a.segments() {
        // an IPv4 address written as IPv6 (::ffff:0:0/96), or reached through NAT64 (64:ff9b::/96): the inner one is judged
        [0, 0, 0, 0, 0, 0xffff, hi, lo] | [0x64, 0xff9b, 0, 0, 0, 0, hi, lo] => public_v4(inner(hi, lo)),
        // 6to4 carries its IPv4 address after the prefix
        [0x2002, hi, lo, ..] => public_v4(inner(hi, lo)),
        // protocol assignments, Teredo among them (2001::/23)
        [0x2001, 0..=0x01ff, ..] => false,
        // documentation (2001:db8::/32 and 3fff::/20)
        [0x2001, 0x0db8, ..] | [0x3fff, 0..=0x0fff, ..] => false,
        // the only block given out for the public internet (2000::/3)
        [first, ..] => first >> 13 == 1,
    }
}

/// TRUE for an address of the public internet.
pub fn is_public(a: &IpAddr) -> bool {
    match a {
        IpAddr::V4(v) => public_v4(*v),
        IpAddr::V6(v) => public_v6(*v),
    }
}

/// What a request said about the addresses it may reach, and whether it has left the place it was allowed.
#[derive(Default)]
pub struct Reach {
    public: bool,
    except: Option<(String, u16)>,
    left: bool,
}

impl Reach {
    /// `public=<v>`: 1 turns the rule on, and nothing turns it off again; anything but 0 and 1 is an error.
    pub fn set_public(&mut self, v: &[u8]) -> Result<(), &'static str> {
        match v {
            b"1" => self.public = true,
            b"0" => {}
            _ => return Err("the option public is 0 or 1"),
        }
        Ok(())
    }

    /// `publicexcept=<host>:<port>`, an IPv6 address in brackets: the one place that may be private. A second one is an
    /// error, and so is one without its port: the other ports of that machine are other services.
    pub fn set_except(&mut self, v: &[u8]) -> Result<(), &'static str> {
        const SHAPE: &str = "the option publicexcept is one host:port";
        if self.except.is_some() {
            return Err(SHAPE);
        }
        let text = std::str::from_utf8(v).map_err(|_| SHAPE)?;
        let (host, port) = text.rsplit_once(':').ok_or(SHAPE)?;
        let host = match host.strip_prefix('[') {
            Some(h) => h.strip_suffix(']').ok_or(SHAPE)?,
            None if host.contains(':') => return Err(SHAPE),
            None => host,
        };
        if host.is_empty() || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(SHAPE);
        }
        self.except = Some((host.to_string(), port.parse().map_err(|_| SHAPE)?));
        Ok(())
    }

    /// An exception with no rule to except from is a request that thinks itself protected.
    pub fn complete(&self) -> Result<(), &'static str> {
        if self.except.is_some() && !self.public { Err("the option publicexcept needs public=1") } else { Ok(()) }
    }

    /// TRUE when the request asked for public addresses only.
    pub fn asked(&self) -> bool {
        self.public
    }

    /// The next hop goes to this host and port: TRUE when its address must be public. The exception holds from the
    /// first hop until the request leaves that place, and never again: a public site could send it back with a path of
    /// its own.
    pub fn next(&mut self, host: &str, port: u16) -> bool {
        if !self.public {
            return false;
        }
        let at_home = self.except.as_ref().is_some_and(|(h, p)| *p == port && h.eq_ignore_ascii_case(host));
        if !at_home {
            self.left = true;
        }
        self.left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public(s: &str) -> bool {
        is_public(&s.parse().unwrap())
    }

    #[test]
    fn each_range_at_both_its_edges() {
        // (the address before, the first, the last, the address after); "" where the neighbour is not public either
        let edges = [
            ["", "0.0.0.0", "0.255.255.255", "1.0.0.0"],
            ["9.255.255.255", "10.0.0.0", "10.255.255.255", "11.0.0.0"],
            ["100.63.255.255", "100.64.0.0", "100.127.255.255", "100.128.0.0"],
            ["126.255.255.255", "127.0.0.0", "127.255.255.255", "128.0.0.0"],
            ["169.253.255.255", "169.254.0.0", "169.254.255.255", "169.255.0.0"],
            ["172.15.255.255", "172.16.0.0", "172.31.255.255", "172.32.0.0"],
            ["191.255.255.255", "192.0.0.0", "192.0.0.255", "192.0.1.0"],
            ["192.0.1.255", "192.0.2.0", "192.0.2.255", "192.0.3.0"],
            ["192.88.98.255", "192.88.99.0", "192.88.99.255", "192.88.100.0"],
            ["192.167.255.255", "192.168.0.0", "192.168.255.255", "192.169.0.0"],
            ["198.17.255.255", "198.18.0.0", "198.19.255.255", "198.20.0.0"],
            ["198.51.99.255", "198.51.100.0", "198.51.100.255", "198.51.101.0"],
            ["203.0.112.255", "203.0.113.0", "203.0.113.255", "203.0.114.0"],
            ["223.255.255.255", "224.0.0.0", "239.255.255.255", ""],
            ["", "240.0.0.0", "255.255.255.255", ""],
            ["", "::", "1fff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", "2000::"],
            ["2000:ffff:ffff:ffff:ffff:ffff:ffff:ffff", "2001::", "2001:1ff:ffff:ffff:ffff:ffff:ffff:ffff", "2001:200::"],
            ["2001:db7:ffff:ffff:ffff:ffff:ffff:ffff", "2001:db8::", "2001:db8:ffff:ffff:ffff:ffff:ffff:ffff", "2001:db9::"],
            ["3ffe:ffff:ffff:ffff:ffff:ffff:ffff:ffff", "3fff::", "3fff:fff:ffff:ffff:ffff:ffff:ffff:ffff", "3fff:1000::"],
            ["3fff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", "4000::", "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", ""],
        ];
        for [before, first, last, after] in edges {
            assert!(before.is_empty() || public(before), "{before}");
            assert!(!public(first), "{first}");
            assert!(!public(last), "{last}");
            assert!(after.is_empty() || public(after), "{after}");
        }
    }

    #[test]
    fn an_address_inside_an_address() {
        for (shape, close) in [("::ffff:", ""), ("64:ff9b::", "")] {
            assert!(public(&format!("{shape}8.8.8.8{close}")));
            assert!(!public(&format!("{shape}127.0.0.1{close}")));
            assert!(!public(&format!("{shape}169.254.169.254{close}")));
        }
        assert!(public("2002:808:808::1"));
        assert!(!public("2002:7f00:1::1"));
        assert!(!public("2002:c0a8:101::1"));
        for s in ["::1", "fe80::1", "fc00::1", "fd12:3456::1", "ff02::1", "64:ff9b:1::8.8.8.8"] {
            assert!(!public(s), "{s}");
        }
    }

    fn reach(public: &[u8], except: &[u8]) -> Reach {
        let mut r = Reach::default();
        r.set_public(public).unwrap();
        if !except.is_empty() {
            r.set_except(except).unwrap();
        }
        r.complete().unwrap();
        r
    }

    #[test]
    fn the_exception_ends_when_the_request_leaves() {
        let mut r = reach(b"1", b"Shop.Local:8080");
        assert!(!r.next("shop.local", 8080));
        assert!(!r.next("SHOP.local", 8080), "a redirect within the place");
        assert!(r.next("public.example", 443));
        assert!(r.next("shop.local", 8080), "sent back by a public site");
        let mut r = reach(b"1", b"shop.local:8080");
        assert!(r.next("shop.local", 8081), "another port is another service");
        assert!(r.next("shop.local", 8080));
        let mut r = reach(b"1", b"[::1]:80");
        assert!(!r.next("::1", 80));
        assert!(reach(b"1", b"").next("127.0.0.1", 80));
        assert!(!reach(b"0", b"").next("127.0.0.1", 80));
    }

    #[test]
    fn a_bad_option_is_an_error() {
        for v in [&b""[..], b"yes", b"2", b" 1", b"true"] {
            assert!(Reach::default().set_public(v).is_err());
        }
        for v in [&b""[..], b"shop.local", b":80", b"shop.local:", b"shop.local:x", b"shop.local:+80", b"shop.local:70000", b"::1:80", b"[::1:80", b"\xff:80"] {
            assert!(Reach::default().set_except(v).is_err(), "{v:?}");
        }
        let mut r = reach(b"1", b"a:1");
        assert!(r.set_except(b"b:2").is_err());
        r.set_public(b"0").unwrap();
        assert!(r.asked(), "a later line does not turn the rule off");
        let mut r = Reach::default();
        r.set_except(b"a:1").unwrap();
        assert!(r.complete().is_err());
    }
}
