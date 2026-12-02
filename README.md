# laravel-casts

Eloquent-style casts for laravel-rust models. laravel-rust has no cast hook: a cast is the field's type
(like `Encrypted<T>`), so `get` is `Decode` + `Serialize` and `set` is `Into<Value>` + `Deserialize`.
Port of the casts in [reynotech/laravel-query-builder-custom](https://github.com/reynotech/laravel-query-builder-custom).

| PHP | Rust |
|---|---|
| `DateCast::class` | `DateCast` |
| `DateTimeCast::class` | `DateTimeCast` |
| `DateCast::SETPARSED` | `DateCast<Parsed>` |
| `DateCast::SETONLYMONTHYEAR` | `DateCast<MonthYear>` |
| `config('query_builder_custom.dates.value.*')` | `laravel_casts::configure(DateConfig { value: DatePatterns { date, .. }, .. })` |

```rust
#[model]
struct Invoice {
    id: i64,
    issued_at: DateCast,                    // DATE column, serialized as d/m/y
    due_at: Option<DateTimeCast>,           // DATETIME column, serialized as d/m/y h:i A
    period: Option<DateCast<MonthYear>>,    // serialized and read as m/Y
}
```

Patterns, parsing and the Day.js export come from [`php-dates`](https://crates.io/crates/php-dates); `DateConfig` is its type.
Call `laravel_casts::configure(DateConfig { .. })` once at boot: `Decode`/`Serialize` get no application context.
Without `Parsed`, a request must send the storage format (`Y-m-d`); with it, the configured pattern too.

Tests need MySQL: `quay start tenancy-mysql`, then `cargo test`.

Month and day names are in English.

## Custom format

Declare a format once with `date_format!` and use it as the cast's type parameter:

```rust
laravel_casts::date_format!(pub MonthDash, "M - Y");          // Feb - 2026, get and set
laravel_casts::date_format!(pub Mixed, get = "d/m/Y", set = "Y-m-d");

due_at: Option<DateCast<MonthDash>>,
```

Tokens are those of [`php-dates`](https://crates.io/crates/php-dates) 0.2: every token of PHP's `DateTime::format()`, in English.
