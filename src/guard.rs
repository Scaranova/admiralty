//! The daemon has no login. What it refuses instead: web pages of other sites (DNS rebinding, cross-site
//! forms and WebSockets), and fleet-hub calls that do not come from a ship this daemon started.

use crate::App;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::sync::Arc;

/// Header carrying the hub key; the key reaches the ships' hub through the environment only.
pub const HUB_HEADER: &str = "x-admiralty-hub";
pub const HUB_ENV: &str = "ADMIRALTY_HUB_KEY";

/// A fresh secret per daemon start.
pub fn new_key() -> String {
    let mut b = [0u8; 16];
    use std::io::Read;
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        // No /dev/urandom: time and address entropy, still unknown to a web page.
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let x = &b as *const _ as usize as u128;
        b = (t ^ x.rotate_left(64) ^ std::process::id() as u128).to_le_bytes();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_lowercase()
}

/// A Host header naming this machine: localhost, an IP address, or its own name. A domain name is refused,
/// which is what DNS rebinding needs.
pub fn host_ok(host: &str) -> bool {
    let h = host.trim().to_lowercase();
    let name = match h.rsplit_once(':') {
        Some((n, p)) if p.chars().all(|c| c.is_ascii_digit()) && !n.ends_with(':') => n.to_string(),
        _ => h.clone(),
    };
    let bare = name.trim_start_matches('[').trim_end_matches(']');
    if bare == "localhost" || bare.parse::<std::net::IpAddr>().is_ok() { return true; }
    let me = hostname();
    !me.is_empty() && (bare == me || bare == format!("{me}.local"))
}

/// A request sent by a page of another origin carries that origin: refused.
pub fn origin_ok(origin: Option<&str>, host: &str) -> bool {
    origin.is_none_or(|o| o.eq_ignore_ascii_case(&format!("http://{host}")))
}

fn no(why: &'static str) -> Response { (StatusCode::FORBIDDEN, why).into_response() }

pub async fn guard(State(app): State<Arc<App>>, req: Request<Body>, next: Next) -> Response {
    let hd = req.headers();
    let host = hd.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !host_ok(host) { return no("unknown host name: open Admiralty by this machine's address"); }
    if !origin_ok(hd.get(header::ORIGIN).and_then(|v| v.to_str().ok()), host) { return no("request from another site"); }
    let path = req.uri().path();
    if req.method() == Method::POST {
        // A cross-site form cannot send JSON without the browser asking first.
        let json = hd.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/json"));
        if !json { return no("JSON only"); }
    }
    if path.starts_with("/api/hub/") && hd.get(HUB_HEADER).and_then(|v| v.to_str().ok()) != Some(app.hub_key.as_str()) {
        return no("only the ships' hub may call this");
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_machine_is_a_host() {
        for h in ["127.0.0.1:7341", "localhost:7341", "192.168.1.20:7341", "[::1]:7341", "localhost"] { assert!(host_ok(h), "{h}"); }
        for h in ["evil.example:7341", "attacker.com", "127.0.0.1.nip.io:7341", ""] { assert!(!host_ok(h), "{h}"); }
    }

    #[test]
    fn another_origin_is_refused() {
        assert!(origin_ok(None, "127.0.0.1:7341"));
        assert!(origin_ok(Some("http://127.0.0.1:7341"), "127.0.0.1:7341"));
        assert!(!origin_ok(Some("http://evil.example"), "127.0.0.1:7341"));
        assert!(!origin_ok(Some("null"), "127.0.0.1:7341"));
    }
}
