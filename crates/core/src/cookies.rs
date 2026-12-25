//! Hands cookies from one engine to the other when the browser switches.
//!
//! The file holds live sign-ins, so it is encrypted for the current Windows user, read once, and
//! deleted before its contents are used.

use std::fs;
use std::io;

use serde::{Deserialize, Serialize};

use crate::engine::EngineKind;
use crate::platform;
use crate::store::{Store, write_atomic};

const FILE: &str = "handover.bin";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SameSite {
    None,
    Lax,
    Strict,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Starts with a dot if subdomains may read the cookie too.
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<SameSite>,
    /// Seconds since 1970. `None` for a cookie that ends with the session.
    pub expires: Option<f64>,
}

/// Leaves the value out, so that a sign-in never lands in a log.
impl std::fmt::Debug for Cookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cookie({} on {})", self.name, self.domain)
    }
}

#[derive(Serialize, Deserialize)]
struct Handover {
    to: EngineKind,
    cookies: Vec<Cookie>,
}

pub fn write(store: &Store, to: EngineKind, cookies: Vec<Cookie>) -> io::Result<()> {
    let bytes = serde_json::to_vec(&Handover { to, cookies })?;
    write_atomic(&store.path(FILE), &platform::protect(&bytes)?)
}

/// Returns the cookies left for `engine`, if any. The file is gone afterwards either way.
pub fn take(store: &Store, engine: EngineKind) -> Vec<Cookie> {
    let path = store.path(FILE);
    let Ok(bytes) = fs::read(&path) else {
        return Vec::new();
    };
    if let Err(error) = fs::remove_file(&path) {
        log::error!("could not delete the cookie handover: {error}");
    }
    let handover = platform::unprotect(&bytes)
        .and_then(|bytes| serde_json::from_slice::<Handover>(&bytes).map_err(io::Error::from));
    match handover {
        Ok(handover) if handover.to == engine => handover.cookies,
        Ok(_) => Vec::new(),
        Err(error) => {
            log::error!("could not read the cookie handover: {error}");
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temporary_store;

    fn cookie() -> Cookie {
        Cookie {
            name: "SID".into(),
            value: "secret".into(),
            domain: ".example.com".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: Some(SameSite::Lax),
            expires: Some(4e9),
        }
    }

    #[test]
    fn is_read_once() {
        let store = temporary_store("handover");
        write(&store, EngineKind::Servo, vec![cookie()]).unwrap();
        assert_eq!(take(&store, EngineKind::Servo), vec![cookie()]);
        assert!(take(&store, EngineKind::Servo).is_empty());
    }

    #[test]
    fn is_dropped_by_the_wrong_engine() {
        let store = temporary_store("handover-wrong");
        write(&store, EngineKind::Servo, vec![cookie()]).unwrap();
        assert!(take(&store, EngineKind::WebView2).is_empty());
        assert!(take(&store, EngineKind::Servo).is_empty());
    }

    #[test]
    fn debug_output_hides_the_value() {
        assert!(!format!("{:?}", cookie()).contains("secret"));
    }
}
