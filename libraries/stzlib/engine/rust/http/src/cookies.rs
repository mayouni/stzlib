//! The cookie engine the `cookiefile` and `cookiejar` options turn on, as libcurl's does for curlcore.zig: cookies are
//! read from the file at the start of a request, sent to the hosts and paths they match, taken from every Set-Cookie
//! of the request's answers (a redirect's included), and written to the jar when the request ends. The file is the
//! Netscape cookie file libcurl reads and writes: one cookie per line, seven fields separated by TABs -- domain,
//! whether subdomains match, path, secure, expiry (seconds since 1970, 0 for a session cookie), name, value -- and
//! "#HttpOnly_" before the domain of an HttpOnly cookie.

use std::io::Write;

#[derive(Clone)]
pub struct Cookie {
    /// lower case, with no leading dot
    domain: String,
    tailmatch: bool,
    path: String,
    secure: bool,
    /// seconds since 1970; 0: a session cookie
    expires: i64,
    name: String,
    value: String,
    httponly: bool,
}

#[derive(Default)]
pub struct Jar {
    cookies: Vec<Cookie>,
}

/// Seconds since 1970 on the wall clock: what an expiry is compared with.
pub fn now_secs() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A cookie date ("Wed, 21 Oct 2015 07:28:00 GMT", with dashes or spaces) in seconds since 1970.
fn parse_date(s: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (mut day, mut month, mut year, mut hms) = (None, None, None, None);
    for tok in s.split(|c: char| c == ' ' || c == ',' || c == '-' || c == '\t').filter(|t| !t.is_empty()) {
        let low = tok.to_ascii_lowercase();
        if let Some(m) = MONTHS.iter().position(|mm| low.starts_with(mm)) {
            if month.is_none() {
                month = Some(i64::try_from(m).ok()? + 1);
                continue;
            }
        }
        if tok.contains(':') {
            let mut it = tok.split(':').map(|p| p.parse::<i64>().ok());
            if let (Some(Some(h)), Some(Some(mi)), Some(Some(se))) = (it.next(), it.next(), it.next()) {
                hms = Some((h, mi, se));
            }
            continue;
        }
        if tok.bytes().all(|b| b.is_ascii_digit()) {
            let v: i64 = tok.parse().ok()?;
            if tok.len() <= 2 && day.is_none() {
                day = Some(v);
            } else if year.is_none() {
                year = Some(if tok.len() <= 2 { if v < 70 { 2000 + v } else { 1900 + v } } else { v });
            }
        }
    }
    let (h, mi, se) = hms.unwrap_or((0, 0, 0));
    let days = days_from_civil(year?, month?, day?);
    Some(days * 86_400 + h * 3_600 + mi * 60 + se)
}

fn domain_match(host: &str, domain: &str) -> bool {
    host == domain || (host.len() > domain.len() && host.ends_with(domain) && host[..host.len() - domain.len()].ends_with('.'))
}

fn path_match(req: &str, cookie: &str) -> bool {
    if req == cookie {
        return true;
    }
    req.starts_with(cookie) && (cookie.ends_with('/') || req[cookie.len()..].starts_with('/'))
}

/// The default path of a cookie: the request path up to its last /, or / when that is empty.
fn default_path(req_path: &str) -> String {
    let p = req_path.split('?').next().unwrap_or("/");
    match p.rfind('/') {
        Some(0) | None => String::from("/"),
        Some(i) => p[..i].to_string(),
    }
}

impl Jar {
    /// The cookies of a Netscape cookie file; an empty jar when it cannot be read.
    pub fn load(path: &str) -> Jar {
        let mut jar = Jar::default();
        let Ok(bytes) = std::fs::read(path) else { return jar };
        let text = String::from_utf8_lossy(&bytes);
        let now = now_secs();
        for raw in text.lines() {
            let mut line = raw.trim_end_matches('\r');
            let mut httponly = false;
            if let Some(rest) = line.strip_prefix("#HttpOnly_") {
                line = rest;
                httponly = true;
            } else if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 6 {
                continue;
            }
            let domain = f[0].trim_start_matches('.').to_ascii_lowercase();
            let expires = f[4].parse::<i64>().unwrap_or(0);
            if expires != 0 && expires <= now {
                continue;
            }
            jar.put(Cookie {
                domain,
                tailmatch: f[1].eq_ignore_ascii_case("TRUE"),
                path: f[2].to_string(),
                secure: f[3].eq_ignore_ascii_case("TRUE"),
                expires,
                name: f[5].to_string(),
                value: f.get(6).map(|v| v.to_string()).unwrap_or_default(),
                httponly,
            });
        }
        jar
    }

    fn put(&mut self, c: Cookie) {
        self.cookies.retain(|o| !(o.name == c.name && o.domain == c.domain && o.path == c.path));
        self.cookies.push(c);
    }

    /// The Cookie header value for a request, or None when no cookie matches.
    pub fn header(&self, host: &str, path: &str, secure: bool) -> Option<String> {
        let host = host.to_ascii_lowercase();
        let now = now_secs();
        let mut matched: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|c| c.expires == 0 || c.expires > now)
            .filter(|c| if c.tailmatch { domain_match(&host, &c.domain) } else { host == c.domain })
            .filter(|c| path_match(path.split('?').next().unwrap_or("/"), &c.path))
            .filter(|c| !c.secure || secure)
            .collect();
        if matched.is_empty() {
            return None;
        }
        // the longest path first, as libcurl sorts them
        matched.sort_by(|a, b| b.path.len().cmp(&a.path.len()));
        Some(matched.iter().map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; "))
    }

    /// Takes one Set-Cookie value received from `host` for the request path `req_path`.
    pub fn take_set_cookie(&mut self, value: &[u8], host: &str, req_path: &str) {
        let text = String::from_utf8_lossy(value);
        let mut parts = text.split(';');
        let Some(first) = parts.next() else { return };
        let Some((name, val)) = first.split_once('=') else { return };
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let host = host.to_ascii_lowercase();
        let mut c = Cookie {
            domain: host.clone(),
            tailmatch: false,
            path: default_path(req_path),
            secure: false,
            expires: 0,
            name: name.to_string(),
            value: val.trim().to_string(),
            httponly: false,
        };
        let mut delete = false;
        let now = now_secs();
        for attr in parts {
            let (k, v) = match attr.split_once('=') {
                Some((k, v)) => (k.trim(), v.trim()),
                None => (attr.trim(), ""),
            };
            match k.to_ascii_lowercase().as_str() {
                "domain" => {
                    let d = v.trim_start_matches('.').to_ascii_lowercase();
                    if d.is_empty() {
                        continue;
                    }
                    if !domain_match(&host, &d) {
                        return;
                    }
                    c.domain = d;
                    c.tailmatch = true;
                }
                "path" => {
                    if v.starts_with('/') {
                        c.path = v.to_string();
                    }
                }
                "secure" => c.secure = true,
                "httponly" => c.httponly = true,
                "max-age" => {
                    if let Ok(secs) = v.parse::<i64>() {
                        if secs <= 0 {
                            delete = true;
                        } else {
                            c.expires = now.saturating_add(secs);
                        }
                    }
                }
                "expires" => {
                    if c.expires == 0 && !delete {
                        if let Some(t) = parse_date(v) {
                            if t <= now {
                                delete = true;
                            } else {
                                c.expires = t;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if delete {
            self.cookies.retain(|o| !(o.name == c.name && o.domain == c.domain && o.path == c.path));
            return;
        }
        self.put(c);
    }

    /// Writes the jar as a Netscape cookie file.
    pub fn save(&self, path: &str) -> std::io::Result<()> {
        let mut out = String::from(
            "# Netscape HTTP Cookie File\n# Written by Softanza's HTTP client: the cookie file format libcurl reads and writes.\n\n",
        );
        for c in &self.cookies {
            out.push_str(&format!(
                "{}{}{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                if c.httponly { "#HttpOnly_" } else { "" },
                if c.tailmatch { "." } else { "" },
                c.domain,
                if c.tailmatch { "TRUE" } else { "FALSE" },
                c.path,
                if c.secure { "TRUE" } else { "FALSE" },
                c.expires,
                c.name,
                c.value
            ));
        }
        let mut f = std::fs::File::create(path)?;
        f.write_all(out.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::{Jar, parse_date};

    #[test]
    fn a_cookie_round_trips_through_the_file() {
        let mut jar = Jar::default();
        jar.take_set_cookie(b"sid=abc123", "127.0.0.1", "/setcookie");
        assert_eq!(jar.header("127.0.0.1", "/checkcookie", false).as_deref(), Some("sid=abc123"));
        assert_eq!(jar.header("127.0.0.2", "/checkcookie", false), None);
        let dir = std::env::temp_dir().join(format!("stz_http_cookie_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("jar.txt");
        jar.save(p.to_str().unwrap()).unwrap();
        let back = Jar::load(p.to_str().unwrap());
        assert_eq!(back.header("127.0.0.1", "/x", false).as_deref(), Some("sid=abc123"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dates_read_as_seconds() {
        assert_eq!(parse_date("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1_445_412_480));
        assert_eq!(parse_date("Thu, 01-Jan-1970 00:00:10 GMT"), Some(10));
    }
}
