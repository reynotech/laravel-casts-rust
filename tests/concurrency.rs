//! Casts shared between threads: what is `Send + Sync`, and what a reader sees while [`configure`] runs.
//!
//! The configuration is one for the process, so a single test here calls `configure`; the others must not depend on it.

use laravel::time::civil::{date, datetime};
use laravel_casts::{
    Cast, CastError, DateAndTime, DateCast, DateConfig, DateOnly, DatePatterns, DateTimeCast,
    Format, MonthYear, Parsed, canonical, configure,
};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use std::marker::PhantomData;
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const fn send_sync<T: Send + Sync + 'static>() {}

/// A format type that is neither `Send` nor `Sync`: a cast holds no value of its format, so the cast still is.
struct LocalFormat(#[allow(dead_code)] PhantomData<*const ()>);

impl Format for LocalFormat {
    const PARSE_SET: bool = false;
}

// Checked by the compiler.
const _: () = {
    send_sync::<DateCast>();
    send_sync::<DateTimeCast<Parsed>>();
    send_sync::<DateCast<MonthYear>>();
    send_sync::<Cast<DateOnly, LocalFormat>>();
    send_sync::<Cast<DateAndTime, LocalFormat>>();
    send_sync::<CastError>();
};

const THREADS: usize = 8;
const SWAPS: usize = 2_000;

fn patterns(date: &str, date_time: &str) -> DateConfig {
    DateConfig {
        value: DatePatterns {
            date: Some(date.into()),
            date_time: Some(date_time.into()),
            ..DatePatterns::default()
        },
        ..DateConfig::default()
    }
}

fn first() -> DateConfig {
    patterns("d/m/Y", "d/m/Y H:i:s")
}

fn second() -> DateConfig {
    patterns("Y.m.d", "Y.m.d H-i-s")
}

#[derive(Serialize)]
struct Stored {
    #[serde(with = "canonical")]
    day: DateCast,
}

/// Which of the two settings a value was written with. Anything else is a failure.
fn which(value: &Value, in_first: &str, in_second: &str) -> usize {
    match value.as_str() {
        Some(text) if text == in_first => 0,
        Some(text) if text == in_second => 1,
        _ => panic!("neither setting: {value}"),
    }
}

/// One pass over every path that reads the shared setting. Returns the settings it saw, as a pair of flags.
fn read_everything(day: DateCast, moment: DateTimeCast) -> [bool; 2] {
    let mut seen = [false; 2];

    let shown = serde_json::to_value(day).unwrap();
    seen[which(&shown, "31/01/2026", "2026.01.31")] = true;
    let shown = serde_json::to_value(moment).unwrap();
    seen[which(&shown, "31/01/2026 22:05:09", "2026.01.31 22-05-09")] = true;

    // A request in the first setting's pattern is read as that day or refused: never as another day.
    match serde_json::from_value::<DateCast<Parsed>>(json!("31/01/2026")) {
        Ok(read) => assert_eq!(read.date(), date(2026, 1, 31)),
        Err(error) => assert!(error.to_string().contains("is not a valid date"), "{error}"),
    }

    // What does not depend on the setting never changes with it.
    let storage: DateCast<Parsed> = serde_json::from_value(json!("2026-01-31")).unwrap();
    assert_eq!(storage.date(), day.date());
    assert_eq!(
        serde_json::to_value(Stored { day }).unwrap()["day"],
        "2026-01-31"
    );
    let own: DateCast<MonthYear> = date(2026, 1, 31).into();
    assert_eq!(serde_json::to_value(own).unwrap(), json!("01/2026"));

    dynamic_reads(&mut seen);
    seen
}

#[cfg(feature = "dynamic")]
fn dynamic_reads(seen: &mut [bool; 2]) {
    use laravel_casts::dynamic::Caster;
    use std::sync::LazyLock;

    // Shared between the threads: one has the pattern of the setting, the other its own.
    static CONFIGURED: LazyLock<Caster> = LazyLock::new(|| Caster::parse("date").unwrap());
    static OWN: LazyLock<Caster> =
        LazyLock::new(|| Caster::parse("DateCast:true,m-Y,m-Y").unwrap());

    let value = json!("2026-01-31");
    let shown = CONFIGURED.get(&value).unwrap();
    seen[which(&shown, "31/01/2026", "2026.01.31")] = true;
    assert_eq!(OWN.get(&value).unwrap(), json!("01-2026"));
}

#[cfg(not(feature = "dynamic"))]
fn dynamic_reads(_: &mut [bool; 2]) {}

/// Calls `configure` for the second setting when it is serialized: a setting that changes in the middle of a document.
struct Reconfigure;

impl Serialize for Reconfigure {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        configure(second()).map_err(serde::ser::Error::custom)?;
        serializer.serialize_unit()
    }
}

#[derive(Serialize)]
struct Document {
    before: DateCast,
    change: Reconfigure,
    after: DateCast,
}

#[test]
fn readers_see_whole_settings_while_configure_runs() {
    let day: DateCast = date(2026, 1, 31).into();
    let moment: DateTimeCast = datetime(2026, 1, 31, 22, 5, 9, 0).into();
    let start = Barrier::new(THREADS);

    // The first use of the default and storage patterns, from every thread at once.
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                start.wait();
                assert_eq!(serde_json::to_value(day).unwrap(), json!("31/01/26"));
                assert_eq!(
                    serde_json::to_value(moment).unwrap(),
                    json!("31/01/26 10:05 PM")
                );
                assert_eq!(
                    serde_json::to_value(Stored { day }).unwrap()["day"],
                    "2026-01-31"
                );
            });
        }
    });

    configure(first()).unwrap();

    let start = Barrier::new(THREADS + 1);
    let saw_both = AtomicUsize::new(0);
    let done = AtomicBool::new(false);

    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                start.wait();
                let mut seen = [false; 2];
                let mut counted = false;
                while !done.load(Ordering::Acquire) {
                    let [one, other] = read_everything(day, moment);
                    seen = [seen[0] || one, seen[1] || other];
                    if !counted && seen == [true, true] {
                        counted = true;
                        saw_both.fetch_add(1, Ordering::Release);
                    }
                }
            });
        }

        start.wait();
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut swaps = 0;
        // Until every reader has seen both settings, so that reads and writes did overlap.
        while (swaps < SWAPS || saw_both.load(Ordering::Acquire) < THREADS)
            && Instant::now() < deadline
        {
            configure(second()).unwrap();
            // A setting that is refused leaves the one in effect.
            assert!(configure(patterns("d/m/Y q", "d/m/Y")).is_err());
            thread::yield_now();
            configure(first()).unwrap();
            thread::yield_now();
            swaps += 1;
        }
        done.store(true, Ordering::Release);
    });

    assert_eq!(
        saw_both.load(Ordering::Acquire),
        THREADS,
        "not every reader saw both settings"
    );

    // The setting is read once for each value, not once for each document.
    configure(first()).unwrap();
    let document = Document {
        before: day,
        change: Reconfigure,
        after: day,
    };
    let json = serde_json::to_value(&document).unwrap();
    assert_eq!(json["before"], "31/01/2026");
    assert_eq!(json["after"], "2026.01.31");
}

#[cfg(feature = "dynamic")]
mod dynamic {
    use super::send_sync;
    use laravel_casts::dynamic::{
        Aliases, AttributeCast, CastSet, Caster, Mode, Registry, Spec, cast_array_async,
    };
    use serde_json::{Map, Value, json};
    use std::sync::Arc;

    const _: () = {
        send_sync::<Caster>();
        send_sync::<CastSet>();
        send_sync::<Registry>();
        send_sync::<Aliases>();
        send_sync::<Mode>();
        send_sync::<Spec>();
        send_sync::<Arc<dyn AttributeCast>>();
    };

    fn send<T: Send>(value: T) -> T {
        value
    }

    fn row() -> Map<String, Value> {
        json!({ "copies": "3", "price": "1.005", "tags": "[1,2]", "since": "2026-01-31" })
            .as_object()
            .unwrap()
            .clone()
    }

    // The futures can cross threads, as a request handler needs them to.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_cast_set_serves_many_tasks() {
        let casts = Arc::new(
            CastSet::parse([
                ("copies", "integer"),
                ("price", "decimal:2"),
                ("tags", "array"),
                // Its own patterns: this does not depend on the shared setting.
                ("since", "DateCast:true,d-m-Y,d-m-Y"),
            ])
            .unwrap(),
        );
        let expected = casts.apply(&row(), Mode::Get).unwrap();
        assert_eq!(expected["since"], json!("31-01-2026"));

        let tasks: Vec<_> = (0..64)
            .map(|_| {
                let casts = Arc::clone(&casts);
                tokio::spawn(async move {
                    let data = row();
                    let read = send(casts.apply_async(&data, Mode::Get)).await.unwrap();
                    let caster = Caster::parse("integer").unwrap();
                    let copies = json!("3");
                    send(caster.set_async(&copies)).await.unwrap();
                    send(cast_array_async([("copies", "integer")], &data, Mode::Get))
                        .await
                        .unwrap();
                    read
                })
            })
            .collect();

        for task in tasks {
            assert_eq!(task.await.unwrap(), expected);
        }
    }
}
