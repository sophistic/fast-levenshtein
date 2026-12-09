//! Times `strsim`, this crate and `rapidfuzz` on the same inputs, after checking they agree.
//!
//!     cargo run --release --example compare            # about half a minute
//!     cargo run --release --example compare -- 200     # milliseconds per measurement (default 1000)

mod common;

use common::{fmt_ns, inputs, measure};
use std::hint::black_box;
use std::time::Duration;

fn rapid(a: &str, b: &str) -> usize {
    rapidfuzz::distance::levenshtein::distance(a.chars(), b.chars())
}

fn main() {
    let millis = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(1000);
    let budget = Duration::from_millis(millis);

    println!(
        "{:<22} {:>8} {:>12} {:>12} {:>12} {:>11}",
        "input", "distance", "strsim", "this crate", "rapidfuzz", "vs strsim"
    );
    for (label, a, b) in inputs() {
        let (a, b) = (a.as_str(), b.as_str());
        let distance = strsim::levenshtein(a, b);
        assert_eq!(fast_levenshtein::levenshtein(a, b), distance, "wrong answer on {label:?}");
        assert_eq!(rapid(a, b), distance, "rapidfuzz disagrees on {label:?}");

        let old = measure(|| strsim::levenshtein(black_box(a), black_box(b)), budget).median_ns;
        let new = measure(|| fast_levenshtein::levenshtein(black_box(a), black_box(b)), budget).median_ns;
        let other = measure(|| rapid(black_box(a), black_box(b)), budget).median_ns;
        println!(
            "{label:<22} {distance:>8} {:>12} {:>12} {:>12} {:>10.1}x",
            fmt_ns(old),
            fmt_ns(new),
            fmt_ns(other),
            old / new
        );
    }
}
