//! RustySearch on Servo. Started by `rustysearch` when the user picks this engine.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cookies;
mod dialogs;
mod engine;
mod keyutils;
mod painter;

use rustysearch_core::{EngineKind, Parts};

fn main() {
    env_logger::init();
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("nothing else has set up encryption yet");
    rustysearch_core::run(
        EngineKind::Servo,
        |_| None,
        Box::new(|event_loop, window, waker, store| {
            let screen = painter::Screen::new(event_loop, &window)?;
            Ok(Parts {
                painter: Box::new(painter::GlPainter::new(screen.clone())?),
                engine: Box::new(engine::ServoEngine::new(
                    window,
                    screen,
                    waker,
                    store.path("servo"),
                )),
                // Servo draws into the one window it was started with.
                new_painter: None,
            })
        }),
    );
}
