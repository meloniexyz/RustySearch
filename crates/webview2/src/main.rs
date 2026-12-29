//! RustySearch on WebView2. This is the program people start.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod painter;
#[cfg(not(windows))]
mod stand_in;
#[cfg(windows)]
mod webview2;

#[cfg(windows)]
use rustysearch_core::FilterStore;
use rustysearch_core::{EngineKind, Parts};

fn main() {
    env_logger::init();
    rustysearch_core::run(
        EngineKind::WebView2,
        Box::new(|_, window, waker, store| {
            let painter = Box::new(painter::SoftwarePainter::new(window.clone())?);
            #[cfg(windows)]
            let engine = Box::new(webview2::WebView2::new(
                &window,
                waker,
                store.path("webview2"),
                FilterStore::new(store),
            )?);
            #[cfg(not(windows))]
            let engine = {
                let _ = store;
                Box::new(stand_in::StandIn::new(waker))
            };
            Ok(Parts {
                engine,
                painter,
                new_painter: Some(Box::new(|window| {
                    Ok(Box::new(painter::SoftwarePainter::new(window)?))
                })),
            })
        }),
    );
}
