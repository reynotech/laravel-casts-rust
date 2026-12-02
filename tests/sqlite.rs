//! The typed casts on a real `#[model]`, over SQLite in memory: `cargo test --features sqlite --test sqlite`.
#![cfg(feature = "sqlite")]

use laravel::config::database::{ConnectionConfig, Database};
use laravel::db::{self, Json};
use laravel::model::model;
use laravel::testing::prelude::*;
use laravel::time::civil::{date, datetime};
use laravel_casts::{CastError, ColumnCast, DateCast, DateTimeCast, canonical, impl_column_cast};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Signature {
    #[serde(with = "canonical")]
    pub on: DateCast,
}

/// A cast of our own: `800x600` in a text column.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl ColumnCast for Size {
    type Repr = String;

    fn from_repr(text: String) -> Result<Self, CastError> {
        text.split_once('x')
            .and_then(|(width, height)| {
                Some(Self {
                    width: width.parse().ok()?,
                    height: height.parse().ok()?,
                })
            })
            .ok_or_else(|| CastError::Rejected(format!("\"{text}\" is not a size")))
    }
    fn to_repr(&self) -> String {
        format!("{}x{}", self.width, self.height)
    }
}
impl_column_cast!(Size);

#[model]
pub struct Poster {
    pub id: i64,
    pub size: Size,
    pub folded: Option<Size>,
}

#[model]
pub struct Contract {
    pub id: i64,
    pub starts_on: DateCast,
    pub ends_at: Option<DateTimeCast>,
    pub signature: Json<Signature>,
    // LC-008: the timestamps the model fills by itself.
    pub created_at: DateTimeCast,
    pub updated_at: DateTimeCast,
}

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", "casts")
        .with_config(|config, _| {
            config
                .section_mut::<Database>()
                .add_connection("casts", ConnectionConfig::new("sqlite::memory:"));
        })
        .create()
}

#[laravel::test(app = app)]
async fn a_model_reads_back_what_it_wrote() {
    db::connection("casts")
        .unwrap()
        .query(
            "CREATE TABLE contracts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                starts_on DATE NOT NULL,
                ends_at DATETIME NULL,
                signature TEXT NOT NULL,
                created_at DATETIME NOT NULL,
                updated_at DATETIME NOT NULL
            )",
        )
        .unprepared()
        .await
        .unwrap();

    // A year the display format cannot carry, in a column and inside a JSON column.
    let starts_on: DateCast = date(1965, 5, 1).into();
    let ends_at: DateTimeCast = datetime(2070, 1, 2, 3, 4, 5, 0).into();

    let created = Contract::create()
        .starts_on(starts_on)
        .ends_at(Some(ends_at))
        .signature(Json(Signature { on: starts_on }))
        .await
        .unwrap();
    let read = Contract::query().find(created.id).await.unwrap().unwrap();

    assert_eq!(read.starts_on, starts_on);
    assert_eq!(read.ends_at, Some(ends_at));
    assert_eq!(read.signature.0, Signature { on: starts_on });
    assert!(read.created_at.date().year() >= 2026);
    assert_eq!(read.created_at.date(), read.updated_at.date());

    let empty = Contract::create()
        .starts_on(starts_on)
        .ends_at(None::<DateTimeCast>)
        .signature(Json(Signature { on: starts_on }))
        .await
        .unwrap();
    let read = Contract::query().find(empty.id).await.unwrap().unwrap();
    assert_eq!(read.ends_at, None);

    // A cast is what its column is compared with.
    let found = Contract::query()
        .filter(Contract::starts_on.eq(starts_on))
        .get()
        .await
        .unwrap();
    assert_eq!(found.len(), 2);
}

#[laravel::test(app = app)]
async fn a_cast_of_your_own_is_a_model_field() {
    let connection = db::connection("casts").unwrap();
    let run = async |sql: &'static str| connection.query(sql).unprepared().await.unwrap();
    run("CREATE TABLE posters (id INTEGER PRIMARY KEY AUTOINCREMENT, size TEXT NOT NULL, folded TEXT NULL)").await;

    let size = Size {
        width: 800,
        height: 600,
    };
    let created = Poster::create()
        .size(size)
        .folded(None::<Size>)
        .await
        .unwrap();
    let read = Poster::query().find(created.id).await.unwrap().unwrap();
    assert_eq!((read.size, read.folded), (size, None));
    assert_eq!(
        Poster::query()
            .filter(Poster::size.eq(size))
            .get()
            .await
            .unwrap()
            .len(),
        1
    );

    // What the column holds and the cast cannot be fails the read, in the cast's words.
    run("UPDATE posters SET size = 'wide'").await;
    let error = Poster::query().find(created.id).await.unwrap_err();
    assert!(
        error.to_string().contains("\"wide\" is not a size"),
        "{error}"
    );
}
