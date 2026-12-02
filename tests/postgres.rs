//! Casts on a real `#[model]` over PostgreSQL 13 or later, opt-in:
//! `LARAVEL_CASTS_TEST_POSTGRES_URL=postgres://user:password@host:5432/postgres cargo test --features postgres --test postgres -- --ignored`.
//! The user needs `CREATEDB`. The binary connects to the database of the URL only to create its own,
//! `casts_<pid>`, and to drop it at the end, also when it fails. The round trips it shares with `tests/mysql.rs`
//! are in `tests/common`.
#![cfg(feature = "postgres")]

mod common;

use common::{Dialect, run};
use laravel::config::database::{ConnectionConfig, Database};
use laravel::model::model;
use laravel::testing::prelude::*;
use laravel_casts::{DateCast, DateTimeCast};

const URL_VARIABLE: &str = "LARAVEL_CASTS_TEST_POSTGRES_URL";

const POSTGRES: Dialect = Dialect {
    id: "BIGSERIAL PRIMARY KEY",
    micros: "TIMESTAMP(6)",
    seconds: "TIMESTAMP(0)",
    zoned: "TIMESTAMPTZ(6)",
    json: "JSONB",
};

fn server_url() -> String {
    std::env::var(URL_VARIABLE)
        .unwrap_or_else(|_| panic!("set {URL_VARIABLE} to run the PostgreSQL tests"))
}

fn database() -> String {
    format!("casts_{}", std::process::id())
}

/// The same server and options, on another database.
fn on_database(url: &str, database: &str) -> String {
    let (base, options) = url
        .split_once('?')
        .map_or((url, None), |(base, options)| (base, Some(options)));
    let authority = base.find("://").map_or(0, |scheme| scheme + 3);
    let end = base[authority..]
        .find('/')
        .map_or(base.len(), |slash| authority + slash);
    let mut url = format!("{}/{database}", &base[..end]);
    if let Some(options) = options {
        url.push('?');
        url.push_str(options);
    }
    url
}

#[test]
fn the_database_replaces_the_one_in_the_url() {
    for (url, expected) in [
        (
            "postgres://u:p@host:5432/postgres",
            "postgres://u:p@host:5432/own",
        ),
        (
            "postgres://u@host/app?sslmode=require",
            "postgres://u@host/own?sslmode=require",
        ),
        ("postgres://host", "postgres://host/own"),
        ("postgres://host/", "postgres://host/own"),
    ] {
        assert_eq!(on_database(url, "own"), expected);
    }
}

fn app() -> Application {
    let server = server_url();
    let url = on_database(&server, &database());
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", "casts")
        .with_config(move |config, _| {
            let databases = config.section_mut::<Database>();
            databases.add_connection("casts", ConnectionConfig::new(url.clone()));
            databases.add_connection("casts_server", ConnectionConfig::new(server.clone()));
        })
        .create()
}

/// `FORCE` closes the connections of this test's own pool.
async fn drop_database() {
    run(
        "casts_server",
        format!("DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)", database()),
    )
    .await;
}

#[laravel::test(app = app)]
#[ignore = "needs a PostgreSQL server in LARAVEL_CASTS_TEST_POSTGRES_URL"]
async fn reads_writes_and_serializes_casts() {
    drop_database().await;
    run(
        "casts_server",
        format!("CREATE DATABASE \"{}\"", database()),
    )
    .await;

    let outcome = common::catching(async {
        common::round_trips(&POSTGRES).await;
        what_only_postgres_does().await;
    })
    .await;

    drop_database().await;
    outcome.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

/// A cast over a column of the other type, and a date without end. Runs after the shared round trips, on their
/// tables.
async fn what_only_postgres_does() {
    #[model(table = "events")]
    pub struct DayOverDateTime {
        pub id: i64,
        pub whole: DateCast,
    }
    #[model(table = "visits")]
    pub struct MomentOverDate {
        pub id: i64,
        pub day: DateTimeCast,
    }
    #[model(table = "endless")]
    pub struct Endless {
        pub id: i64,
        pub day: Option<DateCast>,
    }

    assert!(DayOverDateTime::query().get().await.is_err());
    assert!(MomentOverDate::query().get().await.is_err());

    // No cast can hold `infinity`: an error, not a panic and not `None`.
    run(
        "casts",
        "CREATE TABLE endless (id BIGSERIAL PRIMARY KEY, day DATE NULL)",
    )
    .await;
    run("casts", "INSERT INTO endless (day) VALUES ('infinity')").await;
    assert!(Endless::query().get().await.is_err());
}
