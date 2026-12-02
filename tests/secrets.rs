//! `hashed` and `encrypted`, which the framework implements: `laravel::hash` and `laravel::crypt`. They read the
//! application's `APP_KEY` and bcrypt rounds, so these tests run inside one. The payloads in
//! `tests/fixtures/php_secrets.json` were made by Laravel in PHP with the same key
//! (`tests/fixtures/generate_secrets.php`).
#![cfg(feature = "dynamic")]

use base64::{Engine, engine::general_purpose::STANDARD};
use laravel::testing::prelude::*;
use laravel_casts::dynamic::{CastError, Caster, Mode, cast_array, cast_array_async};
use serde_json::{Value, json};

fn php() -> Value {
    serde_json::from_str(include_str!("fixtures/php_secrets.json")).unwrap()
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("APP_KEY", php()["key"].as_str().unwrap())
        .with_env("BCRYPT_ROUNDS", "4")
        .create()
}

fn caster(cast: &str) -> Caster {
    Caster::parse(cast).unwrap()
}

fn row(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[laravel::test(app = app)]
async fn encrypted_text_goes_in_sealed_and_comes_out_as_it_was() {
    let sealed = caster("encrypted").set(&json!("hello")).unwrap();
    let payload = sealed.as_str().unwrap();

    assert_ne!(payload, "hello");
    assert_eq!(laravel::crypt::decrypt_string(payload).unwrap(), "hello");
    assert_eq!(caster("encrypted").get(&sealed).unwrap(), json!("hello"));

    // Each encryption has its own IV.
    assert_ne!(caster("encrypted").set(&json!("hello")).unwrap(), sealed);
    // What is not text is written as text, as `encryptString((string) $value)` does.
    let number = caster("encrypted").set(&json!(5)).unwrap();
    assert_eq!(caster("encrypted").get(&number).unwrap(), json!("5"));
    assert_eq!(caster("encrypted").set(&Value::Null).unwrap(), Value::Null);
    assert_eq!(caster("encrypted").get(&Value::Null).unwrap(), Value::Null);
}

#[laravel::test(app = app)]
async fn encrypted_json_is_sealed_as_the_text_json_encode_writes() {
    for cast in ["encrypted:array", "encrypted:json"] {
        let sealed = caster(cast).set(&json!({ "n": "a/b é" })).unwrap();
        let plain = laravel::crypt::decrypt_string(sealed.as_str().unwrap()).unwrap();

        // As `json_encode` writes it, so Laravel in PHP reads it back.
        assert_eq!(plain, "{\"n\":\"a\\/b \\u00e9\"}");
        assert_eq!(caster(cast).get(&sealed).unwrap(), json!({ "n": "a/b é" }));
    }

    let list = caster("encrypted:collection").set(&json!([1, 2])).unwrap();
    assert_eq!(
        caster("encrypted:collection").get(&list).unwrap(),
        json!([1, 2])
    );
    let object = caster("encrypted:object").set(&json!({ "a": 1 })).unwrap();
    assert_eq!(
        caster("encrypted:object").get(&object).unwrap(),
        json!({ "a": 1 })
    );
}

#[laravel::test(app = app)]
async fn reads_what_laravel_in_php_encrypted() {
    let php = php();

    assert_eq!(
        caster("encrypted").get(&php["text"]).unwrap(),
        json!("hello")
    );
    assert_eq!(caster("encrypted").get(&php["empty"]).unwrap(), json!(""));
    assert_eq!(
        caster("encrypted:array").get(&php["array"]).unwrap(),
        json!({ "n": "a/b é", "list": [1, 2] })
    );
    assert_eq!(
        caster("encrypted:collection")
            .get(&php["collection"])
            .unwrap(),
        json!([1, 2])
    );
    assert_eq!(
        caster("encrypted:object").get(&php["object"]).unwrap(),
        json!({ "a": 1 })
    );
}

#[laravel::test(app = app)]
async fn what_cannot_be_decrypted_is_an_error() {
    for value in [json!("not a payload"), json!(5), json!(["a"])] {
        assert!(caster("encrypted").get(&value).is_err(), "{value}");
    }

    // A payload that someone changed fails its MAC. Only the MAC is changed: the rest still decodes.
    let sealed = STANDARD.decode(php()["text"].as_str().unwrap()).unwrap();
    let mut envelope: Value = serde_json::from_slice(&sealed).unwrap();
    let rebuild = |envelope: &Value| json!(STANDARD.encode(envelope.to_string()));
    // Rebuilding it as it was still opens, so what fails below is the change.
    assert_eq!(
        caster("encrypted").get(&rebuild(&envelope)).unwrap(),
        json!("hello")
    );

    let mac = envelope["mac"].as_str().unwrap();
    let other = if mac.starts_with('0') { "1" } else { "0" };
    envelope["mac"] = json!(format!("{other}{}", &mac[1..]));

    let error = caster("encrypted").get(&rebuild(&envelope)).unwrap_err();
    assert!(
        matches!(&error, CastError::Failed { message, .. } if message.contains("MAC")),
        "{error}"
    );
}

// The other direction: PHP opens what this crate wrote. Needs PHP and the `vendor` directory of a Laravel application:
// `CASTS_PHP_APP=/path/to/laravel/app cargo test --features mysql,dynamic --test secrets -- --ignored`.
#[laravel::test(app = app)]
#[ignore = "needs PHP and a Laravel application's vendor directory"]
async fn php_reads_what_this_crate_wrote() {
    let application = std::env::var("CASTS_PHP_APP").expect("set CASTS_PHP_APP");
    let data = row(json!({
        "text": "hello",
        "empty": "",
        "array": { "n": "a/b é", "list": [1, 2] },
        "hash": "secret",
    }));
    let casts = [
        ("text", "encrypted"),
        ("empty", "encrypted"),
        ("array", "encrypted:array"),
        ("hash", "hashed"),
    ];
    let mut written = cast_array_async(casts, &data, Mode::Set).await.unwrap();
    written.insert("key".into(), php()["key"].clone());

    let output = std::process::Command::new("php")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/verify_secrets.php"
        ))
        .arg(Value::Object(written).to_string())
        .env("APP", application)
        .output()
        .expect("run php");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({
            "text": "hello",
            "empty": "",
            "array": { "n": "a/b é", "list": [1, 2] },
            "hash": true,
        })
    );
}

#[laravel::test(app = app)]
async fn hashed_hashes_a_password_and_keeps_a_hash() {
    let hashed = caster("hashed");
    let stored = hashed.set_async(&json!("secret")).await.unwrap();
    let hash = stored.as_str().unwrap();

    assert!(hash.starts_with("$2y$04$"), "{hash}");
    assert!(laravel::hash::check("secret", hash).await);
    assert!(!laravel::hash::check("other", hash).await);

    // A hash is stored as it is, including one that PHP made.
    assert_eq!(hashed.set_async(&stored).await.unwrap(), stored);
    let php_hash = php()["hash"].clone();
    assert_eq!(hashed.set_async(&php_hash).await.unwrap(), php_hash);
    assert!(laravel::hash::check("secret", php_hash.as_str().unwrap()).await);

    // Reading gives the hash back, and nothing is nothing.
    assert_eq!(hashed.get(&stored).unwrap(), stored);
    assert_eq!(hashed.set_async(&Value::Null).await.unwrap(), Value::Null);
    assert_eq!(hashed.set(&Value::Null).unwrap(), Value::Null);
}

#[laravel::test(app = app)]
async fn hashing_is_asynchronous_and_says_so() {
    assert!(
        matches!(caster("hashed").set(&json!("secret")), Err(CastError::NeedsAsync(name)) if name == "hashed")
    );

    let data = row(json!({ "password": "secret" }));

    assert!(matches!(
        cast_array([("password", "hashed")], &data, Mode::Set),
        Err(CastError::NeedsAsync(_))
    ));
}

#[laravel::test(app = app)]
async fn cast_array_async_hashes_and_seals_beside_the_other_casts() {
    let data = row(json!({ "password": "secret", "token": "abc", "copies": "3", "note": "x" }));
    let casts = [
        ("password", "hashed"),
        ("token", "encrypted"),
        ("copies", "integer"),
    ];

    let stored = cast_array_async(casts, &data, Mode::Set).await.unwrap();

    assert!(stored["password"].as_str().unwrap().starts_with("$2y$04$"));
    assert_ne!(stored["token"], json!("abc"));
    assert_eq!(stored["copies"], json!(3));
    assert_eq!(stored["note"], json!("x"));

    let shown = cast_array_async(casts, &stored, Mode::Get).await.unwrap();

    assert_eq!(shown["password"], stored["password"]);
    assert_eq!(shown["token"], json!("abc"));
}

#[laravel::test(app = app)]
async fn a_password_longer_than_bcrypt_reads_is_an_error() {
    let long = "x".repeat(laravel::hash::MAX_PASSWORD_BYTES + 1);

    assert!(matches!(
        caster("hashed").set_async(&json!(long)).await,
        Err(CastError::Failed { .. })
    ));
}

// LC-013: Laravel keeps a hash only when it fits the application's configuration. A text that merely looks like one
// must not become the stored password.
#[laravel::test(app = app)]
async fn hashed_refuses_a_hash_the_application_would_not_make() {
    let digest = "a".repeat(53);

    // `BCRYPT_ROUNDS` is 4 here: a higher cost, or another version of bcrypt, is refused.
    for prefix in [
        "$2y$31$", "$2y$05$", "$2y$03$", "$2a$04$", "$2b$04$", "$2x$04$",
    ] {
        let hash = format!("{prefix}{digest}");

        assert!(
            matches!(
                caster("hashed").set_async(&json!(hash)).await,
                Err(CastError::Invalid { .. })
            ),
            "{prefix}"
        );
    }
}

// LC-014: outside an application these casts answer an error instead of panicking.
#[tokio::test]
async fn outside_the_application_the_secrets_casts_are_an_error() {
    let text = json!("secret");

    assert!(matches!(
        caster("encrypted").set(&text),
        Err(CastError::Failed { .. })
    ));
    assert!(matches!(
        caster("encrypted").get(&text),
        Err(CastError::Failed { .. })
    ));
    assert!(matches!(
        caster("hashed").set_async(&text).await,
        Err(CastError::Failed { .. })
    ));
    assert!(matches!(
        caster("hashed")
            .set_async(&json!(format!("$2y$04${}", "a".repeat(53))))
            .await,
        Err(CastError::Failed { .. })
    ));
}

#[test]
fn arguments_these_casts_do_not_take_are_unsupported() {
    for cast in [
        "encrypted:foo",
        "encrypted:array,1",
        "hashed:2",
        "encrypted:json:unicode",
    ] {
        assert!(
            matches!(Caster::parse(cast), Err(CastError::Unsupported(_))),
            "{cast}"
        );
    }
}
