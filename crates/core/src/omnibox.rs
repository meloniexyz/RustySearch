//! Decides whether what was typed in the address bar is an address or a search.

use std::net::IpAddr;
use std::path::Path;

use url::Url;

use crate::store::SearchEngine;

pub fn resolve(input: &str, search: SearchEngine) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if let Some(url) = as_address(input) {
        return Some(url.into());
    }
    let mut url = Url::parse(search.query_url()).expect("built-in search address is valid");
    url.query_pairs_mut().append_pair("q", input);
    Some(url.into())
}

fn as_address(input: &str) -> Option<Url> {
    let path = Path::new(input);
    if path.is_absolute() && path.is_file() {
        return Url::from_file_path(path).ok();
    }
    if input.contains(char::is_whitespace) {
        return None;
    }
    if let Ok(url) = Url::parse(input)
        && matches!(url.scheme(), "http" | "https" | "file" | "about")
    {
        return Some(url);
    }

    // Everything up to the first slash, question mark or hash decides.
    let authority = input.split(['/', '?', '#']).next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => (host, true),
        Some(_) if !authority.starts_with('[') => return None,
        _ => (authority, false),
    };
    let ip = host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok();
    let local = host.eq_ignore_ascii_case("localhost");
    if !(ip || local || port && !host.is_empty() || looks_like_domain(host)) {
        return None;
    }
    let scheme = if ip || local { "http" } else { "https" };
    Url::parse(&format!("{scheme}://{input}")).ok()
}

fn looks_like_domain(host: &str) -> bool {
    let Some((name, ending)) = host.trim_end_matches('.').rsplit_once('.') else {
        return false;
    };
    !name.is_empty()
        && name.split('.').all(|label| !label.is_empty())
        && ending.chars().count() >= 2
        && ending.chars().all(|c| c.is_alphabetic() || c == '-')
}

/// The site name shown for a page, without `www.`.
pub fn site(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(host.strip_prefix("www.").unwrap_or(host).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(input: &str) -> String {
        resolve(input, SearchEngine::Google).unwrap()
    }

    #[test]
    fn addresses() {
        assert_eq!(go("youtube.com"), "https://youtube.com/");
        assert_eq!(go("youtube.com/watch?v=1"), "https://youtube.com/watch?v=1");
        assert_eq!(go("  http://example.com "), "http://example.com/");
        assert_eq!(go("localhost:8080/x"), "http://localhost:8080/x");
        assert_eq!(go("192.168.1.1"), "http://192.168.1.1/");
        assert_eq!(go("[::1]:3000"), "http://[::1]:3000/");
        assert_eq!(go("nas:5000"), "https://nas:5000/");
    }

    #[test]
    fn files() {
        let program = std::env::current_exe().unwrap();
        let address = go(program.to_str().unwrap());
        assert!(address.starts_with("file:///"), "{address}");
        assert_eq!(Url::parse(&address).unwrap().to_file_path(), Ok(program));
    }

    #[test]
    fn searches() {
        assert_eq!(
            go("rust browser"),
            "https://www.google.com/search?q=rust+browser"
        );
        assert_eq!(
            go("what is node.js"),
            "https://www.google.com/search?q=what+is+node.js"
        );
        assert_eq!(go("1.5"), "https://www.google.com/search?q=1.5");
        assert_eq!(go("c++"), "https://www.google.com/search?q=c%2B%2B");
        assert_eq!(
            go("note:this"),
            "https://www.google.com/search?q=note%3Athis"
        );
        assert!(go("javascript:alert(1)").starts_with("https://www.google.com/search"));
        assert_eq!(resolve("  ", SearchEngine::Google), None);
    }

    #[test]
    fn site_names() {
        assert_eq!(
            site("https://www.youtube.com/watch").as_deref(),
            Some("youtube.com")
        );
        assert_eq!(site("about:blank"), None);
    }
}
