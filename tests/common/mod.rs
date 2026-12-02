//! Round trips JSON <-> model <-> column that every database server runs: `tests/mysql.rs` and `tests/postgres.rs`.
//! The tables and the `casts` connection are the caller's.

use laravel::db::{self, Json, sqlx::AssertSqlSafe};
use laravel::model::model;
use laravel::time::civil::{date, datetime};
use laravel_casts::{
    CastError, ColumnCast, DateCast, DateConfig, DatePatterns, DateTimeCast, Parsed, canonical,
    configure, impl_column_cast,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::task::Poll;

/// What the two servers write differently. `visits.day`/`maybe_day` are `DATE`, the rest below.
pub struct Dialect {
    /// The auto-incremented primary key.
    pub id: &'static str,
    /// A date and time without zone that keeps microseconds.
    pub micros: &'static str,
    /// A date and time without zone that keeps whole seconds.
    pub seconds: &'static str,
    /// A date and time with zone that keeps microseconds.
    pub zoned: &'static str,
    pub json: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    #[serde(with = "canonical")]
    pub on: DateCast,
    #[serde(default, with = "canonical::option")]
    pub at: Option<DateTimeCast>,
}

/// A cast of our own: `800x600` in a text column.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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

/// A model whose JSON is data: every date is written in its storage format.
#[model]
#[derive(Deserialize)]
pub struct Visit {
    pub id: i64,
    #[serde(with = "canonical")]
    pub day: DateCast,
    #[serde(with = "canonical")]
    pub moment: DateTimeCast,
    #[serde(default, with = "canonical::option")]
    pub maybe_day: Option<DateCast<Parsed>>,
    #[serde(default, with = "canonical::option")]
    pub maybe_moment: Option<DateTimeCast>,
    pub meta: Json<Meta>,
    pub size: Size,
    pub folded: Option<Size>,
}

#[model]
pub struct Event {
    pub id: i64,
    pub exact: DateTimeCast,
    pub whole: DateTimeCast,
    pub zoned: Option<DateTimeCast>,
    pub created_at: DateTimeCast,
    pub updated_at: DateTimeCast,
}

/// Runs `body` and hands back its panic, if it had one, so that the caller can drop its database first.
pub async fn catching<F: Future>(body: F) -> std::thread::Result<F::Output> {
    let mut body = std::pin::pin!(body);
    std::future::poll_fn(|context| {
        match catch_unwind(AssertUnwindSafe(|| body.as_mut().poll(context))) {
            Ok(poll) => poll.map(Ok),
            Err(panic) => Poll::Ready(Err(panic)),
        }
    })
    .await
}

pub async fn run(connection: &str, sql: impl Into<String>) {
    db::connection(connection)
        .unwrap()
        .query(AssertSqlSafe(sql.into()))
        .unprepared()
        .await
        .unwrap();
}

/// What the database itself says a row holds.
async fn text_of(sql: String) -> String {
    db::connection("casts")
        .unwrap()
        .query(AssertSqlSafe(sql))
        .scalar::<String>()
        .await
        .unwrap()
        .unwrap()
}

async fn store(input: &Visit) -> Visit {
    Visit::create()
        .day(input.day)
        .moment(input.moment)
        .maybe_day(input.maybe_day)
        .maybe_moment(input.maybe_moment)
        .meta(input.meta.clone())
        .size(input.size)
        .folded(input.folded)
        .await
        .unwrap()
}

async fn find(id: i64) -> Visit {
    Visit::query().find(id).await.unwrap().unwrap()
}

/// The JSON of a visit without its key.
fn body_of(visit: &Visit) -> Value {
    let mut body = serde_json::to_value(visit).unwrap();
    body.as_object_mut().unwrap().remove("id");
    body
}

fn request(body: &Value) -> Visit {
    let mut body = body.clone();
    body["id"] = json!(0);
    serde_json::from_value(body).unwrap()
}

fn full_body(day: &str, moment: &str) -> Value {
    json!({
        "day": day,
        "moment": moment,
        "maybe_day": day,
        "maybe_moment": moment,
        "meta": { "on": day, "at": moment },
        "size": { "width": 800, "height": 600 },
        "folded": { "width": 400, "height": 600 },
    })
}

pub async fn create_tables(dialect: &Dialect) {
    let Dialect {
        id,
        micros,
        seconds,
        zoned,
        json,
    } = dialect;
    run(
        "casts",
        format!(
            "CREATE TABLE visits (
                id {id},
                day DATE NOT NULL,
                moment {seconds} NOT NULL,
                maybe_day DATE NULL,
                maybe_moment {seconds} NULL,
                meta {json} NOT NULL,
                size VARCHAR(20) NOT NULL,
                folded VARCHAR(20) NULL
            )"
        ),
    )
    .await;
    run(
        "casts",
        format!(
            "CREATE TABLE events (
                id {id},
                exact {micros} NOT NULL,
                whole {seconds} NOT NULL,
                zoned {zoned} NULL,
                created_at {micros} NOT NULL,
                updated_at {micros} NOT NULL
            )"
        ),
    )
    .await;
}

pub async fn round_trips(dialect: &Dialect) {
    configure(DateConfig::default()).unwrap();
    create_tables(dialect).await;
    json_goes_to_the_columns_and_back().await;
    nulls_and_missing_fields().await;
    updates_and_filters().await;
    what_another_writer_left().await;
    precision_and_zones().await;
}

/// Years the display format cannot carry, a leap day and both ends of what MySQL documents.
async fn json_goes_to_the_columns_and_back() {
    for (day, moment) in [
        ("1000-01-01", "1000-01-01 00:00:00"),
        ("1965-05-01", "1969-12-31 23:59:59"),
        ("2024-02-29", "2024-02-29 12:00:01"),
        ("2070-01-02", "2070-01-02 03:04:05"),
        ("9999-12-31", "9999-12-31 23:59:59"),
    ] {
        let body = full_body(day, moment);
        let input = request(&body);
        let created = store(&input).await;
        let read = find(created.id).await;

        assert_eq!(body_of(&read), body, "{day}");
        // The columns hold the same text, whatever the display setting is.
        let id = read.id;
        assert_eq!(
            text_of(format!(
                "SELECT CONCAT(day, '|', moment, '|', maybe_day, '|', maybe_moment, '|', size, '|', folded)
                 FROM visits WHERE id = {id}"
            ))
            .await,
            format!("{day}|{moment}|{day}|{moment}|800x600|400x600")
        );
        // `Json<T>` writes the dates of `T` as `T` says.
        let meta = text_of(format!(
            "SELECT CONCAT(meta, '') FROM visits WHERE id = {id}"
        ))
        .await;
        assert_eq!(
            serde_json::from_str::<Value>(&meta).unwrap(),
            json!({ "on": day, "at": moment })
        );
    }

    // A changed display setting changes neither what is read from a column nor its canonical JSON.
    let body = full_body("2026-01-31", "2026-01-31 22:05:09");
    let created = store(&request(&body)).await;
    configure(DateConfig {
        value: DatePatterns {
            date: Some("m.d.Y".into()),
            date_time: Some("m.d.Y H:i".into()),
            ..DatePatterns::default()
        },
        ..DateConfig::default()
    })
    .unwrap();
    assert_eq!(body_of(&find(created.id).await), body);
    configure(DateConfig::default()).unwrap();
}

async fn nulls_and_missing_fields() {
    let with_nulls = json!({
        "day": "2026-01-31",
        "moment": "2026-01-31 10:00:00",
        "maybe_day": null,
        "maybe_moment": null,
        "meta": { "on": "2026-01-31", "at": null },
        "size": { "width": 1, "height": 2 },
        "folded": null,
    });
    let mut missing = with_nulls.clone();
    for field in ["maybe_day", "maybe_moment", "folded"] {
        missing.as_object_mut().unwrap().remove(field);
    }

    for body in [&with_nulls, &missing] {
        let read = find(store(&request(body)).await.id).await;
        assert_eq!(body_of(&read), with_nulls);
        let id = read.id;
        assert_eq!(
            text_of(format!(
                "SELECT CONCAT((maybe_day IS NULL AND maybe_moment IS NULL AND folded IS NULL), '')
                 FROM visits WHERE id = {id}"
            ))
            .await
            .chars()
            .next()
            .map(|truth| matches!(truth, '1' | 't')),
            Some(true)
        );
    }
}

async fn updates_and_filters() {
    run("casts", "DELETE FROM visits").await;
    let early: DateCast = date(1965, 5, 1).into();
    let late: DateCast = date(2070, 1, 2).into();
    let first = store(&request(&full_body("1965-05-01", "1965-05-01 01:00:00"))).await;
    let second = store(&request(&full_body("2070-01-02", "2070-01-02 01:00:00"))).await;

    let ids = |visits: Vec<Visit>| visits.into_iter().map(|visit| visit.id).collect::<Vec<_>>();
    let matching = async |condition| {
        ids(Visit::query()
            .filter(condition)
            .order_by(Visit::id.asc())
            .get()
            .await
            .unwrap())
    };
    assert_eq!(matching(Visit::day.eq(early)).await, [first.id]);
    assert_eq!(matching(Visit::day.gt(early)).await, [second.id]);
    assert_eq!(matching(Visit::day.lt(late)).await, [first.id]);
    assert_eq!(
        matching(Visit::day.is_in([early, late])).await,
        [first.id, second.id]
    );
    let moment: DateTimeCast = datetime(2070, 1, 2, 1, 0, 0, 0).into();
    assert_eq!(matching(Visit::moment.eq(moment)).await, [second.id]);

    // The update of a loaded model writes what changes; what goes back to nothing is `NULL`.
    let mut visit = find(first.id).await;
    visit
        .update()
        .day(late)
        .maybe_day(None::<DateCast<Parsed>>)
        .maybe_moment(Some(moment))
        .folded(None::<Size>)
        .await
        .unwrap();
    assert_eq!((visit.day, visit.maybe_moment), (late, Some(moment)));
    let read = find(first.id).await;
    assert_eq!(
        (read.day, read.maybe_day, read.maybe_moment, read.folded),
        (late, None, Some(moment), None)
    );

    // And an update of the rows a query matches, without loading them.
    let changed = Visit::query()
        .filter(Visit::id.eq(second.id))
        .update()
        .day(early)
        .maybe_moment(None::<DateTimeCast>)
        .await
        .unwrap();
    assert_eq!(changed, 1);
    let read = find(second.id).await;
    assert_eq!((read.day, read.maybe_moment), (early, None));
}

/// Rows written by SQL, as another application would leave them.
async fn what_another_writer_left() {
    run("casts", "DELETE FROM visits").await;
    run(
        "casts",
        r#"INSERT INTO visits (day, moment, meta, size)
           VALUES ('2024-02-29', '2024-02-29 23:59:59', '{"on": "29/02/24"}', 'wide')"#,
    )
    .await;

    // What the column holds and the cast cannot be fails the read, in the cast's words.
    let error = Visit::query().get().await.unwrap_err();
    assert!(
        error.to_string().contains("\"wide\" is not a size"),
        "{error}"
    );

    // `canonical` reads the display pattern too: what 0.1.0 left in a JSON column.
    run("casts", "UPDATE visits SET size = '3x4'").await;
    let visit = Visit::query().first().await.unwrap().unwrap();
    assert_eq!(
        body_of(&visit),
        json!({
            "day": "2024-02-29",
            "moment": "2024-02-29 23:59:59",
            "maybe_day": null,
            "maybe_moment": null,
            "meta": { "on": "2024-02-29", "at": null },
            "size": { "width": 3, "height": 4 },
            "folded": null,
        })
    );
}

async fn precision_and_zones() {
    let given: DateTimeCast = datetime(2026, 1, 31, 23, 59, 59, 600_000_900).into();
    let created = Event::create()
        .exact(given)
        .whole(given)
        .zoned(Some(given))
        .await
        .unwrap();
    let read = Event::query().find(created.id).await.unwrap().unwrap();

    // `laravel-rust` cuts what it binds to microseconds; the cast in memory keeps the nanoseconds.
    let micros: DateTimeCast = datetime(2026, 1, 31, 23, 59, 59, 600_000_000).into();
    assert_eq!(read.exact, micros);
    assert_eq!(read.zoned, Some(micros));
    assert_ne!(read.exact, given);
    // A column of whole seconds rounds, so the value can move to the next day.
    assert_eq!(
        read.whole,
        DateTimeCast::from(datetime(2026, 2, 1, 0, 0, 0, 0))
    );

    // The timestamps the model fills are the ones it reads back.
    assert_eq!(
        (read.created_at, read.updated_at),
        (created.created_at, created.updated_at)
    );
}
