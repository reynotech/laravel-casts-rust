//! Per-value cost of the hot paths: `cargo bench --features mysql,dynamic`. No database, no framework harness.

use laravel_casts::{DateCast, MonthYear, Parsed};
use std::hint::black_box;
use std::time::Instant;

const ROUNDS: u64 = 200_000;

/// The best of seven runs.
fn measure<T>(name: &str, mut work: impl FnMut() -> T) {
    let mut best = f64::MAX;

    for _ in 0..7 {
        let start = Instant::now();
        for _ in 0..ROUNDS {
            black_box(work());
        }
        best = best.min(start.elapsed().as_nanos() as f64 / ROUNDS as f64);
    }

    println!("{name:<34} {best:>8.1} ns/op");
}

fn main() {
    let cast: DateCast = serde_json::from_str("\"2026-01-31\"").unwrap();
    let period: DateCast<MonthYear> = serde_json::from_str("\"01/2026\"").unwrap();
    measure("serialize DateCast", || serde_json::to_string(&cast));
    measure("serialize DateCast<MonthYear>", || {
        serde_json::to_string(&period)
    });
    measure("deserialize DateCast<Parsed>", || {
        serde_json::from_str::<DateCast<Parsed>>("\"31/01/26\"")
    });
    #[cfg(feature = "dynamic")]
    by_name();
}

#[cfg(feature = "dynamic")]
fn by_name() {
    use laravel_casts::dynamic::Caster;
    use serde_json::json;

    let date = Caster::parse("date").unwrap();
    let parsed = Caster::parse("date_parsed").unwrap();
    let decimal = Caster::parse("decimal:2").unwrap();
    let stored = json!("2026-01-31");
    let typed = json!("31/01/26");
    let amount = json!("1234.5678");

    measure("dynamic date get", || date.get(&stored));
    measure("dynamic date_parsed set", || parsed.set(&typed));
    measure("dynamic decimal:2 get", || decimal.get(&amount));
}
