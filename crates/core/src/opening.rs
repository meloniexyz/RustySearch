//! Notes how long each step of opening takes. Start RustySearch with `RUST_LOG=info` to see them.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();

/// Notes that `step` is done. Times count from the first note.
pub fn note(step: &str) {
    let time = START.get_or_init(Instant::now).elapsed();
    log::info!(
        "opening: {step} after {:.1} ms",
        time.as_secs_f64() * 1000.0
    );
}
