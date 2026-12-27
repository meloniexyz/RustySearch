//! Reads bookmarks and a few preferences from the browsers already on this computer.
//!
//! Only the files that hold them are read, and nothing in the other browser is changed. Passwords
//! and cookies are left alone: browsers encrypt them for themselves.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::store::{Bookmark, SearchEngine, Settings, Theme};

/// A profile of another browser that has something to import.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub name: String,
    kind: Kind,
    folder: PathBuf,
}

/// Bookmarks on this computer, and those that Chrome keeps apart for a signed-in account.
const CHROMIUM_BOOKMARKS: [&str; 2] = ["Bookmarks", "AccountBookmarks"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Chromium,
    Firefox,
}

/// Looks for other browsers. `local` and `roaming` are the two application data folders.
pub fn find(local: &Path, roaming: &Path) -> Vec<Source> {
    let mut sources = Vec::new();
    for (browser, root) in [
        ("Brave", local.join("BraveSoftware/Brave-Browser/User Data")),
        ("Chrome", local.join("Google/Chrome/User Data")),
        ("Edge", local.join("Microsoft/Edge/User Data")),
        ("Firefox", roaming.join("Mozilla/Firefox/Profiles")),
        ("Opera", roaming.join("Opera Software/Opera Stable")),
        ("Opera GX", roaming.join("Opera Software/Opera GX Stable")),
        ("Vivaldi", local.join("Vivaldi/User Data")),
    ] {
        let kind = match browser {
            "Firefox" => Kind::Firefox,
            _ => Kind::Chromium,
        };
        let mut profiles = profiles(&root, kind);
        let only = profiles.len() == 1;
        profiles.sort();
        sources.extend(profiles.into_iter().map(|(profile, folder)| Source {
            name: if only {
                browser.to_owned()
            } else {
                format!("{browser} ({profile})")
            },
            kind,
            folder,
        }));
    }
    sources
}

/// Looks in the usual places for the current user.
pub fn find_installed() -> Vec<Source> {
    let folder = |name| std::env::var_os(name).map(PathBuf::from);
    match (folder("LOCALAPPDATA"), folder("APPDATA")) {
        (Some(local), Some(roaming)) => find(&local, &roaming),
        _ => Vec::new(),
    }
}

/// The name and folder of every profile. One without bookmarks still has preferences.
fn profiles(root: &Path, kind: Kind) -> Vec<(String, PathBuf)> {
    let state = read_json(&root.join("Local State")).unwrap_or_default();
    // Older versions of Opera keep the only profile in the root itself.
    let mut folders: Vec<_> = subfolders(root)
        .filter(|folder| is_profile(folder, kind))
        .collect();
    if folders.is_empty() && is_profile(root, kind) {
        folders.push(root.to_owned());
    }
    folders
        .into_iter()
        .map(|folder| {
            let id = folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let name = match kind {
                Kind::Chromium => state["profile"]["info_cache"][&id]["name"]
                    .as_str()
                    .map(str::to_owned),
                // Firefox puts random letters in front: "x1y2z3.default-release".
                Kind::Firefox => id.split_once('.').map(|(_, name)| name.to_owned()),
            };
            (name.unwrap_or(id), folder)
        })
        .collect()
}

fn is_profile(folder: &Path, kind: Kind) -> bool {
    // Chromium's own profiles, for guests and for the window that picks a profile.
    let internal = ["Guest Profile", "System Profile"].map(|name| Some(OsStr::new(name)));
    let has = |name: &str| folder.join(name).is_file();
    match kind {
        Kind::Chromium => {
            !internal.contains(&folder.file_name())
                && (has("Preferences") || CHROMIUM_BOOKMARKS.into_iter().any(has))
        }
        Kind::Firefox => has("prefs.js") || newest_backup(folder).is_some(),
    }
}

fn subfolders(root: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
}

impl Source {
    pub fn bookmarks(&self) -> io::Result<Vec<Bookmark>> {
        let mut found = Vec::new();
        match self.kind {
            Kind::Chromium => {
                for name in CHROMIUM_BOOKMARKS {
                    let file = match read_json(&self.folder.join(name)) {
                        // Most profiles have only one of the two.
                        Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                        file => file?,
                    };
                    for root in ["bookmark_bar", "other", "synced"] {
                        collect(&file["roots"][root], "", &mut found);
                    }
                }
            }
            Kind::Firefox => {
                // Firefox makes the first one after a day or so.
                let Some(path) = newest_backup(&self.folder) else {
                    return Ok(found);
                };
                let file = read_mozilla_json(&path)?;
                for root in children(&file) {
                    collect(root, "", &mut found);
                }
            }
        }
        Ok(found)
    }

    /// Copies the preferences that RustySearch has too. What the other browser does not say stays
    /// as it is.
    pub fn apply_preferences(&self, settings: &mut Settings) {
        match self.kind {
            Kind::Chromium => {
                // On Windows some of these live in the second file.
                let files = ["Preferences", "Secure Preferences"]
                    .map(|name| read_json(&self.folder.join(name)).unwrap_or_default());
                let find = |path: &str| files.iter().find_map(|file| file.pointer(path));

                if let Some(on_start) = find("/session/restore_on_startup").and_then(Value::as_u64)
                {
                    settings.restore_tabs = on_start == 1;
                }
                if let Some(engine) = find("/default_search_provider_data/template_url_data/url")
                    .and_then(Value::as_str)
                    .and_then(search_engine)
                {
                    settings.search = engine;
                }
                match find("/browser/theme/color_scheme")
                    .or_else(|| find("/browser/theme/color_scheme2"))
                    .and_then(Value::as_u64)
                {
                    Some(1) => settings.theme = Theme::Light,
                    Some(2) => settings.theme = Theme::Dark,
                    _ => {}
                }
            }
            Kind::Firefox => {
                let text = fs::read_to_string(self.folder.join("prefs.js")).unwrap_or_default();
                let find = |name: &str| {
                    let start = format!("user_pref(\"{name}\", ");
                    text.lines()
                        .find_map(|line| line.strip_prefix(&start)?.strip_suffix(");"))
                };
                if let Some(page) = find("browser.startup.page") {
                    settings.restore_tabs = page == "3";
                }
                match find("extensions.activeThemeID") {
                    Some("\"firefox-compact-light@mozilla.org\"") => settings.theme = Theme::Light,
                    Some("\"firefox-compact-dark@mozilla.org\"") => settings.theme = Theme::Dark,
                    _ => {}
                }
            }
        }
    }
}

/// Adds the new bookmarks whose address is not saved yet, and returns how many there were.
pub fn merge(bookmarks: &mut Vec<Bookmark>, new: Vec<Bookmark>) -> usize {
    let mut known: HashSet<String> = bookmarks.iter().map(|b| b.url.clone()).collect();
    let before = bookmarks.len();
    bookmarks.extend(new.into_iter().filter(|b| known.insert(b.url.clone())));
    bookmarks.len() - before
}

fn search_engine(template: &str) -> Option<SearchEngine> {
    // Chrome writes Google's address as a placeholder.
    if template.contains("{google:baseURL}") {
        return Some(SearchEngine::Google);
    }
    let url = url::Url::parse(template.split(['{', '?']).next()?).ok()?;
    let host = url.host_str()?;
    SearchEngine::ALL.into_iter().find(|engine| {
        let own = url::Url::parse(engine.query_url()).expect("a fixed address");
        own.host_str() == Some(host) || own.host_str() == Some(&format!("www.{host}"))
    })
}

fn children(node: &Value) -> impl Iterator<Item = &Value> {
    node["children"].as_array().into_iter().flatten()
}

/// Both browsers nest folders in `children`. Bookmarks have `url` in Chromium and `uri` in Firefox.
fn collect(folder: &Value, path: &str, found: &mut Vec<Bookmark>) {
    for node in children(folder) {
        let title = node["name"].as_str().or(node["title"].as_str());
        let title = title.unwrap_or_default().trim();
        if node["children"].is_array() {
            let path = match (path, title) {
                (path, "") => path.to_owned(),
                ("", title) => title.to_owned(),
                (path, title) => format!("{path} / {title}"),
            };
            collect(node, &path, found);
        } else if let Some(url) = node["url"].as_str().or(node["uri"].as_str())
            && (url.starts_with("http://") || url.starts_with("https://"))
        {
            found.push(Bookmark {
                title: if title.is_empty() { url } else { title }.to_owned(),
                url: url.to_owned(),
                folder: path.to_owned(),
            });
        }
    }
}

fn read_json(path: &Path) -> io::Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

/// Firefox saves its bookmarks here about once a day. The live copy is a database that Firefox
/// keeps locked while it runs.
fn newest_backup(profile: &Path) -> Option<PathBuf> {
    fs::read_dir(profile.join("bookmarkbackups"))
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "jsonlz4"))
        // The names start with the date.
        .max()
}

fn read_mozilla_json(path: &Path) -> io::Result<Value> {
    let bytes = fs::read(path)?;
    let packed = bytes
        .strip_prefix(b"mozLz40\0")
        .ok_or_else(|| io::Error::other("not a Firefox backup"))?;
    let json = lz4_flex::block::decompress_size_prepended(packed).map_err(io::Error::other)?;
    Ok(serde_json::from_slice(&json)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temporary_store;

    fn write(path: PathBuf, contents: impl AsRef<[u8]>) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn bookmark(title: &str, url: &str, folder: &str) -> Bookmark {
        Bookmark {
            title: title.into(),
            url: url.into(),
            folder: folder.into(),
        }
    }

    #[test]
    fn reads_a_chromium_profile() {
        let root = temporary_store("import-chromium").path("");
        let data = root.join("BraveSoftware/Brave-Browser/User Data");
        write(
            data.join("Default/Bookmarks"),
            r#"{"roots":{"bookmark_bar":{"children":[
                {"type":"url","name":"One","url":"https://one.example/"},
                {"type":"folder","name":"Work","children":[
                    {"type":"url","name":"","url":"https://two.example/"},
                    {"type":"folder","name":"Deep","children":[
                        {"type":"url","name":"Three","url":"https://three.example/"}]}]},
                {"type":"url","name":"Script","url":"javascript:alert(1)"}]},
              "other":{"children":[{"type":"url","name":"Four","url":"http://four.example/"}]}}}"#,
        );
        write(
            data.join("Default/Preferences"),
            r#"{"browser":{"theme":{"color_scheme":1}}}"#,
        );
        write(
            data.join("Default/Secure Preferences"),
            r#"{"session":{"restore_on_startup":5},"default_search_provider_data":
                {"template_url_data":{"url":"https://duckduckgo.com/?q={searchTerms}"}}}"#,
        );

        let sources = find(&root, &root.join("roaming"));
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].name, "Brave");
        assert_eq!(
            sources[0].bookmarks().unwrap(),
            [
                bookmark("One", "https://one.example/", ""),
                bookmark("https://two.example/", "https://two.example/", "Work"),
                bookmark("Three", "https://three.example/", "Work / Deep"),
                bookmark("Four", "http://four.example/", ""),
            ]
        );
        let mut settings = Settings::default();
        sources[0].apply_preferences(&mut settings);
        assert_eq!(settings.theme, Theme::Light);
        assert_eq!(settings.search, SearchEngine::DuckDuckGo);
        assert!(!settings.restore_tabs);
    }

    #[test]
    fn reads_the_bookmarks_of_a_signed_in_account() {
        let root = temporary_store("import-account").path("");
        let profile = root.join("Google/Chrome/User Data/Default");
        let file = |url: &str| {
            format!(
                r#"{{"roots":{{"bookmark_bar":{{"children":[{{"type":"url","name":"Site","url":"{url}"}}]}}}}}}"#
            )
        };
        write(
            profile.join("AccountBookmarks"),
            file("https://account.example/"),
        );
        let account = bookmark("Site", "https://account.example/", "");
        let found = |root| find(root, root)[0].bookmarks().unwrap();
        assert_eq!(found(&root), std::slice::from_ref(&account));

        write(profile.join("Bookmarks"), file("https://local.example/"));
        let local = bookmark("Site", "https://local.example/", "");
        assert_eq!(found(&root), [local, account]);
    }

    #[test]
    fn finds_browsers_that_have_no_bookmarks() {
        let root = temporary_store("import-bare").path("");
        let edge = root.join("Microsoft/Edge/User Data");
        let light = r#"{"browser":{"theme":{"color_scheme":1}}}"#;
        write(edge.join("Default/Preferences"), light);
        write(edge.join("Guest Profile/Preferences"), "{}");
        write(edge.join("System Profile/Preferences"), "{}");
        write(root.join("Mozilla/Firefox/Profiles/ab.new/prefs.js"), "");
        let sources = find(&root, &root);
        let names: Vec<_> = sources.iter().map(|source| &source.name).collect();
        assert_eq!(names, ["Edge", "Firefox"]);
        assert!(sources.iter().all(|s| s.bookmarks().unwrap().is_empty()));
        let mut settings = Settings::default();
        sources[0].apply_preferences(&mut settings);
        assert_eq!(settings.theme, Theme::Light);
    }

    #[test]
    fn names_profiles_when_there_are_several() {
        let root = temporary_store("import-profiles").path("");
        let data = root.join("Google/Chrome/User Data");
        write(data.join("Default/Bookmarks"), "{}");
        write(data.join("Profile 1/Bookmarks"), "{}");
        write(
            data.join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{"name":"Home"},"Profile 1":{"name":"Job"}}}}"#,
        );
        let names: Vec<_> = find(&root, &root).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Chrome (Home)", "Chrome (Job)"]);
    }

    #[test]
    fn reads_the_newest_firefox_backup() {
        let root = temporary_store("import-firefox").path("");
        let profile = root.join("Mozilla/Firefox/Profiles/ab12.default-release");
        let backup = |url: &str| {
            let json = format!(
                r#"{{"children":[{{"title":"menu","children":[
                    {{"title":"Folder","children":[{{"title":"Site","uri":"{url}"}}]}},
                    {{"title":"Recent","uri":"place:sort=8"}}]}}]}}"#
            );
            let mut file = b"mozLz40\0".to_vec();
            file.extend(lz4_flex::block::compress_prepend_size(json.as_bytes()));
            file
        };
        let backups = profile.join("bookmarkbackups");
        write(
            backups.join("bookmarks-2026-12-01_9_a.jsonlz4"),
            backup("https://old.example/"),
        );
        write(
            backups.join("bookmarks-2026-12-20_9_b.jsonlz4"),
            backup("https://new.example/"),
        );
        write(
            profile.join("prefs.js"),
            "user_pref(\"browser.startup.page\", 3);\n",
        );

        let sources = find(&root.join("local"), &root);
        assert_eq!(sources[0].name, "Firefox");
        assert_eq!(
            sources[0].bookmarks().unwrap(),
            [bookmark("Site", "https://new.example/", "Folder")]
        );
        let mut settings = Settings {
            restore_tabs: false,
            ..Settings::default()
        };
        sources[0].apply_preferences(&mut settings);
        assert!(settings.restore_tabs);
    }

    #[test]
    fn merging_skips_known_addresses() {
        let mut bookmarks = vec![bookmark("Mine", "https://one.example/", "")];
        let new = vec![
            bookmark("Theirs", "https://one.example/", ""),
            bookmark("Two", "https://two.example/", ""),
            bookmark("Two again", "https://two.example/", "Work"),
        ];
        assert_eq!(merge(&mut bookmarks, new), 1);
        assert_eq!(bookmarks[0].title, "Mine");
        assert_eq!(bookmarks.len(), 2);
    }

    #[test]
    fn recognises_search_engines() {
        for (template, engine) in [
            (
                "{google:baseURL}search?q={searchTerms}",
                Some(SearchEngine::Google),
            ),
            (
                "https://search.brave.com/search?q={searchTerms}",
                Some(SearchEngine::Brave),
            ),
            (
                "https://www.bing.com/search?q={searchTerms}",
                Some(SearchEngine::Bing),
            ),
            ("https://example.com/?q={searchTerms}", None),
        ] {
            assert_eq!(search_engine(template), engine, "{template}");
        }
    }
}
