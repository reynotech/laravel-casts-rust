# Changelog

## 0.2.0 - 2026-12-03

### Breaking

- Requires `laravel-rust` 0.2 (it was 0.1). There is no API change in this crate; a 0.1 application stays on 0.1.1.

## 0.1.1

- Add: `ColumnCast`, the contract of a typed cast of your own: `type Repr` (what the column holds), `from_repr`, which may
  refuse it, and `to_repr`. `impl_column_cast!` gives the type `Decode`, `Nullable` and `Into<Value>`; `NULL` is the one
  of `Repr`, and serde is the type's own. `DateCast` and `DateTimeCast` implement it too, with the same traits and serde
  as in 0.1.0.
- Add: the `dynamic` feature, off by default, with the casts chosen by name (below) and their dependencies, `serde_json`
  and `bigdecimal`.
- Add: `dynamic::AttributeCast`, the contract of a cast chosen at run time, and `dynamic::Registry` to give your own
  casts a name (`"money:USD"`), read before the built-in aliases. `CastSet::with` adds a cast by hand,
  `CastSet::parse_in` reads names through a `Registry`, and `CastSet::get` answers `&dyn AttributeCast`.
- Add: `cast_array`, `CastSet::parse` and `parse_with` take a cast object as well as its text (`IntoCast`), and `Spec` mixes
  both in one list. `cast_array_in` and `cast_array_in_async` take a `Registry`.
- Add: `casts! { "field" => "text", "other" => object }`, a list of casts with texts and objects, without `Spec`.
- Add: `CastError`, at the crate root and as `dynamic::CastError`. `Rejected` is a value that came from outside and that
  the cast refuses. It is `#[non_exhaustive]`.
- Add: `laravel_casts::dynamic`, casts chosen by name over `serde_json` values: `Caster`, `CastSet`, `Aliases`, `Mode` and
  `cast_array()`, the port of a PHP `cast_array()` helper over Eloquent casts. Supports `integer`, `float`, `string`,
  `boolean`, `decimal`, the JSON casts and `DateCast`/`DateTimeCast` with their arguments. Checked against PHP 8.5 with
  2,808 cases (`tests/oracle.rs`); the differences are listed in the README.
- Add: `hashed` (`laravel::hash::make`; a `$2y$` hash within the configured rounds is kept) and `encrypted[:array|json|collection|object]`
  (`laravel::crypt`), compatible with Laravel in PHP (`tests/secrets.rs`). Hashing is asynchronous: `Caster::set_async`,
  `CastSet::apply_async` and `cast_array_async`; the synchronous forms answer `CastError::NeedsAsync`.
- Add: `datetime`, `immutable_datetime` and `immutable_date` are default aliases of `DateTimeCast` and `DateCast`.
- Add: `laravel_casts::canonical` (and `canonical::option`), for `#[serde(with = ..)]`: a date cast written in its storage
  format. It also reads the display pattern, which is what 0.1.0 left in persisted JSON. A fraction of a second is
  written with six digits (`2026-01-31 10:05:00.500000`) and read back.
- Add: `DateCast::<F>::check_format()` and `DateTimeCast::<F>::check_format()` find a pattern that cannot be read back.
- Add: `From<Date>`, `From<DateTime>` and `From<Timestamp>` (UTC) for the date casts. `created_at: DateTimeCast` now
  compiles in a `#[model]`.

Changes in behavior from 0.1.0:

- A cast with `Parsed`, `MonthYear` or a `date_format!` also reads a request without leading zeros (`1/2/2026`,
  `7/2026`), as `createFromFormat` does. 0.1.0 refused it.
- With such a cast, what stands before `AM`/`PM` is not dropped as PHP does: `9:05:59 pm` for `h:i A` is refused. A
  `DateCast` read from text is still at midnight, as in 0.1.0.
- Two `DateCast` of the same day are equal (also for `Ord` and `Hash`) and print `00:00`, whatever time `new` was given.
- `configure` compiles its patterns once, as are the storage ones and those of each `Caster`; they are no longer
  recompiled for each value. The pattern of a `date_format!` still is.

Column types and threads (documented and tested, not changed):

- `DateCast` reads only a `DATE` and `DateTimeCast` only a date and time column.
- A `DATETIME` without decimals rounds the fraction of a `DateTimeCast` made in code, possibly into the next day.
- MySQL's zero date reaches a cast as `NULL`.
- `configure` is safe while other threads read; it is read once for each value, not once for each document.
- Round trips JSON, model and column run on MySQL (`tests/mysql.rs`) and are prepared for PostgreSQL
  (`tests/postgres.rs`, `LARAVEL_CASTS_TEST_POSTGRES_URL`).

Limits of the casts by name:

- `decimal:N` takes at most 65 places, and a value of at most 1,024 digits with an exponent within ±1000. The result is
  always plain text, never scientific notation.
- `integer` is exact from `i64::MIN` to `u64::MAX`; beyond that `get` is an error and `set` leaves the value as it came.
- Dates are also read without leading zeros. A `Y` year under four digits, text after the time that is not a zone, and
  text before `AM`/`PM` that is not spaces, are not dates.
- An alias that already has arguments takes no more (`date_parsed:true` is `CastError::Invalid`).
- JSON nested deeper than 127 levels is `CastError::Invalid`, not an empty list or object. PHP reads up to 512.
- `hashed` refuses a bcrypt hash that does not fit the configured algorithm and rounds. `hashed` and `encrypted` answer
  an error outside the application.

Packaging:

- Works with `laravel-rust` 0.1.0 as well as later 0.1 releases. New dependency: `thiserror`; with `dynamic`, also
  `bigdecimal` and `serde_json`.
- The published package holds the library and its benchmark only: no tests or test fixtures.

## 0.1.0

First release: `DateCast` and `DateTimeCast` as model field types, with `Parsed`, `MonthYear` and custom formats
declared with `date_format!`. Patterns come from `php-dates`; the display format is set once with `configure`.
