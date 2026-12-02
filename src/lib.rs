//! Eloquent-style attribute casts for laravel-rust models.
//!
//! laravel-rust models have typed fields and no cast hook, so a cast is the field's type, the way
//! `Encrypted<T>` is. `get` is `Decode` + `Serialize`, `set` is `From<&T> for Value` + `Deserialize`.
//!
//! ```ignore
//! #[model]
//! struct Invoice {
//!     id: i64,
//!     issued_at: DateCast,                  // DateCast::class
//!     paid_at: Option<DateTimeCast<Parsed>>, // DateTimeCast::SETPARSED
//!     period: Option<DateCast<MonthYear>>,  // DateCast::SETONLYMONTHYEAR
//! }
//! ```

mod cast;
mod config;
mod kind;
mod pattern;

pub use cast::{Cast, DateCast, DateTimeCast};
pub use config::configure;
pub use kind::{Configured, DateAndTime, DateOnly, Format, Kind, MonthYear, Parsed, Storage};
pub use php_dates::{DateConfig, DatePatterns, Error, PhpDatePattern, Result};
