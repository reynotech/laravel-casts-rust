//! Regressions found by the audit (`LC-*`). No database and no application.
#![cfg(feature = "dynamic")]

use laravel_casts::dynamic::{
    AttributeCast, CastError, Caster, Mode, Registry, cast_array, cast_array_in,
};
use laravel_casts::{DateCast, DateConfig, DatePatterns, Parsed, configure};
use serde_json::{Value, json};
use std::sync::Once;

/// One process, one setting: every test here assumes it.
fn boot() {
    static ONCE: Once = Once::new();

    ONCE.call_once(|| {
        configure(DateConfig {
            value: DatePatterns {
                date: Some("d/m/Y".into()),
                date_time: Some("d/m/Y H:i".into()),
                ..DatePatterns::default()
            },
            ..DateConfig::default()
        })
        .unwrap();
    });
}

fn get(cast: &str, value: Value) -> Result<Value, CastError> {
    boot();
    Caster::parse(cast).unwrap().get(&value)
}

fn set(cast: &str, value: Value) -> Value {
    boot();
    Caster::parse(cast).unwrap().set(&value).unwrap()
}

fn one(cast: &str, value: Value, mode: Mode) -> Value {
    boot();
    let mut data = serde_json::Map::new();
    data.insert("v".into(), value);
    cast_array([("v", cast)], &data, mode).unwrap()["v"].clone()
}

// LC-002: the number of places comes from stored data, so it is bounded.
#[test]
fn decimal_places_are_bounded() {
    for places in ["0", "2", "30", "65"] {
        assert!(Caster::parse(&format!("decimal:{places}")).is_ok());
    }

    for places in [
        "66",
        "65536",
        "9223372036854775807",
        "18446744073709551615",
        "99999999999999999999999999",
        "-1",
        "",
    ] {
        assert!(
            matches!(
                Caster::parse(&format!("decimal:{places}")),
                Err(CastError::Invalid { .. })
            ),
            "decimal:{places}"
        );
    }
}

// LC-002: so is the size of the number itself, in every `laravel-rust` version.
#[test]
fn decimal_values_are_bounded() {
    for value in ["1e1001", "1e-1001", "1e9223372036854775807", "1e1000000000"] {
        assert!(get("decimal:2", json!(value)).is_err(), "{value}");
    }
    assert!(get("decimal:2", json!("9".repeat(1025))).is_err());
    assert!(get("decimal:2", json!("1_000")).is_err());
    assert_eq!(get("decimal:2", json!("1e-1000")).unwrap(), json!("0.00"));
    assert_eq!(
        get("decimal:0", json!("1e1000"))
            .unwrap()
            .as_str()
            .unwrap()
            .len(),
        1001
    );
}

// LC-024: a small number came out in scientific notation, padded with zeros after the exponent.
#[test]
fn decimals_are_never_written_in_scientific_notation() {
    for (cast, value, expected) in [
        ("decimal:10", "0.0000001", "0.0000001000"),
        ("decimal:20", "0.000000000001", "0.00000000000100000000"),
        ("decimal:8", "0.00000012", "0.00000012"),
        ("decimal:30", "-1e-30", "-0.000000000000000000000000000001"),
        ("decimal:2", "1e20", "100000000000000000000.00"),
        ("decimal:3", "-0.0004", "0.000"),
        ("decimal:3", "-0.0005", "-0.001"),
    ] {
        assert_eq!(
            get(cast, json!(value)).unwrap(),
            json!(expected),
            "{cast} {value}"
        );
    }
}

// Property: half away from zero, checked against integer arithmetic on generated numbers.
#[test]
fn decimal_rounding_matches_integer_arithmetic() {
    fn plain(units: i128, scale: u32) -> String {
        let sign = if units < 0 { "-" } else { "" };
        let one = 10_u128.pow(scale);
        let magnitude = units.unsigned_abs();
        if scale == 0 {
            format!("{sign}{magnitude}")
        } else {
            let width = scale as usize;
            format!("{sign}{}.{:0width$}", magnitude / one, magnitude % one)
        }
    }

    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    for _ in 0..5_000 {
        let digits = u32::try_from(next() % 15).unwrap();
        let mut units = i128::from(next() % 10_u64.pow(digits + 1));
        if next() % 2 == 0 {
            units = -units;
        }
        let scale = u32::try_from(next() % 12).unwrap();
        let places = u32::try_from(next() % 12).unwrap();

        let rounded = if places >= scale {
            units * 10_i128.pow(places - scale)
        } else {
            let unit = 10_i128.pow(scale - places);
            let half = if units < 0 { -(unit / 2) } else { unit / 2 };
            (units + half) / unit
        };
        let value = plain(units, scale);

        assert_eq!(
            get(&format!("decimal:{places}"), json!(value)).unwrap(),
            json!(plain(rounded, places)),
            "decimal:{places} {value}"
        );
    }
}

// LC-003: `createFromFormat` reads numbers without their leading zeros.
#[test]
fn unpadded_dates_are_read_as_php_reads_them() {
    assert_eq!(set("date_parsed", json!("1/2/2026")), json!("2026-02-01"));
    assert_eq!(set("date_month_year", json!("1/2026")), json!("2026-01-01"));
    assert_eq!(
        set(
            "DateTimeCast:true,d/m/Y H:i,d/m/Y H:i",
            json!("1/2/2026 9:05")
        ),
        json!("2026-02-01 09:05:00")
    );
    assert_eq!(set("DateCast:true,d.m.y", json!("1.2.26")), Value::Null);
    assert_eq!(
        set("DateCast:true,d.m.y,d.m.y", json!("1.2.26")),
        json!("2026-02-01")
    );
    assert_eq!(get("date", json!("2026-1-5")).unwrap(), json!("05/01/2026"));
}

#[test]
fn leniency_does_not_invent_dates() {
    for value in [
        // PHP rolls it over into March; this port refuses it.
        "31/2/2026",
        // PHP reads year 26 here.
        "5/2/26",
        "1/13/2026",
        "1/2/2026x",
        "1/2",
        "//2026",
    ] {
        assert_eq!(set("date_parsed", json!(value)), Value::Null, "{value}");
    }
    assert_eq!(set("date_month_year", json!("13/2026")), Value::Null);
    // PHP moves the date to the weekday named; a wrong day name is refused here.
    assert_eq!(
        set("DateCast:true,D d/m/Y,D d/m/Y", json!("Mon 31/01/2026")),
        Value::Null
    );
    // A 12-hour clock without a meridiem is ambiguous.
    assert_eq!(
        set(
            "DateTimeCast:true,d/m/Y h:i,d/m/Y h:i",
            json!("1/2/2026 9:05")
        ),
        Value::Null
    );
}

// LC-003 and LC-011: the typed casts read the request with the same rule.
#[test]
fn typed_and_dynamic_casts_share_the_parsing_rule() {
    boot();

    for (text, expected) in [
        ("31/01/2026", Some("2026-01-31")),
        ("1/2/2026", Some("2026-02-01")),
        ("2026-01-31", Some("2026-01-31")),
        ("31/2/2026", None),
        ("5/2/26", None),
        ("never", None),
    ] {
        let typed = serde_json::from_value::<DateCast<Parsed>>(json!(text))
            .ok()
            .map(|cast| cast.date().to_string());
        let dynamic = set("date_parsed", json!(text));

        assert_eq!(typed.as_deref(), expected, "typed {text}");
        assert_eq!(dynamic.as_str(), expected, "dynamic {text}");
    }

    // Without `Parsed` only the storage format is read, as before.
    assert!(serde_json::from_value::<DateCast>(json!("1/2/2026")).is_err());
}

// LC-006: PHP's `(int)` is exact, and a number that does not fit is not another number.
#[test]
fn integers_keep_their_digits() {
    for (value, expected) in [
        (json!("9007199254740993"), json!(9_007_199_254_740_993_i64)),
        (json!(" -9223372036854775808"), json!(i64::MIN)),
        (json!("18446744073709551615"), json!(u64::MAX)),
        (json!(u64::MAX), json!(u64::MAX)),
        (
            json!("9007199254740993abc"),
            json!(9_007_199_254_740_993_i64),
        ),
        (json!("1e3"), json!(1000)),
        (json!("12.9"), json!(12)),
        (json!("-0"), json!(0)),
    ] {
        assert_eq!(get("integer", value.clone()).unwrap(), expected, "{value}");
        assert_eq!(
            one("integer", value.clone(), Mode::Set),
            expected,
            "{value}"
        );
    }

    for value in [
        json!("18446744073709551616"),
        json!("-9223372036854775809"),
        json!("1e300"),
        json!(1e300),
    ] {
        assert!(get("integer", value.clone()).is_err(), "{value}");
        // Stored as it came, for the column or a validation rule to refuse.
        assert_eq!(one("integer", value.clone(), Mode::Set), value, "{value}");
    }
}

#[derive(Debug)]
struct Mine;

impl AttributeCast for Mine {
    fn get(&self, _: &Value) -> Result<Value, CastError> {
        Ok(json!("mine"))
    }
    fn set(&self, _: &Value) -> Result<Value, CastError> {
        Ok(json!("mine"))
    }
}

// LC-012: a registered name is read before an alias of the same name.
#[test]
fn a_registered_name_wins_over_an_alias() {
    boot();
    let data = json!({ "v": "2026-01-31" }).as_object().unwrap().clone();

    for name in [
        "date",
        "date_parsed",
        "date_month_year",
        "datetime",
        "immutable_datetime",
        "immutable_date",
    ] {
        let registry = Registry::new().with(name, |_| Ok(Box::new(Mine)));
        let read = cast_array_in([("v", name)], &registry, &data, Mode::Get).unwrap();

        assert_eq!(read["v"], json!("mine"), "{name}");
    }

    // And registering what an alias stands for still replaces it.
    let registry = Registry::new().with("DateCast", |_| Ok(Box::new(Mine)));
    let read = cast_array_in([("v", "date")], &registry, &data, Mode::Get).unwrap();
    assert_eq!(read["v"], json!("mine"));
}

// LC-018: only a zone may follow the time.
#[test]
fn only_a_zone_is_cut_after_the_time() {
    for zone in ["", "Z", "-06:00", "-0600", "+02", "+14:00"] {
        assert_eq!(
            get("DateTimeCast", json!(format!("2026-01-31T10:05:00{zone}"))).unwrap(),
            json!("31/01/2026 10:05"),
            "{zone}"
        );
    }

    for junk in ["-banana", "+99", "-6", "+02:99", "-06:00x", "+0200junk"] {
        assert_eq!(
            get("DateTimeCast", json!(format!("2026-01-31 10:05{junk}"))).unwrap(),
            Value::Null,
            "{junk}"
        );
    }
}

// LC-030: the dynamic casts refuse the same junk.
#[test]
fn nothing_before_a_meridiem_is_thrown_away() {
    let cast = "DateTimeCast:true,d/m/Y h:i A,d/m/Y h:i A";

    for text in ["1/2/2026 9:05 xx 77 pm", "1/2/2026 9:05:59 pm"] {
        assert_eq!(set(cast, json!(text)), Value::Null, "{text}");
    }
    assert_eq!(
        set(cast, json!("1/2/2026 9:05 pm")),
        json!("2026-02-01 21:05:00")
    );
    // The seconds that `h:i A` has no place for.
    assert_eq!(
        set(
            "DateTimeCast:true,d/m/y h:i A,d/m/y h:i A",
            json!("10/02/26 09:05:59 PM")
        ),
        Value::Null
    );
}

// LC-031: a second argument list is not appended to the one an alias already has.
#[test]
fn an_alias_with_arguments_takes_no_more() {
    for spec in ["date_parsed:true", "date_month_year:true"] {
        for error in [
            Caster::parse(spec).unwrap_err(),
            Registry::new().parse(spec).unwrap_err(),
        ] {
            assert!(
                matches!(error, CastError::Invalid { .. }),
                "{spec}: {error}"
            );
        }
    }

    // On their own, and an alias without arguments with its own, as before.
    assert_eq!(set("date_parsed", json!("31/01/2026")), json!("2026-01-31"));
    assert_eq!(set("date:true", json!("31/01/2026")), json!("2026-01-31"));

    // A cast registered under the name as written still gets its arguments.
    let mine = Registry::new().with("date_parsed", |arguments| {
        Err(CastError::Rejected(format!("{arguments:?}")))
    });
    assert_eq!(
        mine.parse("date_parsed:x").unwrap_err(),
        CastError::Rejected("Some(\"x\")".into())
    );
}

// LC-032: JSON too deep to be read is an error, not an empty list that a rewrite would store.
#[test]
fn json_that_is_too_deep_is_not_read_as_empty() {
    let nested = |depth: usize| json!(format!("{}1{}", "[".repeat(depth), "]".repeat(depth)));

    assert_ne!(get("array", nested(127)).unwrap(), json!([]));
    for cast in ["array", "json", "object", "collection"] {
        let error = get(cast, nested(128)).unwrap_err();
        assert!(
            matches!(error, CastError::Invalid { .. }),
            "{cast}: {error}"
        );
    }

    // Brackets inside a string are not depth, and what is not JSON is still read as nothing.
    let flat = json!(format!("[\"{}\"]", "[{".repeat(200)));
    assert_eq!(get("array", flat).unwrap().as_array().unwrap().len(), 1);
    assert_eq!(get("array", json!("not json")).unwrap(), json!([]));
}
