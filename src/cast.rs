use crate::config;
use crate::kind::{DateAndTime, DateOnly, Format, Kind, Storage, midnight};
use crate::pattern::Pattern;
use laravel::db::{AnyRow, Decode, Nullable, Value};
use laravel::time::civil::{Date, DateTime};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::fmt;
use std::marker::PhantomData;

/// A date column that reads with its storage format, writes the same, and serializes with the
/// configured display pattern. Use [`DateCast`] and [`DateTimeCast`] as field types.
pub struct Cast<S, F = crate::Configured> {
    value: DateTime,
    marker: PhantomData<fn() -> (S, F)>,
}

/// `Casts\DateCast`: a `DATE` column. `DateCast<Parsed>` is `DateCast::SETPARSED`,
/// `DateCast<MonthYear>` is `DateCast::SETONLYMONTHYEAR`.
pub type DateCast<F = crate::Configured> = Cast<DateOnly, F>;
/// `Casts\DateTimeCast`: a `DATETIME` column.
pub type DateTimeCast<F = crate::Configured> = Cast<DateAndTime, F>;

impl<S: Storage, F: Format> Cast<S, F> {
    /// Wrap a date-time. A [`DateCast`] keeps the date and drops the time when it is stored.
    #[must_use]
    pub const fn new(value: DateTime) -> Self {
        Self {
            value,
            marker: PhantomData,
        }
    }

    /// The stored date and time. A [`DateCast`] reads midnight.
    #[must_use]
    pub const fn datetime(&self) -> DateTime {
        self.value
    }

    /// The stored date.
    #[must_use]
    pub fn date(&self) -> Date {
        self.value.date()
    }

    /// Format with any PHP pattern, as `$model->date->format('d/m')` does in Carbon.
    ///
    /// # Errors
    /// Returns [`crate::Error`] for a pattern that is not supported.
    pub fn format(&self, pattern: &str) -> crate::Result<String> {
        Ok(Pattern::compile(pattern)?.format(&self.value))
    }

    /// PHP `get`: the cast's own display pattern, or the configured one.
    fn display(&self) -> crate::Result<String> {
        let pattern = F::get().map_or_else(|| config::pattern(S::KIND), str::to_owned);
        Ok(Pattern::compile(&pattern)?.format(&self.value))
    }

    /// PHP `set`: the value of the incoming request, or `None` when it does not parse. A custom
    /// [`Format`] is not vetted by [`crate::configure`], so a bad pattern is an error here.
    fn parse(text: &str) -> crate::Result<Option<Self>> {
        let storage = Pattern::compile(S::KIND.storage())?;
        let parsed = if F::PARSE_SET {
            let pattern = F::set().map_or_else(|| config::pattern(S::KIND), str::to_owned);
            Pattern::compile(&pattern)?
                .parse(text)
                .or_else(|| storage.parse(text))
        } else {
            storage.parse(text)
        };
        Ok(parsed.map(|value| {
            Self::new(if S::KIND == Kind::Date {
                midnight(value.date())
            } else {
                value
            })
        }))
    }
}

impl<S: Storage, F: Format> Decode for Cast<S, F> {
    fn decode(row: &AnyRow, index: usize) -> laravel::Result<Self> {
        Ok(match S::KIND {
            Kind::Date => Self::new(midnight(Date::decode(row, index)?)),
            Kind::DateTime => Self::new(DateTime::decode(row, index)?),
        })
    }
}

impl<S: Storage, F: Format> Nullable for Cast<S, F> {
    fn null() -> Value<'static> {
        match S::KIND {
            Kind::Date => Value::Date(None),
            Kind::DateTime => Value::DateTime(None),
        }
    }
}

impl<S: Storage, F: Format> From<Cast<S, F>> for Value<'_> {
    fn from(cast: Cast<S, F>) -> Self {
        match S::KIND {
            Kind::Date => Value::Date(Some(cast.value.date())),
            Kind::DateTime => Value::DateTime(Some(cast.value)),
        }
    }
}

impl<'a, S: Storage, F: Format> From<&'a Cast<S, F>> for Value<'a> {
    fn from(cast: &'a Cast<S, F>) -> Self {
        (*cast).into()
    }
}

impl<'a, S: Storage, F: Format> From<&&'a Cast<S, F>> for Value<'a> {
    fn from(cast: &&'a Cast<S, F>) -> Self {
        (**cast).into()
    }
}

impl<S: Storage, F: Format> Serialize for Cast<S, F> {
    fn serialize<T: Serializer>(&self, serializer: T) -> Result<T::Ok, T::Error> {
        serializer.serialize_str(&self.display().map_err(serde::ser::Error::custom)?)
    }
}

impl<'de, S: Storage, F: Format> Deserialize<'de> for Cast<S, F> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text)
            .map_err(de::Error::custom)?
            .ok_or_else(|| {
                de::Error::custom(format!("\"{text}\" is not a valid {}", Self::expected()))
            })
    }
}

impl<S: Storage, F: Format> Cast<S, F> {
    fn expected() -> String {
        let pattern = if F::PARSE_SET {
            F::set().map_or_else(|| config::pattern(S::KIND), str::to_owned)
        } else {
            S::KIND.storage().to_owned()
        };
        format!("date in the format {pattern}")
    }
}

impl<S, F> Clone for Cast<S, F> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<S, F> Copy for Cast<S, F> {}
impl<S, F> PartialEq for Cast<S, F> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}
impl<S, F> Eq for Cast<S, F> {}
impl<S, F> PartialOrd for Cast<S, F> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl<S, F> Ord for Cast<S, F> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.value.cmp(&other.value)
    }
}
impl<S, F> std::hash::Hash for Cast<S, F> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}
impl<S, F> fmt::Debug for Cast<S, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Cast").field(&self.value).finish()
    }
}
