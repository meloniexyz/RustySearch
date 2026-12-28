//! RustySearch on WebView2. This is the program people start.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod ahead;
mod painter;
#[cfg(not(windows))]
mod stand_in;
#[cfg(windows)]
mod webview2;

#[cfg(windows)]
use std::{cell::Cell, rc::Rc};

use rustysearch_core::{EngineKind, Parts};

fn main() {
    env_logger::init();
    #[cfg(windows)]
    let (ahead, started) = {
        let ahead = Rc::new(Cell::new(None));
        (ahead.clone(), ahead)
    };
    rustysearch_core::run(
        EngineKind::WebView2,
        |store| {
            #[cfg(windows)]
            return ahead::Ready::new(&store.path("webview2")).map(|ready| {
                let start = move |window: &_| started.set(ready.start(window));
                Box::new(start) as rustysearch_core::WithWindow
            });
            #[cfg(not(windows))]
            {
                let _ = store;
                None
            }
        },
        Box::new(move |_, window, waker, store| {
            let painter = Box::new(painter::SoftwarePainter::new(window.clone())?);
            #[cfg(windows)]
            let engine = Box::new(webview2::WebView2::new(
                &window,
                waker,
                store.path("webview2"),
                ahead.take(),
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
