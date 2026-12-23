//! A short built-in list of ad and tracking hosts.
//!
//! Full filter lists cost tens of megabytes of memory once parsed. This list covers the networks
//! that appear on most sites, and costs almost nothing.

use url::Url;

/// Every subdomain of these is blocked too.
pub const DOMAINS: &[&str] = &[
    "2mdn.net",
    "3lift.com",
    "adform.net",
    "adnxs.com",
    "adroll.com",
    "ads-twitter.com",
    "adsafeprotected.com",
    "adsrvr.org",
    "advertising.com",
    "amazon-adsystem.com",
    "amplitude.com",
    "analytics.tiktok.com",
    "app-measurement.com",
    "bat.bing.com",
    "bidswitch.net",
    "bluekai.com",
    "casalemedia.com",
    "chartbeat.com",
    "chartbeat.net",
    "clarity.ms",
    "contextweb.com",
    "criteo.com",
    "criteo.net",
    "crwdcntrl.net",
    "demdex.net",
    "doubleclick.net",
    "doubleverify.com",
    "everesttech.net",
    "exelator.com",
    "fullstory.com",
    "google-analytics.com",
    "googleadservices.com",
    "googlesyndication.com",
    "hotjar.com",
    "hotjar.io",
    "id5-sync.com",
    "indexww.com",
    "krxd.net",
    "liadm.com",
    "mathtag.com",
    "mc.yandex.ru",
    "media.net",
    "mixpanel.com",
    "moatads.com",
    "mouseflow.com",
    "nr-data.net",
    "omnitagjs.com",
    "omtrdc.net",
    "openx.net",
    "outbrain.com",
    "popads.net",
    "propellerads.com",
    "pubmatic.com",
    "quantcount.com",
    "quantserve.com",
    "rlcdn.com",
    "rubiconproject.com",
    "scorecardresearch.com",
    "sharethrough.com",
    "smartadserver.com",
    "taboola.com",
    "tapad.com",
    "teads.tv",
    "yieldmo.com",
    "zedo.com",
];

/// Whether a page may not make this request. Both are full addresses.
pub fn blocks(page: &str, request: &str) -> bool {
    let host = |url: &str| Some(Url::parse(url).ok()?.host_str()?.to_owned());
    let exempt = host(page).is_some_and(|host| is_exempt_page(&host) || is_blocked(&host));
    !exempt && host(request).is_some_and(|host| is_blocked(&host))
}

fn is_blocked(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    DOMAINS.iter().any(|domain| matches_domain(&host, domain))
}

/// Pages that are left alone. YouTube can refuse to play videos when it notices blocked ads, and Google
/// needs its own ad hosts for some sign-in checks.
fn is_exempt_page(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    ["youtube.com", "youtube-nocookie.com", "accounts.google.com"]
        .iter()
        .any(|domain| matches_domain(&host, domain))
}

fn matches_domain(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_domains_and_subdomains_only() {
        assert!(is_blocked("doubleclick.net"));
        assert!(is_blocked("Ad.DoubleClick.net"));
        assert!(!is_blocked("notdoubleclick.net"));
        assert!(!is_blocked("doubleclick.net.example.com"));
        assert!(!is_blocked("www.bing.com"));
    }

    #[test]
    fn a_listed_site_still_works_when_visited() {
        let ad = "https://ad.doubleclick.net/x.js";
        assert!(blocks("https://example.com/", ad));
        assert!(blocks("about:blank", ad));
        assert!(!blocks("https://www.youtube.com/watch", ad));
        assert!(!blocks(
            "https://mixpanel.com/",
            "https://mixpanel.com/app.js"
        ));
        assert!(!blocks(
            "https://example.com/",
            "https://example.com/doubleclick.net"
        ));
    }

    #[test]
    fn youtube_is_exempt() {
        assert!(is_exempt_page("www.youtube.com"));
        assert!(!is_exempt_page("notyoutube.com"));
    }
}
