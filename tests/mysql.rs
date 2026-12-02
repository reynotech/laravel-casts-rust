//! Casts on a real `#[model]` over MySQL: `cargo test --test mysql -- --ignored`. The server is `CASTS_MYSQL_URL` (there is
//! a default below for a local one). The binary creates its own database, `casts_<pid>`, and drops it at the end, also when it fails. The round trips it shares with
//! `tests/postgres.rs` are in `tests/common`.

mod common;

use common::{Dialect, run};
use laravel::config::database::{ConnectionConfig, Database};
use laravel::db;
use laravel::model::model;
use laravel::testing::prelude::*;
use laravel_casts::{
    DateCast, DateConfig, DatePatterns, DateTimeCast, MonthYear, Parsed, configure,
};
use serde_json::{Value, json};

const SERVER_URL: &str = "mysql://root:secret@127.0.0.1:33081";

fn server_url() -> String {
    std::env::var("CASTS_MYSQL_URL").unwrap_or_else(|_| SERVER_URL.to_owned())
}

laravel_casts::date_format!(pub MonthDash, "M - Y");

#[model]
#[derive(serde::Deserialize)]
pub struct Invoice {
    pub id: i64,
    pub issued_at: DateCast,
    pub due_at: Option<DateTimeCast>,
    pub period: Option<DateCast<MonthYear>>,
    pub paid_on: Option<DateCast<Parsed>>,
    pub custom: Option<DateCast<MonthDash>>,
}

fn database() -> String {
    format!("casts_{}", std::process::id())
}

fn app() -> Application {
    let url = format!("{}/{}", server_url(), database());
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", "casts")
        .with_config(move |config, _| {
            let databases = config.section_mut::<Database>();
            databases.add_connection("casts", ConnectionConfig::new(url.clone()));
            databases.add_connection("casts_server", ConnectionConfig::new(server_url()));
        })
        .create()
}

const MYSQL: Dialect = Dialect {
    id: "BIGINT AUTO_INCREMENT PRIMARY KEY",
    micros: "DATETIME(6)",
    seconds: "DATETIME",
    zoned: "TIMESTAMP(6)",
    json: "JSON",
};

async fn drop_database() {
    run(
        "casts_server",
        format!("DROP DATABASE IF EXISTS `{}`", database()),
    )
    .await;
}

#[laravel::test(app = app)]
#[ignore = "needs a MySQL server"]
async fn reads_writes_and_serializes_casts() {
    drop_database().await;
    run("casts_server", format!("CREATE DATABASE `{}`", database())).await;

    let outcome = common::catching(async {
        invoices().await;
        common::round_trips(&MYSQL).await;
        what_only_mysql_does().await;
    })
    .await;

    drop_database().await;
    outcome.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

async fn invoices() {
    configure(DateConfig::default()).unwrap();

    run(
        "casts",
        "CREATE TABLE invoices (
            id BIGINT AUTO_INCREMENT PRIMARY KEY,
            issued_at DATE NOT NULL,
            due_at DATETIME NULL,
            period DATE NULL,
            paid_on DATE NULL,
            custom DATE NULL
        )",
    )
    .await;
    run(
        "casts",
        "INSERT INTO invoices (issued_at, due_at, period, paid_on, custom)
         VALUES ('2026-02-10', '2026-02-12 15:30:00', '2026-03-01', NULL, '2026-04-01'), ('2026-12-31', NULL, NULL, NULL, NULL)",
    )
    .await;

    // get: DATE and DATETIME columns read as casts, NULL as None.
    let invoices = Invoice::query()
        .order_by(Invoice::id.asc())
        .get()
        .await
        .unwrap();
    assert_eq!(invoices.len(), 2);
    assert_eq!(invoices[0].issued_at.format("Y-m-d").unwrap(), "2026-02-10");
    assert_eq!(
        invoices[0].due_at.unwrap().format("Y-m-d H:i:s").unwrap(),
        "2026-02-12 15:30:00"
    );
    assert!(invoices[1].due_at.is_none());

    // get: serialization uses the cast's own format (d/m/y by default, m/Y for MonthYear).
    let json = serde_json::to_value(&invoices[0]).unwrap();
    assert_eq!(json["issued_at"], "10/02/26");
    assert_eq!(json["due_at"], "12/02/26 03:30 PM");
    assert_eq!(json["period"], "03/2026");
    assert_eq!(json["paid_on"], Value::Null);
    assert_eq!(json["custom"], "Apr - 2026");

    // The shared setting changes every cast without its own format.
    configure(DateConfig {
        value: DatePatterns {
            date: Some("d/m/Y".into()),
            ..DatePatterns::default()
        },
        ..DateConfig::default()
    })
    .unwrap();
    assert_eq!(
        serde_json::to_value(&invoices[0]).unwrap()["issued_at"],
        "10/02/2026"
    );
    assert_eq!(
        serde_json::to_value(&invoices[0]).unwrap()["period"],
        "03/2026"
    );
    configure(DateConfig::default()).unwrap();

    // set: a request body is parsed, and what is stored is the storage format.
    let body = json!({
        "id": 0, "issued_at": "2026-05-01", "due_at": "2026-05-02 08:00:00",
        "period": "07/2026", "paid_on": "15/05/26", "custom": "Sep - 2026"
    });
    let input: Invoice = serde_json::from_value(body).unwrap();
    let created = Invoice::create()
        .issued_at(input.issued_at)
        .due_at(input.due_at)
        .period(input.period)
        .paid_on(input.paid_on)
        .custom(input.custom)
        .await
        .unwrap();
    let stored = Invoice::query().find(created.id).await.unwrap().unwrap();
    assert_eq!(stored.issued_at.format("Y-m-d").unwrap(), "2026-05-01");
    assert_eq!(
        stored.due_at.unwrap().format("Y-m-d H:i:s").unwrap(),
        "2026-05-02 08:00:00"
    );
    assert_eq!(
        stored.period.unwrap().format("Y-m-d").unwrap(),
        "2026-07-01"
    );
    assert_eq!(
        stored.paid_on.unwrap().format("Y-m-d").unwrap(),
        "2026-05-15"
    );

    // set: without SETPARSED, `d/m/y` is not a date; a bad value is a deserialization error.
    for (field, value) in [
        ("issued_at", "10/02/26"),
        ("period", "13/2026"),
        ("paid_on", "31/02/26"),
    ] {
        let mut body = json!({"id": 0, "issued_at": "2026-05-01"});
        body[field] = value.into();
        assert!(
            serde_json::from_value::<Invoice>(body).is_err(),
            "{field} = {value}"
        );
    }

    // set: as `createFromFormat` does, a pattern also reads numbers without their leading zeros.
    let unpadded: Invoice =
        serde_json::from_value(json!({"id": 0, "issued_at": "2026-05-01", "period": "7/2026"}))
            .unwrap();
    assert_eq!(
        unpadded.period.unwrap().format("Y-m-d").unwrap(),
        "2026-07-01"
    );
}

/// A cast over a column of the other type, and MySQL's zero date. Runs after the shared round trips, on their tables.
async fn what_only_mysql_does() {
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
    #[model(table = "zeros")]
    pub struct Required {
        pub id: i64,
        pub day: DateCast,
    }
    #[model(table = "zeros")]
    pub struct Optional {
        pub id: i64,
        pub day: Option<DateCast>,
    }

    // A cast reads only the column type it stands for: neither drops nor invents a time of day.
    let error = DayOverDateTime::query().get().await.unwrap_err();
    assert!(error.to_string().contains("mismatched types"), "{error}");
    let error = MomentOverDate::query().get().await.unwrap_err();
    assert!(error.to_string().contains("mismatched types"), "{error}");

    // The zero date is stored as such, and the driver reads it as `NULL`.
    run(
        "casts",
        "CREATE TABLE zeros (id BIGINT AUTO_INCREMENT PRIMARY KEY, day DATE NULL)",
    )
    .await;
    run(
        "casts",
        "INSERT IGNORE INTO zeros (day) VALUES ('0000-00-00')",
    )
    .await;
    let stored = db::connection("casts")
        .unwrap()
        .query("SELECT CONCAT((day IS NULL), '|', CAST(day AS CHAR)) FROM zeros")
        .scalar::<String>()
        .await
        .unwrap();
    assert_eq!(stored.as_deref(), Some("0|0000-00-00"));
    assert_eq!(Optional::query().get().await.unwrap()[0].day, None);
    let error = Required::query().get().await.unwrap_err();
    assert!(error.to_string().contains("unexpected null"), "{error}");
}
