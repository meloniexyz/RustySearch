//! Finds a newer RustySearch on GitHub, downloads its installer, and starts it.
//!
//! The installer replaces the program's files, so it only runs while RustySearch is closed.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::engine::{EngineKind, Waker};
use crate::store::Store;
use crate::{launch, platform};

const LATEST: &str = "https://api.github.com/repos/meloniexyz/RustySearch/releases/latest";
const INSTALLER: &str = "RustySearchSetup.exe";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("Cargo checks the version")
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| part.parse().ok());
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    NotChecked,
    Checking,
    Downloading(Version),
    UpToDate,
    Failed,
    Ready(Installer),
}

/// A downloaded and checked installer.
#[derive(Clone, Debug, PartialEq)]
pub struct Installer {
    pub version: Version,
    path: PathBuf,
}

pub struct Updater {
    folder: PathBuf,
    status: Arc<Mutex<Status>>,
    waker: Waker,
}

impl Updater {
    /// `None` for a copy that was not installed, because the installer would not replace it.
    pub fn new(store: &Store, waker: Waker) -> Option<Self> {
        installed().then(|| Self {
            folder: folder(store),
            status: Arc::new(Mutex::new(Status::NotChecked)),
            waker,
        })
    }

    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    /// Looks for a newer version, and downloads it, in the background.
    pub fn check(&self) {
        {
            let mut status = lock(&self.status);
            if !matches!(
                *status,
                Status::NotChecked | Status::UpToDate | Status::Failed
            ) {
                return;
            }
            *status = Status::Checking;
        }
        let (folder, status, waker) =
            (self.folder.clone(), self.status.clone(), self.waker.clone());
        thread::spawn(move || {
            let report = |new| {
                *lock(&status) = new;
                waker.wake();
            };
            let found = download(&folder, &|version| report(Status::Downloading(version)));
            report(match found {
                Ok(Some(installer)) => Status::Ready(installer),
                Ok(None) => Status::UpToDate,
                Err(error) => {
                    log::warn!("could not update: {error}");
                    Status::Failed
                }
            });
        });
    }
}

fn lock(status: &Mutex<Status>) -> std::sync::MutexGuard<'_, Status> {
    status.lock().unwrap_or_else(PoisonError::into_inner)
}

fn folder(store: &Store) -> PathBuf {
    store.path("update")
}

fn installed() -> bool {
    launch::program(EngineKind::WebView2)
        .is_some_and(|program| program.with_file_name("unins000.exe").is_file())
}

/// Asks the installer that is running right now to open RustySearch when it is done.
pub fn open_after_installing(store: &Store) -> io::Result<()> {
    fs::create_dir_all(folder(store))?;
    fs::write(folder(store).join("open"), "")
}

/// An installer from an earlier run that never got its turn, for example because Windows shut down.
pub fn left_over(store: &Store) -> Option<Installer> {
    installed().then(|| newest(&folder(store))).flatten()
}

fn newest(folder: &Path) -> Option<Installer> {
    let entries = fs::read_dir(folder).ok()?;
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let version = Version::parse(path.file_name()?.to_str()?.strip_suffix(".exe")?)?;
            (version > Version::current()).then_some(Installer { version, path })
        })
        .max_by_key(|installer| installer.version)
}

/// What the installer does with RustySearch when it is done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    StayClosed,
    Open,
    OpenWithTabs,
}

impl Installer {
    /// Starts the installer, which waits until RustySearch is closed. It shows its progress only
    /// when somebody is waiting for RustySearch to open.
    pub fn start(&self, then: Then) -> io::Result<()> {
        // Under another name it is never started a second time, so an installer that fails cannot
        // keep RustySearch from opening.
        let path = self.path.with_file_name("started.exe");
        fs::rename(&self.path, &path)?;
        let mut command = Command::new(path);
        command.args(["/SUPPRESSMSGBOXES", "/NORESTART"]);
        command.args(match then {
            Then::StayClosed => ["/VERYSILENT"].as_slice(),
            Then::Open => &["/SILENT", "/OPEN=1"],
            Then::OpenWithTabs => &["/SILENT", "/OPEN=1", "/TABS=1"],
        });
        command.spawn().map(drop)
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

/// What to download from a release: its version, address and SHA-256.
fn newer(release: Release, current: Version) -> io::Result<Option<(Version, String, String)>> {
    let version = release.tag_name.trim_start_matches('v');
    let version = Version::parse(version)
        .ok_or_else(|| io::Error::other(format!("odd version {}", release.tag_name)))?;
    if version <= current {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == INSTALLER)
        .ok_or_else(|| io::Error::other(format!("version {version} has no installer")))?;
    let digest = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .ok_or_else(|| io::Error::other(format!("version {version} has no digest")))?
        .to_owned();
    Ok(Some((version, asset.browser_download_url, digest)))
}

fn download(folder: &Path, started: &dyn Fn(Version)) -> io::Result<Option<Installer>> {
    let mut answer = Vec::new();
    // Tests put their own server here.
    let latest = std::env::var("RUSTYSEARCH_UPDATES").unwrap_or_else(|_| LATEST.into());
    platform::fetch(&latest, &mut answer)?;
    let release = serde_json::from_slice(&answer)?;
    let Some((version, url, digest)) = newer(release, Version::current())? else {
        // Whatever is still here was for this version or an older one.
        let _ = fs::remove_dir_all(folder);
        return Ok(None);
    };

    let path = folder.join(format!("{version}.exe"));
    if !path.is_file() {
        started(version);
        let _ = fs::remove_dir_all(folder);
        fs::create_dir_all(folder)?;
        let unfinished = folder.join("unfinished");
        let mut file = Hashed::new(File::create(&unfinished)?);
        platform::fetch(&url, &mut file)?;
        let actual = file.finish()?;
        if actual != digest {
            let _ = fs::remove_file(&unfinished);
            return Err(io::Error::other(format!(
                "the installer has digest {actual}, not {digest}"
            )));
        }
        fs::rename(&unfinished, &path)?;
    }
    Ok(Some(Installer { version, path }))
}

/// Works out the SHA-256 of a file while it is written.
struct Hashed {
    file: File,
    hash: Sha256,
}

impl Hashed {
    fn new(file: File) -> Self {
        Self {
            file,
            hash: Sha256::new(),
        }
    }

    fn finish(self) -> io::Result<String> {
        self.file.sync_all()?;
        let digest = self.hash.finalize();
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

impl Write for Hashed {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.file.write(data)?;
        self.hash.update(&data[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temporary_store;

    fn release(tag: &str, digest: &str) -> Release {
        serde_json::from_str(&format!(
            r#"{{"tag_name":"{tag}","draft":false,"assets":[
                {{"name":"notes.txt","browser_download_url":"https://x.example/n","digest":null}},
                {{"name":"RustySearchSetup.exe","browser_download_url":"https://x.example/s","digest":{digest}}}]}}"#
        ))
        .unwrap()
    }

    #[test]
    fn compares_versions_as_numbers() {
        let version = |text| Version::parse(text).unwrap();
        assert!(version("0.10.0") > version("0.9.9"));
        assert!(version("1.0.0") > version("0.10.0"));
        assert_eq!(version("1.2.3").to_string(), "1.2.3");
        for odd in ["", "1.2", "1.2.3.4", "1.2.x", "1.2.3-beta"] {
            assert_eq!(Version::parse(odd), None, "{odd}");
        }
    }

    #[test]
    fn takes_only_newer_versions_that_can_be_checked() {
        let digest = r#""sha256:abc""#;
        let current = Version(0, 2, 0);
        let found = newer(release("v0.3.0", digest), current).unwrap();
        let wanted = (Version(0, 3, 0), "https://x.example/s".into(), "abc".into());
        assert_eq!(found, Some(wanted));
        assert_eq!(newer(release("v0.2.0", digest), current).unwrap(), None);
        assert_eq!(newer(release("v0.1.9", digest), current).unwrap(), None);
        assert!(newer(release("v0.3.0", "null"), current).is_err());
        assert!(newer(release("nightly", digest), current).is_err());
    }

    #[test]
    fn finds_the_newest_installer_left_behind() {
        let folder = temporary_store("update").path("update");
        assert_eq!(newest(&folder), None);
        fs::create_dir_all(&folder).unwrap();
        for name in ["0.0.1.exe", "started.exe", "unfinished", "98.0.0.exe"] {
            fs::write(folder.join(name), "").unwrap();
        }
        assert_eq!(newest(&folder).unwrap().version, Version(98, 0, 0));
    }

    #[test]
    fn hashes_what_it_writes() {
        let store = temporary_store("hash");
        let path = store.path("file");
        let mut file = Hashed::new(File::create(&path).unwrap());
        file.write_all(b"a").unwrap();
        file.write_all(b"bc").unwrap();
        let wanted = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(file.finish().unwrap(), wanted);
        assert_eq!(fs::read(&path).unwrap(), b"abc");
    }
}
