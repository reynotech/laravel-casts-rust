//! A whole form through the casts by name: an invented book form, the same through `cast_array()` in PHP and here,
//! compared as stored (`set`) and as shown (`get`). `tests/fixtures/generate_form.php` makes `php_form.json`.
#![cfg(feature = "dynamic")]

use laravel_casts::dynamic::{CastSet, Caster, Mode};
use laravel_casts::{DateConfig, DatePatterns, configure};
use serde_json::{Map, Value, json};

fn boot() {
    configure(DateConfig {
        value: DatePatterns {
            date: Some("d/m/Y".into()),
            date_time: Some("d/m/Y H:i".into()),
            ..DatePatterns::default()
        },
        ..DateConfig::default()
    })
    .unwrap();
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

/// A form normalizer as an application writes it, over the casts the fields declare. The generator does the same.
fn normalize(form: &Map<String, Value>, fields: &[Value]) -> Map<String, Value> {
    let month_precision: Vec<&str> = fields
        .iter()
        .filter(|field| field["dateOptions"]["precision"] == "month")
        .filter_map(|field| field["name"].as_str())
        .collect();

    // "MM/YYYY" becomes the first of the month, before the generic cast; what cannot be read is left as it came.
    let month = Caster::parse("date_month_year").unwrap();
    let mut data = form.clone();

    for name in &month_precision {
        let Some(value) = data.get_mut(*name) else {
            continue;
        };

        if value.as_str().is_some_and(|text| !text.is_empty()) {
            let stored = month.set(value).unwrap();

            if !stored.is_null() {
                *value = stored;
            }
        }
    }

    let casts: Vec<(String, String)> = fields
        .iter()
        .filter(|field| {
            field["type"] != "table" && !month_precision.contains(&field["name"].as_str().unwrap())
        })
        .filter_map(|field| {
            Some((
                field["name"].as_str()?.to_owned(),
                field["backend"]["cast"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let allowed: Vec<&str> = fields
        .iter()
        .filter_map(|field| field["name"].as_str())
        .collect();

    let cast = CastSet::parse(casts.clone())
        .unwrap()
        .apply(&data, Mode::Set)
        .unwrap();

    cast.into_iter()
        .filter(|(key, _)| allowed.contains(&key.as_str()))
        .map(|(key, value)| {
            let cast = casts
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, cast)| cast.as_str());
            let typed = !value.is_null() && value != json!("");

            let value = match (cast, typed) {
                (Some("float"), true) => {
                    json!(Caster::parse("float").unwrap().get(&value).unwrap())
                }
                (Some("integer"), true) => Caster::parse("integer").unwrap().get(&value).unwrap(),
                _ => value,
            };

            (key, value)
        })
        .collect()
}

#[test]
fn forms_come_out_as_php_makes_them() {
    boot();

    let fixture: Value = serde_json::from_str(include_str!("fixtures/php_form.json")).unwrap();
    let fields = fixture["fields"].as_array().unwrap();
    let every_cast: Vec<(String, String)> = fields
        .iter()
        .filter_map(|field| {
            Some((
                field["name"].as_str()?.to_owned(),
                field["backend"]["cast"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let mut wrong = Vec::new();

    for case in fixture["cases"].as_array().unwrap() {
        let form = case["form"].as_object().unwrap();
        let stored = normalize(form, fields);

        // PHP lets `99/99/9999` overflow into a date and stores `10007-06-07` (a year 10007). Here it is not a date.
        if case["name"] == "a date that is not one" {
            assert_eq!(
                case["stored"]["purchased_on"], "10007-06-07",
                "the PHP of this fixture changed"
            );
            assert_eq!(
                Value::Object(stored),
                json!({ "purchased_on": null, "renews_on": null })
            );
            continue;
        }

        if !same(&Value::Object(stored.clone()), &case["stored"]) {
            wrong.push(format!(
                "{} (stored)\n  ours {}\n  php  {}",
                case["name"],
                Value::Object(stored.clone()),
                case["stored"]
            ));
        }

        // What the screen reads back is cast from what PHP stored, so a difference above does not hide this one.
        let php_stored = case["stored"].as_object().unwrap();
        let shown = CastSet::parse(every_cast.clone())
            .unwrap()
            .apply(php_stored, Mode::Get)
            .unwrap();

        if !same(&Value::Object(shown.clone()), &case["shown"]) {
            wrong.push(format!(
                "{} (shown)\n  ours {}\n  php  {}",
                case["name"],
                Value::Object(shown),
                case["shown"]
            ));
        }
    }

    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
