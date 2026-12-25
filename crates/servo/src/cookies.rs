//! Translates between RustySearch's cookies and Servo's.
//!
//! Servo's API can only list cookies one address at a time, which would miss those limited to a
//! subdomain or a path. Servo writes its whole cookie jar to disk when it shuts down, so the
//! export reads that file.

use std::path::Path;
use std::time::{Duration, SystemTime};

use cookie::time::OffsetDateTime;
use rustysearch_core::{Cookie, SameSite};
use serde::Deserialize;
use servo::SiteDataManager;
use url::Url;

pub const JAR: &str = "cookie_jar.json";

#[derive(Deserialize)]
struct Jar {
    cookies_map: std::collections::HashMap<String, Vec<Entry>>,
}

#[derive(Deserialize)]
struct Entry {
    /// In the form of a `Set-Cookie` header.
    cookie: String,
    host_only: bool,
    expiry_time: Option<SystemTime>,
}

pub fn read_jar(folder: &Path) -> std::io::Result<Vec<Cookie>> {
    let jar: Jar = serde_json::from_slice(&std::fs::read(folder.join(JAR))?)?;
    let now = SystemTime::now();
    Ok(jar
        .cookies_map
        .into_values()
        .flatten()
        .filter(|entry| entry.expiry_time.is_none_or(|expiry| expiry > now))
        .filter_map(from_entry)
        .collect())
}

fn from_entry(entry: Entry) -> Option<Cookie> {
    let cookie = cookie::Cookie::parse(entry.cookie).ok()?;
    let host = cookie.domain()?.trim_start_matches('.');
    Some(Cookie {
        name: cookie.name().to_owned(),
        value: cookie.value().to_owned(),
        domain: if entry.host_only {
            host.to_owned()
        } else {
            format!(".{host}")
        },
        path: cookie.path().unwrap_or("/").to_owned(),
        secure: cookie.secure().unwrap_or(false),
        http_only: cookie.http_only().unwrap_or(false),
        same_site: cookie.same_site().map(|same_site| match same_site {
            cookie::SameSite::None => SameSite::None,
            cookie::SameSite::Lax => SameSite::Lax,
            cookie::SameSite::Strict => SameSite::Strict,
        }),
        expires: entry
            .expiry_time
            .and_then(|expiry| expiry.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|since| since.as_secs_f64()),
    })
}

/// Replaces everything in Servo's jar, so that signing out in the other engine counts here too.
pub fn import(manager: &SiteDataManager, cookies: Vec<Cookie>) {
    manager.clear_cookies(None);
    for cookie in cookies {
        let Some((url, cookie)) = to_servo(cookie) else {
            continue;
        };
        manager.set_cookie_for_url(url, cookie, None);
    }
}

/// Returns the cookie, and an address that is allowed to set it.
fn to_servo(from: Cookie) -> Option<(Url, cookie::Cookie<'static>)> {
    let host = from.domain.trim_start_matches('.');
    let scheme = if from.secure { "https" } else { "http" };
    let url = Url::parse(&format!("{scheme}://{host}{}", from.path)).ok()?;

    let mut cookie = cookie::Cookie::build((from.name, from.value))
        .path(from.path)
        .secure(from.secure)
        .http_only(from.http_only);
    // Without a domain, Servo limits the cookie to exactly this host.
    if from.domain.starts_with('.') {
        cookie = cookie.domain(host.to_owned());
    }
    if let Some(same_site) = from.same_site {
        cookie = cookie.same_site(match same_site {
            SameSite::None => cookie::SameSite::None,
            SameSite::Lax => cookie::SameSite::Lax,
            SameSite::Strict => cookie::SameSite::Strict,
        });
    }
    if let Some(expires) = from.expires {
        let time = SystemTime::UNIX_EPOCH + Duration::try_from_secs_f64(expires).ok()?;
        cookie = cookie.expires(OffsetDateTime::from(time));
    }
    Some((url, cookie.build()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(domain: &str) -> Cookie {
        Cookie {
            name: "SID".into(),
            value: "a=b".into(),
            domain: domain.into(),
            path: "/mail".into(),
            secure: true,
            http_only: true,
            same_site: Some(SameSite::None),
            expires: Some(4_000_000_000.0),
        }
    }

    #[test]
    fn keeps_the_difference_between_host_and_domain_cookies() {
        let (url, sent) = to_servo(cookie(".example.com")).unwrap();
        assert_eq!(url.as_str(), "https://example.com/mail");
        assert_eq!(sent.domain(), Some("example.com"));
        let (_, sent) = to_servo(cookie("www.example.com")).unwrap();
        assert_eq!(sent.domain(), None);
    }

    #[test]
    fn reads_what_servo_writes() {
        let folder = std::env::temp_dir().join(format!("rustysearch-jar-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let entry = |host_only: bool, seconds: u64| {
            serde_json::json!({
                "cookie": "SID=a=b; HttpOnly; SameSite=None; Secure; Path=/mail; Domain=example.com",
                "host_only": host_only,
                "persistent": true,
                "expiry_time": { "secs_since_epoch": seconds, "nanos_since_epoch": 0 },
            })
        };
        let jar = serde_json::json!({
            "version": 1,
            "max_per_host": 150,
            "cookies_map": { "example.com": [entry(false, 4_000_000_000), entry(true, 1)] },
        });
        std::fs::write(folder.join(JAR), jar.to_string()).unwrap();
        // The second entry has expired.
        assert_eq!(read_jar(&folder).unwrap(), [cookie(".example.com")]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
