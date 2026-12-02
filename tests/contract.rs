//! `ColumnCast`: casts of your own, and the date casts through it. No database.

use laravel::db::{Nullable, Value};
use laravel_casts::{CastError, ColumnCast, DateCast, DateTimeCast, impl_column_cast};
use serde::{Deserialize, Serialize};

/// Cents in the column, `12.50` outside. The same as the example in the docs of `ColumnCast`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
struct Money(i64);

impl ColumnCast for Money {
    type Repr = i64;

    fn from_repr(cents: i64) -> Result<Self, CastError> {
        Ok(Self(cents))
    }
    fn to_repr(&self) -> i64 {
        self.0
    }
}
impl_column_cast!(Money);

impl From<Money> for String {
    fn from(money: Money) -> Self {
        let sign = if money.0 < 0 { "-" } else { "" };
        let cents = money.0.unsigned_abs();
        format!("{sign}{}.{:02}", cents / 100, cents % 100)
    }
}

impl TryFrom<String> for Money {
    type Error = CastError;

    fn try_from(text: String) -> Result<Self, CastError> {
        let refused = || CastError::Rejected(format!("\"{text}\" is not an amount"));
        let (sign, amount) = text
            .strip_prefix('-')
            .map_or(("", text.as_str()), |rest| ("-", rest));
        let (whole, cents) = amount.split_once('.').unwrap_or((amount, ""));
        let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
        if whole.is_empty() || cents.len() > 2 || !digits(whole) || !digits(cents) {
            return Err(refused());
        }
        format!("{sign}{whole}{cents:0<2}")
            .parse()
            .map(Self)
            .map_err(|_| refused())
    }
}

/// A conversion that can fail: `800x600` in a text column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Size {
    width: u32,
    height: u32,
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

/// `value.into()`. (`Value::from(..)` overflows the trait solver in `laravel-rust` 0.1.)
fn bound<'a>(value: impl Into<Value<'a>>) -> Value<'a> {
    value.into()
}

#[test]
fn the_macro_gives_a_cast_the_traits_of_a_model_field() {
    let money = Money(1250);
    let stored = Value::BigInteger(Some(1250));

    assert_eq!(<Value as From<Money>>::from(money), stored);
    assert_eq!(<Value as From<&Money>>::from(&money), stored);
    assert_eq!(<Value as From<&&Money>>::from(&&money), stored);
    assert_eq!(bound(Some(money)), stored);
    assert_eq!(<Money as Nullable>::null(), Value::BigInteger(None));
    assert_eq!(bound(None::<Money>), Value::BigInteger(None));
}

#[test]
fn null_has_the_encoding_of_the_column() {
    assert_eq!(<Size as Nullable>::null(), <String as Nullable>::null());
    assert_eq!(
        bound(Size {
            width: 800,
            height: 600
        }),
        bound("800x600")
    );
}

#[test]
fn a_column_value_the_cast_cannot_be_is_an_error() {
    assert_eq!(
        Size::from_repr("800x600".into()),
        Ok(Size {
            width: 800,
            height: 600
        })
    );
    assert!(matches!(
        Size::from_repr("wide".into()),
        Err(CastError::Rejected(message)) if message.contains("\"wide\" is not a size")
    ));
    // It is what `Decode` fails with.
    let error: laravel::Error = Size::from_repr("wide".into()).unwrap_err().into();
    assert!(error.to_string().contains("is not a size"));
}

// LC-015: the example everyone will copy handles signs and one or two decimals.
#[test]
fn the_money_example_keeps_the_amount() {
    for (cents, text) in [
        (1250, "12.50"),
        (5, "0.05"),
        (-5, "-0.05"),
        (-150, "-1.50"),
        (i64::MIN, "-92233720368547758.08"),
    ] {
        let json = format!("\"{text}\"");
        assert_eq!(serde_json::to_string(&Money(cents)).unwrap(), json);
        assert_eq!(serde_json::from_str::<Money>(&json).unwrap(), Money(cents));
    }
    assert_eq!(
        serde_json::from_str::<Money>("\"12.5\"").unwrap(),
        Money(1250)
    );
    for text in ["12.005", "1.-5", "+1", ".5", "1.2.3", ""] {
        assert!(
            serde_json::from_str::<Money>(&format!("\"{text}\"")).is_err(),
            "{text}"
        );
    }
}

#[test]
fn a_value_the_cast_refuses_says_so_in_its_own_words() {
    let error = serde_json::from_str::<Money>("\"abc\"").unwrap_err();

    assert!(error.to_string().contains("\"abc\" is not an amount"));
}

#[test]
fn the_date_casts_are_column_casts_too() {
    let day: DateCast = serde_json::from_str("\"2026-01-31\"").unwrap();
    let moment: DateTimeCast = serde_json::from_str("\"2026-01-31 10:05:00\"").unwrap();

    assert_eq!(<DateCast>::from_repr(day.to_repr()), Ok(day));
    assert_eq!(<DateTimeCast>::from_repr(moment.to_repr()), Ok(moment));
    // The same value the column traits bind.
    assert_eq!(bound(day), Value::Date(Some(day.to_repr())));
    assert_eq!(
        <Value as From<&DateTimeCast>>::from(&moment),
        Value::DateTime(Some(moment.to_repr()))
    );
    assert_eq!(<DateCast as Nullable>::null(), Value::Date(None));
    assert_eq!(<DateTimeCast as Nullable>::null(), Value::DateTime(None));
    // Serde is as 0.1.0 published it.
    assert_eq!(serde_json::to_string(&day).unwrap(), "\"31/01/26\"");
    let error = serde_json::from_str::<DateCast>("\"nope\"").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("is not a valid date in the format Y-m-d")
    );
}
