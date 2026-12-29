//! The ad blocker's filters: which copies are here, which one is in use, and newer ones from GitHub.
//!
//! A copy of the ad blocker comes with the program. Newer ones, which `filters.yml` has tested, are
//! downloaded while RustySearch is open. Every version has a folder of its own, because the web engine
//! reads the files for as long as it uses them.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde::{Deserialize, Serialize};

use crate::engine::{EngineKind, Waker};
use crate::store::{Store, write_atomic};
use crate::update::{Asset, Hashed, Release, Version, installed};
use crate::{launch, platform};

const LATEST: &str = "https://api.github.com/repos/meloniexyz/RustySearch/releases/tags/filters";
/// Tests put their own server here.
const LATEST_FOR_TESTS: &str = "RUSTYSEARCH_FILTERS";

/// One copy of the ad blocker.
#[derive(Clone, Debug, PartialEq)]
pub struct Filters {
    pub version: Version,
    pub folder: PathBuf,
}

/// The copy that the web engine has set up, and the name it gave it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Used {
    pub id: String,
    folder: PathBuf,
    version: String,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
}

fn version_in(folder: &Path) -> Option<Version> {
    let manifest = fs::read(folder.join("manifest.json")).ok()?;
    Version::parse(&serde_json::from_slice::<Manifest>(&manifest).ok()?.version)
}

#[derive(Clone)]
pub struct FilterStore {
    /// Next to the program.
    bundled: PathBuf,
    downloads: PathBuf,
}

impl FilterStore {
    pub fn new(store: &Store) -> Self {
        let program = launch::program(EngineKind::WebView2).unwrap_or_default();
        Self {
            bundled: program.with_file_name("ublock"),
            downloads: store.path("filters"),
        }
    }

    /// The newest copy that can be used.
    pub fn newest(&self) -> Option<Filters> {
        let bundled = version_in(&self.bundled).map(|version| Filters {
            version,
            folder: self.bundled.clone(),
        });
        let downloaded = self.downloaded().into_iter();
        let usable = downloaded.filter(|copy| version_in(&copy.folder) == Some(copy.version));
        usable.chain(bundled).max_by_key(|copy| copy.version)
    }

    /// Every version that was downloaded, also those that turned out not to work.
    fn downloaded(&self) -> Vec<Filters> {
        let entries = fs::read_dir(&self.downloads).into_iter().flatten();
        let entries = entries.flatten().filter_map(|entry| {
            let version = Version::parse(entry.file_name().to_str()?)?;
            let folder = entry.path();
            Some(Filters { version, folder })
        });
        entries.collect()
    }

    fn record(&self) -> PathBuf {
        self.downloads.join("used.json")
    }

    /// The copy in use, unless its files are gone or were replaced.
    pub fn used(&self) -> Option<(Used, Version)> {
        let used: Used = serde_json::from_slice(&fs::read(self.record()).ok()?).ok()?;
        let version = Version::parse(&used.version)?;
        (version_in(&used.folder) == Some(version)).then_some((used, version))
    }

    /// Remembers what is in use.
    pub fn set_used(&self, id: String, filters: &Filters) {
        let used = Used {
            id,
            folder: filters.folder.clone(),
            version: filters.version.to_string(),
        };
        let result = fs::create_dir_all(&self.downloads)
            .and_then(|()| Ok(serde_json::to_vec_pretty(&used)?))
            .and_then(|bytes| write_atomic(&self.record(), &bytes));
        if let Err(error) = result {
            log::error!("could not save which ad filters are in use: {error}");
        }
    }

    /// Deletes the downloads before the version in use.
    pub fn tidy(&self) {
        let Some((_, used)) = self.used() else {
            return;
        };
        for old in self.downloaded() {
            if old.version < used
                && let Err(error) = fs::remove_dir_all(&old.folder)
            {
                log::warn!("could not delete old ad filters: {error}");
            }
        }
    }

    /// Gives up on a download that the web engine refused. Its folder stays, so that it is not
    /// downloaded again. Returns false for the copy that came with the program.
    pub fn give_up(&self, filters: &Filters) -> bool {
        filters.folder != self.bundled
            && fs::remove_file(filters.folder.join("manifest.json")).is_ok()
    }

    /// Downloads newer filters if there are any.
    fn download(&self) -> io::Result<Option<Version>> {
        // Without an ad blocker of its own, this copy of RustySearch cannot use them.
        let Some(bundled) = version_in(&self.bundled) else {
            return Ok(None);
        };
        let have = self.downloaded().into_iter().map(|copy| copy.version);
        let newest = have.max().map_or(bundled, |have| have.max(bundled));

        let latest = std::env::var(LATEST_FOR_TESTS).unwrap_or_else(|_| LATEST.into());
        let mut answer = Vec::new();
        platform::fetch(&latest, &mut answer)?;
        let release: Release = serde_json::from_slice(&answer)?;
        let Some((version, asset)) = newer(release, newest) else {
            return Ok(None);
        };

        fs::create_dir_all(&self.downloads)?;
        let archive = self.downloads.join("unfinished.zip");
        let mut file = Hashed::new(File::create(&archive)?);
        platform::fetch(&asset.browser_download_url, &mut file)?;
        let (actual, wanted) = (file.finish()?, asset.sha256()?);
        let result = if actual == wanted {
            self.unpack(&archive, version)
        } else {
            Err(io::Error::other(format!(
                "the ad filters have digest {actual}, not {wanted}"
            )))
        };
        let _ = fs::remove_file(&archive);
        result.map(|()| Some(version))
    }

    /// The folder only gets its name once everything is in it.
    fn unpack(&self, archive: &Path, version: Version) -> io::Result<()> {
        let unfinished = self.downloads.join("unfinished");
        if unfinished.exists() {
            fs::remove_dir_all(&unfinished)?;
        }
        zip::ZipArchive::new(File::open(archive)?)?.extract(&unfinished)?;
        if version_in(&unfinished) != Some(version) {
            return Err(io::Error::other(format!(
                "the ad filters are not version {version}"
            )));
        }
        fs::rename(&unfinished, self.downloads.join(version.to_string()))
    }
}

/// The newest filters in the release, if they are newer than `newest`.
fn newer(release: Release, newest: Version) -> Option<(Version, Asset)> {
    let versions = release.assets.into_iter().filter_map(|asset| {
        let version = asset.name.strip_prefix("filters-")?.strip_suffix(".zip")?;
        Some((Version::parse(version)?, asset))
    });
    versions
        .filter(|(version, _)| *version > newest)
        .max_by_key(|(version, _)| *version)
}

/// The ad blocker's versions start with the day they were made.
pub fn date(version: Version) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let (month, day) = (version.1 / 100, version.1 % 100);
    let month = MONTHS.get(usize::try_from(month).ok()?.checked_sub(1)?)?;
    Some(format!("{day} {month} {}", version.0))
}

/// Looks for newer filters in the background.
pub struct FilterUpdater {
    store: FilterStore,
    busy: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    waker: Waker,
}

impl FilterUpdater {
    /// `None` for a copy that was not installed, except in tests.
    pub fn new(store: &Store, waker: Waker) -> Option<Self> {
        let wanted = installed() || std::env::var_os(LATEST_FOR_TESTS).is_some();
        wanted.then(|| Self {
            store: FilterStore::new(store),
            busy: Arc::default(),
            done: Arc::default(),
            waker,
        })
    }

    pub fn check(&self) {
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let (store, busy, done) = (self.store.clone(), self.busy.clone(), self.done.clone());
        let waker = self.waker.clone();
        thread::spawn(move || {
            match store.download() {
                Ok(Some(version)) => {
                    log::info!("downloaded ad filters {version}");
                    done.store(true, Ordering::Release);
                    waker.wake();
                }
                Ok(None) => {}
                Err(error) => log::warn!("could not update the ad filters: {error}"),
            }
            busy.store(false, Ordering::Release);
        });
    }

    /// Whether new filters came in since the last call.
    pub fn take_done(&self) -> bool {
        self.done.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::store::temporary_store;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn put(folder: &Path, version: &str) {
        fs::create_dir_all(folder).unwrap();
        let manifest = format!(r#"{{"name":"x","version":"{version}"}}"#);
        fs::write(folder.join("manifest.json"), manifest).unwrap();
    }

    fn filters(name: &str) -> FilterStore {
        let store = temporary_store(name);
        FilterStore {
            bundled: store.path("ublock"),
            downloads: store.path("filters"),
        }
    }

    #[test]
    fn uses_the_newest_copy_that_works() {
        let store = filters("newest-filters");
        assert_eq!(store.newest(), None);
        put(&store.bundled, "2026.1223.55");
        put(&store.downloads.join("unfinished"), "2028.101.1");
        // Interrupted, or not what its name says.
        fs::create_dir_all(store.downloads.join("2028.101.2")).unwrap();
        put(&store.downloads.join("2028.101.3"), "2026.101.3");
        assert_eq!(store.newest().unwrap().folder, store.bundled);

        put(&store.downloads.join("2027.104.9"), "2027.104.9");
        let newest = store.newest().unwrap();
        assert_eq!(newest.version, version("2027.104.9"));
        assert!(store.give_up(&newest));
        let bundled = store.newest().unwrap();
        assert_eq!(bundled.folder, store.bundled);
        assert!(!store.give_up(&bundled));
        assert!(store.newest().is_some());
    }

    #[test]
    fn remembers_the_copy_in_use_until_its_files_change() {
        let store = filters("used-filters");
        put(&store.bundled, "2026.1223.55");
        assert_eq!(store.used(), None);
        for old in ["2026.1228.1534", "2027.104.9", "2027.110.1"] {
            put(&store.downloads.join(old), old);
        }
        let copy = Filters {
            version: version("2027.104.9"),
            folder: store.downloads.join("2027.104.9"),
        };
        store.set_used("abc".into(), &copy);
        store.tidy();
        let (used, in_use) = store.used().unwrap();
        assert_eq!((used.id.as_str(), in_use), ("abc", copy.version));
        let mut left: Vec<_> = store.downloaded().into_iter().map(|c| c.version).collect();
        left.sort();
        assert_eq!(left, [version("2027.104.9"), version("2027.110.1")]);

        put(&copy.folder, "2027.105.1");
        assert_eq!(store.used(), None);
    }

    #[test]
    fn picks_the_newest_file_of_the_release() {
        let release = || -> Release {
            serde_json::from_str(
                r#"{"tag_name":"filters","assets":[
                {"name":"filters-2026.1228.1534.zip","browser_download_url":"a","digest":"sha256:1"},
                {"name":"filters-2027.104.2.zip","browser_download_url":"b","digest":"sha256:2"},
                {"name":"filters-next.zip","browser_download_url":"c","digest":null},
                {"name":"LICENSE.txt","browser_download_url":"d","digest":null}]}"#,
            )
            .unwrap()
        };
        let (found, asset) = newer(release(), version("2026.1223.55")).unwrap();
        assert_eq!(found, version("2027.104.2"));
        assert_eq!(asset.browser_download_url, "b");
        assert_eq!(asset.sha256().unwrap(), "2");
        assert!(newer(release(), version("2027.104.2")).is_none());
    }

    #[test]
    fn unpacks_only_what_it_expects() {
        let store = filters("unpack-filters");
        fs::create_dir_all(&store.downloads).unwrap();
        let archive = store.downloads.join("unfinished.zip");
        let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(br#"{"version":"2027.104.2"}"#).unwrap();
        zip.start_file("rulesets/main/a.json", options).unwrap();
        zip.write_all(b"[]").unwrap();
        zip.finish().unwrap();

        assert!(store.unpack(&archive, version("2027.104.3")).is_err());
        assert_eq!(store.newest(), None);
        store.unpack(&archive, version("2027.104.2")).unwrap();
        let newest = store.newest().unwrap();
        assert_eq!(newest.version, version("2027.104.2"));
        assert!(newest.folder.join("rulesets/main/a.json").is_file());
    }

    #[test]
    fn tells_the_day_of_the_filters() {
        assert_eq!(date(version("2026.1228.1534")).unwrap(), "28 December 2026");
        assert_eq!(date(version("2027.104.2")).unwrap(), "4 January 2027");
        assert_eq!(date(version("1.2.3")), None);
    }
}
