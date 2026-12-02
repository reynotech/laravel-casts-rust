//! `AttributeCast`: casts of your own by name, beside the built-in ones.
#![cfg(feature = "dynamic")]

use laravel_casts::CastError;
use laravel_casts::dynamic::{AttributeCast, CastSet, Mode, Registry};
use serde_json::{Map, json};

#[derive(Debug)]
struct Shout(String);

impl AttributeCast for Shout {
    fn get(&self, value: &serde_json::Value) -> Result<serde_json::Value, CastError> {
        Ok(json!(format!(
            "{}{}",
            value.as_str().unwrap_or_default().to_uppercase(),
            self.0
        )))
    }
    fn set(&self, value: &serde_json::Value) -> Result<serde_json::Value, CastError> {
        Ok(value.clone())
    }
}

fn row(value: serde_json::Value) -> Map<String, serde_json::Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn a_registered_cast_gets_its_arguments_and_lives_beside_the_built_in_ones() {
    let registry = Registry::new().with("shout", |arguments| {
        Ok(Box::new(Shout(arguments.unwrap_or("!").to_owned())))
    });
    let casts = CastSet::parse_in(
        [
            ("a", "shout"),
            ("b", "shout:?"),
            ("c", "integer"),
            ("d", "date"),
        ],
        &registry,
    )
    .unwrap();
    let read = casts
        .apply(
            &row(json!({ "a": "hi", "b": "hi", "c": "7", "d": "2026-01-31", "e": 1 })),
            Mode::Get,
        )
        .unwrap();

    assert_eq!(read["a"], json!("HI!"));
    assert_eq!(read["b"], json!("HI?"));
    assert_eq!(read["c"], json!(7));
    assert_eq!(read["d"], json!("31/01/26"));
    assert_eq!(read["e"], json!(1));
}

#[test]
fn an_alias_can_point_at_a_registered_cast() {
    let registry = Registry::new()
        .with_aliases(laravel_casts::dynamic::Aliases::none().with("loud", "shout:#"))
        .with("shout", |arguments| {
            Ok(Box::new(Shout(arguments.unwrap_or_default().to_owned())))
        });
    let casts = CastSet::parse_in([("a", "loud")], &registry).unwrap();

    assert_eq!(
        casts.apply(&row(json!({ "a": "x" })), Mode::Get).unwrap()["a"],
        json!("X#")
    );
}

#[test]
fn a_cast_set_by_hand_and_an_unknown_name() {
    let casts = CastSet::default().with("a", Shout("?".into()));

    assert_eq!(
        casts.apply(&row(json!({ "a": "x" })), Mode::Get).unwrap()["a"],
        json!("X?")
    );
    assert!(casts.get("a").is_some() && casts.get("b").is_none());
    assert!(matches!(
        CastSet::parse_in([("a", "shout")], &Registry::new()),
        Err(CastError::Unsupported(_))
    ));
}

#[tokio::test]
async fn the_default_set_async_is_set() {
    let casts = CastSet::default().with("a", Shout(String::new()));

    assert_eq!(
        casts
            .apply_async(&row(json!({ "a": "x" })), Mode::Set)
            .await
            .unwrap()["a"],
        json!("x")
    );
}

#[test]
fn cast_array_takes_objects_texts_and_a_registry() {
    use laravel_casts::dynamic::{Spec, cast_array, cast_array_in};

    let data = row(json!({ "a": "hi", "b": "7" }));

    // Only objects: no wrapper needed.
    let read = cast_array([("a", Shout("!".into()))], &data, Mode::Get).unwrap();
    assert_eq!(read["a"], json!("HI!"));

    // Texts and objects in one list.
    let read = cast_array(
        [
            ("a", Spec::from(Shout("?".into()))),
            ("b", Spec::from("integer")),
        ],
        &data,
        Mode::Get,
    )
    .unwrap();
    assert_eq!((&read["a"], &read["b"]), (&json!("HI?"), &json!(7)));

    // A registry, for the names that are yours.
    let registry = Registry::new().with("shout", |_| Ok(Box::new(Shout("#".into()))));
    let read = cast_array_in([("a", "shout")], &registry, &data, Mode::Get).unwrap();
    assert_eq!(read["a"], json!("HI#"));
}

#[test]
fn the_casts_macro_mixes_texts_and_objects() {
    let data = row(json!({ "a": "hi", "b": "7" }));
    let casts = laravel_casts::casts! {
        "a" => Shout("?".into()),
        "b" => "integer",
    };

    let set = CastSet::parse(casts.clone()).unwrap();
    assert_eq!(set.apply(&data, Mode::Get).unwrap()["a"], json!("HI?"));
    assert_eq!(
        laravel_casts::dynamic::cast_array(casts, &data, Mode::Get).unwrap()["b"],
        json!(7)
    );
}
