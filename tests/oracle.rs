//! The dynamic casts against a real PHP `cast_array()` (PHP 8.5): 2,800 casts, values and modes.
//! `tests/fixtures/generate.php` makes `php_cast_oracle.json`; point `APP` at an application with that helper.
#![cfg(feature = "dynamic")]

use laravel_casts::dynamic::{Mode, cast_array};
use laravel_casts::{DateConfig, DatePatterns, configure};
use serde_json::{Map, Value, json};

#[test]
fn matches_php() {
    configure(DateConfig {
        value: DatePatterns {
            date: Some("d/m/Y".into()),
            date_time: Some("d/m/Y H:i".into()),
            ..DatePatterns::default()
        },
        ..DateConfig::default()
    })
    .unwrap();

    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/php_cast_oracle.json")).unwrap();
    let mut different = Vec::new();
    let mut skipped = 0;

    for case in &cases {
        let cast = case["cast"].as_str().unwrap();
        let mode = if case["mode"] == "set" {
            Mode::Set
        } else {
            Mode::Get
        };
        let mut data = Map::new();
        data.insert("v".into(), case["value"].clone());

        let ours = cast_array([("v", cast)], &data, mode).map(|row| row["v"].clone());

        let matches_php = match (&ours, case.get("result"), case.get("error")) {
            (Ok(ours), Some(php), _) => same_value(ours, php),
            (Err(_), None, Some(_)) => true,
            _ => false,
        };
        let same = if known_divergence(cast, &case["mode"], &case["value"]) {
            skipped += usize::from(!matches_php);
            // Not always PHP's answer, but always one answer: a change here must be noticed.
            ours.as_ref().ok() == Some(&instead_of_php(cast, &case["mode"], &case["value"]))
        } else {
            matches_php
        };

        if !same {
            different.push(format!(
                "{cast} {} {} => ours {} / php {}",
                case["mode"],
                case["value"],
                ours.map_or_else(|error| format!("error({error})"), |value| value.to_string()),
                case.get("result")
                    .map_or_else(|| format!("error({})", case["error"]), Value::to_string),
            ));
        }
    }

    // The known divergences are a small part of the table, and the README states how many.
    assert_eq!(
        skipped,
        139,
        "{skipped} of {} cases differ from PHP",
        cases.len()
    );
    println!("{skipped} of {} cases are known divergences", cases.len());

    assert!(
        different.is_empty(),
        "{} of {} differ:\n{}",
        different.len(),
        cases.len(),
        different.join("\n")
    );
}

/// What PHP does with a date that this port does not copy, on purpose:
///
/// * Carbon reads text that is only a number (`"1.5"`, `" 7"`, `"-5"`) and `false` as a moment in 1970 or as now. Here
///   they are not dates, so they are `null`.
/// * `createFromFormat('m/Y', '01/2026')` fills what the pattern lacks with *today's* day, so the result changes with
///   the calendar (`2026-01-02` on the 2nd). Here it is the first of the month.
/// * `createFromFormat` lets month 13 roll over into the next January. Here it is `null`.
fn known_divergence(cast: &str, mode: &Value, value: &Value) -> bool {
    if !cast.to_lowercase().contains("date") {
        return false;
    }

    let numeric_text = value.as_str().is_some_and(|text| {
        let digits = text.bytes().all(|byte| byte.is_ascii_digit());

        text.trim().parse::<f64>().is_ok() && !(digits && matches!(text.len(), 10 | 13))
    });

    numeric_text
        || *value == json!(false)
        || (is_month_year(cast)
            && *mode == "set"
            && value.as_str().is_some_and(|text| text.ends_with("/2026")))
}

/// `date_month_year`, or a cast whose set format is `m/Y`.
fn is_month_year(cast: &str) -> bool {
    cast.contains(",m/Y") || cast.ends_with("date_month_year")
}

/// What this port answers in a known divergence.
fn instead_of_php(cast: &str, mode: &Value, value: &Value) -> Value {
    let month_year = is_month_year(cast);

    if *mode == "set" && month_year && value.as_str().is_some_and(|text| text.ends_with("/2026")) {
        return match value.as_str() {
            Some("01/2026") => json!("2026-01-01"),
            _ => Value::Null,
        };
    }

    // Not a date: nothing, except where `set` does not parse and keeps what came.
    let parses = cast.contains(":true") || cast == "date_parsed" || month_year;

    if *mode == "set" && !parses {
        value.clone()
    } else {
        Value::Null
    }
}

/// `10` and `10.0` are the same number to PHP's `json_decode`, and `{}` and `[]` are the same empty array.
fn same_value(ours: &Value, php: &Value) -> bool {
    match (ours, php) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Object(a), Value::Array(b)) | (Value::Array(b), Value::Object(a)) => {
            a.is_empty() && b.is_empty()
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_value(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same_value(a, b)))
        }
        _ => ours == php,
    }
}
