//! How large each site is shown. Only sites that differ from the usual size are kept.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::omnibox;

/// In percent, as everywhere in here.
pub const USUAL: u16 = 100;

/// The same steps as other browsers.
const STEPS: [u16; 17] = [
    25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500,
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Zoom {
    sites: BTreeMap<String, u16>,
}

impl Zoom {
    pub fn get(&self, url: &str) -> u16 {
        let kept = site(url).and_then(|site| self.sites.get(&site).copied());
        // The file could say anything.
        kept.map_or(USUAL, |percent| {
            percent.clamp(STEPS[0], STEPS[STEPS.len() - 1])
        })
    }

    pub fn set(&mut self, url: &str, percent: u16) {
        let Some(site) = site(url) else {
            return;
        };
        if percent == USUAL {
            self.sites.remove(&site);
        } else {
            self.sites.insert(site, percent);
        }
    }
}

/// The next step up or down from `percent`, which can lie between two of them.
pub fn step(percent: u16, larger: bool) -> u16 {
    let next = if larger {
        STEPS.into_iter().find(|step| *step > percent)
    } else {
        STEPS.into_iter().rev().find(|step| *step < percent)
    };
    next.unwrap_or(percent)
}

/// What shares one zoom: a site with and without `www.`, or all files on this PC.
pub fn site(url: &str) -> Option<String> {
    match Url::parse(url).ok()?.scheme() {
        "http" | "https" => omnibox::site(url),
        "file" => Some("file:".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_keeps_its_zoom() {
        let mut zoom = Zoom::default();
        zoom.set("https://www.example.com/one", 125);
        zoom.set("about:blank", 300);
        assert_eq!(zoom.get("https://example.com/two?x=1"), 125);
        assert_eq!(zoom.get("https://news.example.com/"), USUAL);
        assert_eq!(zoom.get("about:blank"), USUAL);
        zoom.set("https://example.com/", USUAL);
        assert_eq!(zoom, Zoom::default());
    }

    #[test]
    fn steps_stop_at_the_ends() {
        assert_eq!(step(100, true), 110);
        assert_eq!(step(100, false), 90);
        assert_eq!(step(120, true), 125);
        assert_eq!(step(120, false), 110);
        assert_eq!(step(500, true), 500);
        assert_eq!(step(25, false), 25);
    }
}
