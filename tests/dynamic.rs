//! Casts by name over JSON values: the tests of a PHP `cast_array()` helper, ported.
//! No database: the module needs none, only the date patterns the application configures at boot.
#![cfg(feature = "dynamic")]

use laravel_casts::dynamic::{Aliases, CastError, CastSet, Caster, Mode, cast_array};
use laravel_casts::{DateConfig, DatePatterns, configure};
use serde_json::{Value, json};
use std::sync::Once;

/// The patterns every test here is written for. One process, one setting: every test here assumes it.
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

fn get(cast: &str, value: Value) -> Value {
    boot();
    Caster::parse(cast).unwrap().get(&value).unwrap()
}

fn set(cast: &str, value: Value) -> Value {
    boot();
    Caster::parse(cast).unwrap().set(&value).unwrap()
}

fn row(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn reads_with_the_cast() {
    assert_eq!(get("integer", json!("5")), json!(5));
    assert_eq!(get("float", json!("1.5")), json!(1.5));
    assert_eq!(get("boolean", json!(1)), json!(true));
    assert_eq!(get("string", json!(5)), json!("5"));
    assert_eq!(get("array", json!(r#"["a"]"#)), json!(["a"]));
    assert_eq!(get("decimal:2", json!("1.5")), json!("1.50"));
}

#[test]
fn prepares_to_store_with_the_cast() {
    assert_eq!(set("boolean", json!(true)), json!(true));
    assert_eq!(set("array", json!(["a"])), json!(r#"["a"]"#));
    assert_eq!(set("json", json!({ "a": 1 })), json!(r#"{"a":1}"#));
}

#[test]
fn a_decimal_without_places_has_two_and_rounds_half_away_from_zero() {
    assert_eq!(get("decimal", json!("1.5")), json!("1.50"));
    assert_eq!(get("decimal:2", json!("1.005")), json!("1.01"));
    assert_eq!(get("decimal:2", json!("-1.005")), json!("-1.01"));
    assert_eq!(get("decimal:0", json!("2.5")), json!("3"));
    assert_eq!(get("decimal:2", json!(1.5)), json!("1.50"));
    assert_eq!(get("decimal:2", json!("-0.001")), json!("0.00"));
}

#[test]
fn numbers_are_read_as_php_reads_them() {
    assert_eq!(get("integer", json!("12abc")), json!(12));
    assert_eq!(get("integer", json!("abc")), json!(0));
    assert_eq!(get("integer", json!("1e3")), json!(1000));
    assert_eq!(get("integer", json!("  7")), json!(7));
    assert_eq!(get("integer", json!(1.9)), json!(1));
    assert_eq!(get("integer", json!(true)), json!(1));
    // PHP makes an array an integer, 0 when it is empty and 1 when it is not.
    assert_eq!(get("integer", json!([])), json!(0));
    assert_eq!(get("integer", json!(["a"])), json!(1));
    assert_eq!(get("float", json!("2.5kg")), json!(2.5));
    assert_eq!(get("float", json!(".5")), json!(0.5));
    assert_eq!(get("float", json!("-")), json!(0.0));
    assert_eq!(get("string", json!(1.5)), json!("1.5"));
    assert_eq!(get("string", json!(10.0)), json!("10"));
    assert_eq!(get("string", json!(true)), json!("1"));
    assert_eq!(get("string", json!(false)), json!(""));
}

#[test]
fn text_is_a_boolean_only_when_a_form_would_say_so() {
    for cast in ["bool", "boolean"] {
        for (value, expected) in [
            (json!("false"), false),
            (json!("no"), false),
            (json!("off"), false),
            (json!("unknown"), false),
            (json!("0"), false),
            (json!("true"), true),
            (json!("YES"), true),
            (json!("on"), true),
            (json!(1), true),
            (json!(0), false),
        ] {
            assert_eq!(get(cast, value.clone()), json!(expected), "{cast} {value}");
        }
    }
}

#[test]
fn json_casts_read_text_and_pass_arrays_through() {
    assert_eq!(get("array", json!(["a"])), json!(["a"]));
    assert_eq!(get("collection", json!(r#"["a"]"#)), json!(["a"]));
    assert_eq!(get("array", json!("not json")), json!([]));
    assert_eq!(get("json", json!("null")), json!([]));
    assert_eq!(get("object", json!("")), json!({}));
    assert_eq!(get("object", json!(r#"{"a":1}"#)), json!({ "a": 1 }));
    // PHP decodes `(string) $value`: a number is read from its own text, `true` is `1`, `false` is nothing.
    assert_eq!(get("array", json!(5)), json!(5));
    assert_eq!(get("json", json!(true)), json!(1));
    assert_eq!(get("array", json!(false)), json!([]));
    // A collection of one thing is a list of it.
    assert_eq!(get("collection", json!("5")), json!([5]));
    // An object cast wants text.
    assert!(Caster::parse("object").unwrap().get(&json!(["a"])).is_err());
    // `null` stays `null` going in.
    assert_eq!(set("array", Value::Null), Value::Null);
}

#[test]
fn json_is_written_as_laravel_writes_it() {
    // `json_encode` escapes slashes and non-ASCII; `json:unicode` keeps the characters.
    assert_eq!(
        set("array", json!({ "n": "a/b é 😀" })),
        // Backslash, `u`, and the code units: `\u00e9` and the surrogate pair of the emoji.
        json!("{\"n\":\"a\\/b \\u00e9 \\ud83d\\ude00\"}")
    );
    assert_eq!(
        set("json:unicode", json!({ "n": "a/b é" })),
        json!("{\"n\":\"a\\/b é\"}")
    );
}

#[test]
fn nothing_stays_nothing_and_no_cast_changes_nothing() {
    for cast in [
        "integer",
        "float",
        "boolean",
        "string",
        "decimal",
        "array",
        "date",
        "DateTimeCast",
    ] {
        assert_eq!(get(cast, Value::Null), Value::Null, "{cast}");
    }

    for cast in ["", "  "] {
        // An empty cast is none; spaces are an unknown name.
        if cast.is_empty() {
            assert_eq!(get(cast, json!("5")), json!("5"));
            assert_eq!(set(cast, json!("5")), json!("5"));
        } else {
            assert!(Caster::parse(cast).is_err());
        }
    }
}

#[test]
fn the_date_aliases_resolve() {
    assert_eq!(get("date", json!("2026-01-31")), json!("31/01/2026"));
    assert_eq!(
        get("date_month_year", json!("2026-01-31")),
        json!("01/2026")
    );
    assert_eq!(set("date", json!("2026-01-31")), json!("2026-01-31"));
    assert_eq!(get("date", json!("")), Value::Null);
    assert_eq!(get("date", json!("never")), Value::Null);
}

#[test]
fn a_date_cast_with_arguments_parses_what_comes_in() {
    // `date:true`: the alias, plus the argument of the cast.
    assert_eq!(set("date:true", json!("31/01/2026")), json!("2026-01-31"));
    assert_eq!(set("date_parsed", json!("31/01/2026")), json!("2026-01-31"));
    // The storage format is also welcome.
    assert_eq!(set("date_parsed", json!("2026-01-31")), json!("2026-01-31"));
    // `DateCast::SETONLYMONTHYEAR`, with a fourth argument PHP ignores.
    assert_eq!(
        set(
            r"ReynoTECH\QueryBuilderCustom\Casts\DateCast:true,m/Y,m/Y,1",
            json!("01/2026")
        ),
        json!("2026-01-01")
    );
    assert_eq!(set("date_month_year", json!("13/2026")), Value::Null);
    // The set format is the third argument; without it, the configured one.
    assert_eq!(
        set("DateCast:true,d.m.Y", json!("31/01/2026")),
        json!("2026-01-31")
    );
    assert_eq!(
        set("DateCast:true,d.m.Y,d.m.Y", json!("31/01/2026")),
        Value::Null
    );
    assert_eq!(
        get("DateCast:false,d.m.Y", json!("2026-01-31")),
        json!("31.01.2026")
    );
    assert_eq!(set("date_parsed", json!("")), Value::Null);
    // Without parsing, a text is stored as it came: the day and the month may be the wrong way round later.
    assert_eq!(set("date", json!("31/01/2026")), json!("31/01/2026"));
}

#[test]
fn dates_are_read_from_the_shapes_carbon_reads() {
    for value in [
        json!("2026-01-31"),
        json!("2026-01-31 10:00:00"),
        json!("2026-01-31T10:00:00"),
        json!("2026-01-31T10:00:00Z"),
        json!("2026-01-31T10:00:00-06:00"),
        json!("2026-01-31T10:00:00.250+0200"),
        json!("2026/01/31"),
        json!(1_769_853_600),
        json!("1769853600"),
        json!("1769853600000"),
    ] {
        assert_eq!(get("date", value.clone()), json!("31/01/2026"), "{value}");
    }

    assert_eq!(
        get("DateTimeCast", json!("2026-01-31T10:05:00-06:00")),
        json!("31/01/2026 10:05")
    );
    assert_eq!(
        get("DateTimeCast", json!(1_769_853_600)),
        json!("31/01/2026 10:00")
    );
    assert_eq!(get("date", json!(true)), Value::Null);
}

#[test]
fn a_date_time_cast_keeps_the_time() {
    assert_eq!(
        get("DateTimeCast", json!("2026-01-31 10:05:00")),
        json!("31/01/2026 10:05")
    );
    assert_eq!(
        set(
            "DateTimeCast:true,d/m/Y H:i,d/m/Y H:i",
            json!("31/01/2026 10:05")
        ),
        json!("2026-01-31 10:05:00")
    );
    // `DateTimeCast::TOONLYDATE`: a day typed into a date-time column.
    assert_eq!(
        set("DateTimeCast:true,d/m/y,d/m/y", json!("31/01/26")),
        json!("2026-01-31 00:00:00")
    );
}

#[test]
fn a_cast_is_reused_without_leaking_one_value_into_the_next() {
    boot();
    let date = Caster::parse("date").unwrap();

    assert_eq!(date.get(&json!("2026-01-31")).unwrap(), json!("31/01/2026"));
    assert_eq!(date.get(&json!("2026-02-28")).unwrap(), json!("28/02/2026"));
    assert_eq!(date.get(&Value::Null).unwrap(), Value::Null);
    assert_eq!(date.set(&json!("2026-03-31")).unwrap(), json!("2026-03-31"));
    assert_eq!(date.get(&json!("2026-04-30")).unwrap(), json!("30/04/2026"));
}

#[test]
fn the_aliases_are_yours_to_choose() {
    boot();
    let aliases = Aliases::none().with("day", "DateCast:true,d.m.Y,d.m.Y");

    assert_eq!(
        Caster::parse_with("day", &aliases)
            .unwrap()
            .get(&json!("2026-01-31"))
            .unwrap(),
        json!("31.01.2026")
    );
    // Without the defaults, `date` is not a name.
    assert!(matches!(
        Caster::parse_with("date", &Aliases::none()),
        Err(CastError::Unsupported(_))
    ));
}

#[test]
fn what_cannot_be_read_is_an_error_not_a_guess() {
    assert!(
        matches!(Caster::parse("timestamp"), Err(CastError::Unsupported(name)) if name == "timestamp")
    );
    assert!(matches!(
        Caster::parse("decimal:two"),
        Err(CastError::Invalid { .. })
    ));
    assert!(matches!(
        Caster::parse("DateCast:true,Y-m-d q"),
        Err(CastError::Invalid { .. })
    ));
    assert!(Caster::parse("float").unwrap().get(&json!([1])).is_err());
    assert!(
        Caster::parse("date")
            .unwrap()
            .get(&json!(["2026-01-31"]))
            .is_err()
    );
    assert!(
        Caster::parse("date_parsed")
            .unwrap()
            .set(&json!({}))
            .is_err()
    );
    assert!(
        Caster::parse("decimal")
            .unwrap()
            .get(&json!("abc"))
            .is_err()
    );
    assert!(Caster::parse("decimal").unwrap().get(&json!({})).is_err());
}

#[test]
fn cast_array_casts_the_fields_that_have_a_cast_and_leaves_the_rest() {
    boot();
    let data = row(
        json!({ "copies": "3", "price": "1.5", "done": "yes", "note": "x", "issued": "2026-01-31" }),
    );
    let casts = [
        ("copies", "integer"),
        ("price", "float"),
        ("done", "boolean"),
        ("issued", "date"),
        ("ghost", "integer"),
    ];

    let got = cast_array(casts, &data, Mode::Get).unwrap();

    assert_eq!(got["copies"], json!(3));
    assert_eq!(got["price"], json!(1.5));
    assert_eq!(got["done"], json!(true));
    assert_eq!(got["issued"], json!("31/01/2026"));
    assert_eq!(got["note"], json!("x"));
    assert!(!got.contains_key("ghost"));
    // The data it was given is not touched.
    assert_eq!(data["copies"], json!("3"));
}

#[test]
fn cast_array_sets_and_tidies_what_a_form_sends() {
    boot();
    let data = row(json!({
        "copies": "7", "price": "1.5", "weight": "2", "done": "on", "refused": "no", "when": "31/01/2026",
        "tags": ["a", "b"], "int": "9", "bool": "yes", "year": "2026"
    }));
    let casts = [
        ("copies", "integer"),
        ("price", "float"),
        ("weight", "double"),
        ("done", "boolean"),
        ("refused", "boolean"),
        ("when", "date:true"),
        ("tags", "array"),
        ("int", "int"),
        ("bool", "bool"),
        ("year", "string"),
    ];

    let got = cast_array(casts, &data, Mode::Set).unwrap();

    assert_eq!(got["copies"], json!(7));
    assert_eq!(got["price"], json!(1.5));
    assert_eq!(got["weight"], json!(2.0));
    assert_eq!(got["done"], json!(true));
    assert_eq!(got["refused"], json!(false));
    assert_eq!(got["when"], json!("2026-01-31"));
    assert_eq!(got["tags"], json!(r#"["a","b"]"#));
    // `int`, `bool` and `string` are Eloquent's, which stores them as they come: only the four exact names are tidied.
    assert_eq!(got["int"], json!("9"));
    assert_eq!(got["bool"], json!("yes"));
    assert_eq!(got["year"], json!("2026"));
}

#[test]
fn an_empty_text_is_not_zero() {
    boot();
    // In a dictionary the `0` is an answer, and an empty field is not that answer.
    let data = row(json!({ "a": "", "b": "", "c": "", "d": "", "e": "", "answers": 0 }));
    let casts = [
        ("a", "float"),
        ("b", "integer"),
        ("c", "boolean"),
        ("d", "double"),
        ("e", "string"),
        ("answers", "integer"),
    ];

    for mode in [Mode::Get, Mode::Set] {
        let got = cast_array(casts, &data, mode).unwrap();

        for field in ["a", "b", "c", "d", "e"] {
            assert_eq!(got[field], json!(""), "{field} {mode:?}");
        }

        assert_eq!(got["answers"], json!(0));
    }
}

#[test]
fn cast_array_says_which_cast_it_could_not_read() {
    let data = row(json!({ "a": 1 }));

    assert!(matches!(
        cast_array([("a", "timestamp")], &data, Mode::Get),
        Err(CastError::Unsupported(_))
    ));
    assert!(
        CastSet::parse([("a", "integer")])
            .unwrap()
            .get("a")
            .is_some()
    );
}

#[test]
fn the_eloquent_date_casts_are_our_own() {
    // `datetime` and `immutable_datetime` are `DateTimeCast`; `immutable_date` is `DateCast`; `date` already was.
    assert_eq!(
        get("datetime", json!("2026-01-31 10:05:00")),
        json!("31/01/2026 10:05")
    );
    assert_eq!(
        get("immutable_datetime", json!("2026-01-31T10:05:00Z")),
        json!("31/01/2026 10:05")
    );
    assert_eq!(
        get("immutable_date", json!("2026-01-31")),
        json!("31/01/2026")
    );
    // The arguments are the cast's: `setParsing,getFormat,setFormat`.
    assert_eq!(
        set(
            "datetime:true,d/m/Y H:i,d/m/Y H:i",
            json!("31/01/2026 10:05")
        ),
        json!("2026-01-31 10:05:00")
    );
    assert_eq!(
        get("datetime:false,Y-m-d H:i", json!("2026-01-31 10:05:00")),
        json!("2026-01-31 10:05")
    );
    // Replaceable like any alias.
    assert!(Caster::parse_with("datetime", &Aliases::none()).is_err());
}
