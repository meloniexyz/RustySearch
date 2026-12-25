//! Command line handling, and starting the other engine's program.

use std::io;
use std::path::PathBuf;
use std::process::Command;

use crate::engine::EngineKind;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    /// Set when the user picked an engine for this run, whatever the default is.
    pub engine: Option<EngineKind>,
    /// Set when the other engine's program started this one to take over.
    pub switched: bool,
    /// Set when the installer started this program, which it does just before it ends.
    pub installed: bool,
    /// Set to bring the tabs back whatever the settings say.
    pub tabs: bool,
    pub url: Option<String>,
}

impl Args {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let mut parsed = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--engine" => {
                    parsed.engine = match args.next().as_deref() {
                        Some("servo") => Some(EngineKind::Servo),
                        Some("webview2") => Some(EngineKind::WebView2),
                        _ => None,
                    }
                }
                "--switched" => parsed.switched = true,
                "--installed" => parsed.installed = true,
                "--tabs" => parsed.tabs = true,
                _ if arg.starts_with("--") => log::warn!("unknown option {arg}"),
                _ => parsed.url = Some(arg),
            }
        }
        parsed
    }

    fn to_list(&self, engine: EngineKind) -> Vec<&str> {
        let engine = match engine {
            EngineKind::Servo => "servo",
            EngineKind::WebView2 => "webview2",
        };
        let mut list = vec!["--engine", engine];
        list.extend(self.switched.then_some("--switched"));
        list.extend(self.installed.then_some("--installed"));
        list.extend(self.tabs.then_some("--tabs"));
        list.extend(self.url.as_deref());
        list
    }
}

/// The program that runs `engine`, if it is installed.
///
/// Servo lives in its own folder because it brings many libraries with it.
pub fn program(engine: EngineKind) -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?;
    let folder = here.parent()?;
    let candidates = match engine {
        EngineKind::Servo => {
            let name = format!("rustysearch-servo{}", std::env::consts::EXE_SUFFIX);
            vec![folder.join("servo").join(&name), folder.join(&name)]
        }
        EngineKind::WebView2 => {
            let name = format!("rustysearch{}", std::env::consts::EXE_SUFFIX);
            let mut candidates = vec![folder.join(&name)];
            candidates.extend(folder.parent().map(|parent| parent.join(&name)));
            candidates
        }
    };
    candidates.into_iter().find(|path| path.is_file())
}

/// Starts the program that runs `engine`, and passes `args` on to it.
pub fn start(engine: EngineKind, args: &Args) -> io::Result<()> {
    let program = program(engine)
        .ok_or_else(|| io::Error::other(format!("{} is not installed", engine.name())))?;
    Command::new(program)
        .args(args.to_list(engine))
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_start_sends() {
        let args = Args {
            engine: Some(EngineKind::Servo),
            switched: true,
            installed: true,
            tabs: true,
            url: Some("https://example.com".into()),
        };
        let list = args.to_list(EngineKind::Servo);
        assert_eq!(Args::parse(list.into_iter().map(String::from)), args);
        assert_eq!(Args::parse([]), Args::default());
    }
}
