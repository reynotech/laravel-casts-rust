//! A cast and a value that both come from stored data: no input may panic or exhaust memory.
//! `cargo +nightly fuzz run dynamic`
#![no_main]

use laravel_casts::dynamic::{CastSet, Mode};
use libfuzzer_sys::fuzz_target;
use serde_json::{Map, Value};

fuzz_target!(|input: &str| {
    // The first line is the cast; the rest is the value, as JSON or as the text it is.
    let (spec, rest) = input.split_once('\n').unwrap_or((input, ""));
    let value = serde_json::from_str(rest).unwrap_or_else(|_| Value::String(rest.to_owned()));
    let Ok(casts) = CastSet::parse([("v", spec)]) else {
        return;
    };
    let mut row = Map::new();
    row.insert("v".into(), value);

    for mode in [Mode::Get, Mode::Set] {
        let _ = casts.apply(&row, mode);
    }
});
