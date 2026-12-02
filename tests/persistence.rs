//! What a date cast writes when it is data (`LC-001`) and which patterns can be read back (`LC-010`). The
//! configuration here is the default one: `d/m/y` and `d/m/y h:i A`, the one that loses the most.

use laravel::time::civil::{date, datetime};
use laravel_casts::{DateCast, DateTimeCast, MonthYear, Parsed, canonical};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Stored {
    #[serde(with = "canonical")]
    day: DateCast,
    #[serde(with = "canonical")]
    moment: DateTimeCast,
    #[serde(with = "canonical")]
    period: DateCast<MonthYear>,
    #[serde(default, with = "canonical::option")]
    maybe: Option<DateCast<Parsed>>,
}

#[derive(Debug, Deserialize)]
struct Shown {
    #[serde(with = "canonical")]
    day: DateCast,
}

#[test]
fn canonical_round_trips_what_the_display_format_loses() {
    // Property over years on both sides of the two-digit window, with seconds.
    for year in (1000..=9999).step_by(7) {
        let stored = Stored {
            day: date(year, 5, 17).into(),
            moment: datetime(year, 12, 31, 23, 59, 58, 0).into(),
            period: date(year, 3, 15).into(),
            maybe: Some(date(year, 1, 2).into()),
        };
        let json = serde_json::to_value(&stored).unwrap();

        assert_eq!(json["day"], format!("{year}-05-17"));
        assert_eq!(json["moment"], format!("{year}-12-31 23:59:58"));
        assert_eq!(json["period"], format!("{year}-03-15"));
        assert_eq!(json["maybe"], format!("{year}-01-02"));
        assert_eq!(serde_json::from_value::<Stored>(json).unwrap(), stored);
    }
}

#[test]
fn canonical_reads_the_json_that_0_1_0_wrote() {
    // `Serialize` still writes the display pattern: this is what 0.1.0 left in persisted JSON.
    let day: DateCast = date(2026, 1, 31).into();
    let moment: DateTimeCast = datetime(2026, 1, 31, 22, 5, 0, 0).into();
    let period: DateCast<MonthYear> = date(2026, 3, 1).into();
    assert_eq!(serde_json::to_value(day).unwrap(), json!("31/01/26"));

    let old = json!({
        "day": serde_json::to_value(day).unwrap(),
        "moment": serde_json::to_value(moment).unwrap(),
        "period": serde_json::to_value(period).unwrap(),
    });
    let read: Stored = serde_json::from_value(old).unwrap();

    assert_eq!(
        (read.day, read.moment, read.period, read.maybe),
        (day, moment, period, None)
    );
}

#[test]
fn canonical_refuses_what_is_neither_form() {
    for value in ["31/01/2026", "never", "", "2026-02-31", "1/2/26"] {
        assert!(
            serde_json::from_value::<Shown>(json!({ "day": value })).is_err(),
            "{value}"
        );
    }
    assert_eq!(
        serde_json::from_value::<Shown>(json!({ "day": "2026-01-31" }))
            .unwrap()
            .day,
        date(2026, 1, 31).into()
    );
}

// The request contract of 0.1.0 does not change: without `Parsed` only the storage format is read.
#[test]
fn plain_serde_is_unchanged() {
    assert!(serde_json::from_value::<DateCast>(json!("31/01/26")).is_err());
    assert!(serde_json::from_value::<DateCast>(json!("2026-01-31")).is_ok());
}

// LC-010
#[test]
fn check_format_finds_patterns_that_cannot_read() {
    laravel_casts::date_format!(Week, "Y-W");
    laravel_casts::date_format!(NoMeridiem, "d/m/Y h:i");
    laravel_casts::date_format!(Typo, "d/m/Y q");
    laravel_casts::date_format!(Words, "l, d F Y");

    assert!(DateCast::<Parsed>::check_format().is_ok());
    assert!(DateTimeCast::<Parsed>::check_format().is_ok());
    assert!(DateCast::<MonthYear>::check_format().is_ok());
    assert!(DateCast::<Words>::check_format().is_ok());
    // Without `PARSE_SET` nothing reads with the pattern.
    assert!(<DateCast>::check_format().is_ok());

    assert!(DateCast::<Week>::check_format().is_err());
    assert!(DateTimeCast::<NoMeridiem>::check_format().is_err());
    assert!(DateCast::<Typo>::check_format().is_err());
}

// LC-003: with `Parsed` a request is read as `createFromFormat` reads it.
#[test]
fn typed_casts_read_numbers_without_leading_zeros() {
    let read = |text: &str| {
        serde_json::from_value::<DateCast<Parsed>>(json!(text))
            .ok()
            .map(|cast| cast.date())
    };

    assert_eq!(read("1/2/26"), Some(date(2026, 2, 1)));
    assert_eq!(read("31/2/26"), None);
    assert_eq!(read("1/13/26"), None);
    // Without `Parsed` only the storage format is read.
    assert!(serde_json::from_value::<DateCast>(json!("1/2/26")).is_err());
}

laravel_casts::date_format!(DayWithTime, "d/m/Y H:i");

// LC-028: a `DateCast` read from text with a time is at midnight, as in 0.1.0.
#[test]
fn a_date_cast_read_from_text_is_at_midnight() {
    #[derive(serde::Deserialize)]
    struct Stored {
        #[serde(with = "canonical")]
        day: DateCast<DayWithTime>,
    }

    let midnight = date(2026, 1, 31).at(0, 0, 0, 0);

    let request: DateCast<DayWithTime> = serde_json::from_value(json!("31/01/2026 10:30")).unwrap();
    let stored: Stored = serde_json::from_value(json!({ "day": "31/01/2026 10:30" })).unwrap();

    assert_eq!(request.datetime(), midnight);
    assert_eq!(stored.day.datetime(), midnight);
}

// LC-029: the storage form keeps the microseconds of a date and time.
#[test]
fn canonical_keeps_the_fraction_of_a_second() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Stored {
        #[serde(with = "canonical")]
        at: DateTimeCast,
    }

    let read = |text: &str| {
        serde_json::from_value::<Stored>(json!({ "at": text }))
            .ok()
            .map(|stored| stored.at.datetime())
    };

    for (nanoseconds, text) in [
        (0, "2026-01-31 10:00:00"),
        (500_000_000, "2026-01-31 10:00:00.500000"),
        (1_000, "2026-01-31 10:00:00.000001"),
        (999_999_000, "2026-01-31 10:00:00.999999"),
    ] {
        let at = datetime(2026, 1, 31, 10, 0, 0, nanoseconds);
        let written = serde_json::to_value(Stored { at: at.into() }).unwrap();

        assert_eq!(written, json!({ "at": text }));
        assert_eq!(read(text), Some(at));
    }

    // Below a microsecond there is nothing a column would keep.
    let finer = Stored {
        at: datetime(2026, 1, 31, 10, 0, 0, 999).into(),
    };
    assert_eq!(
        serde_json::to_value(finer).unwrap(),
        json!({ "at": "2026-01-31 10:00:00" })
    );

    // Only the six digits that are written are read.
    for text in [
        "2026-01-31 10:00:00.5",
        "2026-01-31 10:00:00.",
        "2026-01-31 10:00:00.+00001",
        "2026-01-31 10:00:00.5000000",
        "2026-01-31.500000",
    ] {
        assert_eq!(read(text), None, "{text}");
    }
}

laravel_casts::date_format!(TwelveHour, "d/m/Y h:i A");

// LC-030: PHP drops what stands before `AM`/`PM`; here that is a refusal.
#[test]
fn typed_reading_throws_nothing_away() {
    let read = |text: &str| {
        serde_json::from_value::<DateTimeCast<TwelveHour>>(json!(text))
            .ok()
            .map(|cast| cast.datetime())
    };

    for text in [
        "1/2/2026 9:05 xx 77 pm",
        "1/2/2026 9:05:59 pm",
        "1/2/2026 9:05 junkpm",
    ] {
        assert_eq!(read(text), None, "{text}");
    }

    // LC-003 stays: what PHP reads without dropping anything is still read.
    let evening = datetime(2026, 2, 1, 21, 5, 0, 0);
    for text in [
        "1/2/2026 9:05 pm",
        "01/02/2026 09:05 PM",
        "1/02/2026 9:05 Pm",
        "1/2/2026 9:05pm",
        "1/2/2026  9:05  pm",
        "1/2/2026 9:05 p.m.",
    ] {
        assert_eq!(read(text), Some(evening), "{text}");
    }
}

// LC-007: a `DATE` cast never holds a time of day.
#[test]
fn a_date_cast_holds_no_time() {
    let morning: DateCast = DateCast::new(datetime(2026, 1, 31, 10, 0, 0, 0));
    let midnight: DateCast = DateCast::new(date(2026, 1, 31).at(0, 0, 0, 0));

    assert_eq!(morning, midnight);
    assert_eq!(morning.cmp(&midnight), std::cmp::Ordering::Equal);
    assert_eq!(
        std::collections::HashSet::from([morning, midnight]).len(),
        1
    );
    assert_eq!(morning.date(), date(2026, 1, 31));
    assert_eq!(morning.format("H:i").unwrap(), "00:00");

    let kept: DateTimeCast = DateTimeCast::new(datetime(2026, 1, 31, 10, 0, 0, 0));
    assert_eq!(kept.format("H:i").unwrap(), "10:00");
}
