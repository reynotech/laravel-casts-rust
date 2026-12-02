//! Casts chosen at run time, by name, over JSON values, as a `cast_array()` helper over Eloquent casts does in PHP.
//!
//! The typed casts ([`crate::DateCast`] and friends) are fixed when the program compiles. A schema stored as data
//! (a field definition that says `"cast": "date:true"`) needs the cast to be a string, the way Eloquent's
//! `$casts` takes one. `Caster::parse("float")` or `"DateCast:true,m/Y,m/Y"` gives that cast, and [`cast_array`] applies
//! a map of them to a row.
//!
//! What is supported: `integer`/`int`, `float`/`double`/`real`, `string`, `boolean`/`bool`, `decimal[:places]`,
//! `array`/`json`/`json:unicode`/`collection`/`object`, `DateCast`/`DateTimeCast` with their
//! `:setParsing,getFormat,setFormat` arguments (the class may carry its namespace), and the two that the framework
//! implements: `hashed` (`laravel::hash`) and `encrypted[:array|json|object|collection]` (`laravel::crypt`). Aliases
//! (`date`, `date_parsed`, `date_month_year`, `datetime`, `immutable_date`, `immutable_datetime`) are in [`Aliases`].
//!
//! `hashed` and `encrypted` need the application (the bcrypt rounds and `APP_KEY` are its configuration) and answer
//! [`CastError::Failed`] outside it. Hashing runs on the blocking pool, so `hashed` is written with [`Caster::set_async`], [`CastSet::apply_async`] or
//! [`cast_array_async`].

use crate::config;
use crate::kind::Kind;
use crate::pattern::Pattern;
use bigdecimal::{BigDecimal, RoundingMode};
use laravel::time::civil::{Date, DateTime};
use serde_json::{Map, Number, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Which way a value goes: out of storage (`Get`) or towards it (`Set`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Read a stored value.
    Get,
    /// Prepare a value to be stored.
    Set,
}

pub use crate::error::CastError;

fn invalid(cast: &str, reason: impl Into<String>) -> CastError {
    CastError::Invalid {
        cast: cast.to_owned(),
        reason: reason.into(),
    }
}

/// `name:arguments`.
fn split_arguments(spec: &str) -> (&str, Option<&str>) {
    spec.split_once(':')
        .map_or((spec, None), |(name, arguments)| (name, Some(arguments)))
}

/// Short names for casts, resolved before the cast is read.
///
/// An argument list after the alias (`date:true`) goes on to whatever the alias stands for. An alias that already stands
/// for a cast with arguments (`date_parsed`) takes none: [`CastError::Invalid`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aliases(BTreeMap<String, String>);

impl Default for Aliases {
    /// `date` is `DateCast`, `date_parsed` is `DateCast:true`, `date_month_year` is `DateCast:true,m/Y,m/Y`, and the
    /// Eloquent date casts (`datetime`, `immutable_datetime`, `immutable_date`) are our own `DateTimeCast` and
    /// `DateCast`.
    fn default() -> Self {
        Self::none()
            .with("date", "DateCast")
            .with("date_parsed", "DateCast:true")
            .with("date_month_year", "DateCast:true,m/Y,m/Y")
            .with("datetime", "DateTimeCast")
            .with("immutable_datetime", "DateTimeCast")
            .with("immutable_date", "DateCast")
    }
}

impl Aliases {
    /// No aliases at all.
    #[must_use]
    pub fn none() -> Self {
        Self(BTreeMap::new())
    }

    /// Add (or replace) an alias.
    #[must_use]
    pub fn with(mut self, alias: impl Into<String>, cast: impl Into<String>) -> Self {
        self.0.insert(alias.into(), cast.into());
        self
    }

    fn resolve(&self, spec: &str) -> Result<String, CastError> {
        let (name, arguments) = split_arguments(spec);
        let alias = self.0.get(name);
        let resolved = alias.map_or(name, String::as_str);

        match arguments {
            // Two argument lists would be read as one that means something else.
            Some(_) if alias.is_some() && split_arguments(resolved).1.is_some() => Err(invalid(
                spec,
                format!("`{name}` stands for `{resolved}`, which has its arguments"),
            )),
            Some(arguments) => Ok(format!("{resolved}:{arguments}")),
            None => Ok(resolved.to_owned()),
        }
    }
}

/// A future that is boxed so that [`AttributeCast`] can be used as `dyn`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A cast chosen at run time: the contract that [`CastSet`] applies to each field, over JSON values.
///
/// [`Caster`] implements it for the casts of this crate. Implement it for your own (Laravel's `CastsAttributes` class
/// in `$casts`), then put it in a [`CastSet`] with [`CastSet::with`], or give it a name in a [`Registry`] to chose it
/// by text, as in `"money:USD"`.
///
/// ```
/// use laravel_casts::dynamic::{AttributeCast, CastError, CastSet, Mode};
/// use serde_json::{Value, json};
///
/// /// Stored in cents, shown in units.
/// #[derive(Debug)]
/// struct Cents;
///
/// impl AttributeCast for Cents {
///     fn get(&self, value: &Value) -> Result<Value, CastError> {
///         Ok(json!(value.as_i64().unwrap_or_default() as f64 / 100.0))
///     }
///     fn set(&self, value: &Value) -> Result<Value, CastError> {
///         Ok(json!((value.as_f64().unwrap_or_default() * 100.0).round() as i64))
///     }
/// }
///
/// let casts = CastSet::default().with("price", Cents);
/// let row = json!({ "price": 1250, "note": "x" }).as_object().unwrap().clone();
///
/// assert_eq!(casts.apply(&row, Mode::Get).unwrap()["price"], json!(12.5));
/// ```
pub trait AttributeCast: fmt::Debug + Send + Sync {
    /// The value as it is read from storage.
    ///
    /// # Errors
    /// A value the cast cannot take.
    fn get(&self, value: &Value) -> Result<Value, CastError>;

    /// The value as it is stored.
    ///
    /// # Errors
    /// A value the cast cannot take.
    fn set(&self, value: &Value) -> Result<Value, CastError>;

    /// Like [`AttributeCast::set`], for a cast that has to wait (hashing). [`CastSet::apply_async`] writes with this.
    /// By default it is [`AttributeCast::set`].
    fn set_async<'a>(&'a self, value: &'a Value) -> BoxFuture<'a, Result<Value, CastError>> {
        Box::pin(std::future::ready(self.set(value)))
    }

    /// What `cast_array()` does to the result after the cast, for the casts it knows by their exact name. By default,
    /// nothing.
    fn tidy(&self, value: Value) -> Value {
        value
    }

    /// Whether `cast_array()` leaves an empty text alone for this cast: nothing typed is not zero. By default, no.
    fn skips_empty(&self) -> bool {
        false
    }
}

impl AttributeCast for Caster {
    fn get(&self, value: &Value) -> Result<Value, CastError> {
        Self::get(self, value)
    }

    fn set(&self, value: &Value) -> Result<Value, CastError> {
        Self::set(self, value)
    }

    fn set_async<'a>(&'a self, value: &'a Value) -> BoxFuture<'a, Result<Value, CastError>> {
        Box::pin(Self::set_async(self, value))
    }

    fn tidy(&self, value: Value) -> Value {
        Self::tidy(self, value)
    }

    fn skips_empty(&self) -> bool {
        Self::skips_empty(self)
    }
}

type Factory = Arc<dyn Fn(Option<&str>) -> Result<Arc<dyn AttributeCast>, CastError> + Send + Sync>;

/// The casts that can be chosen by name: the ones of this crate, the [`Aliases`], and your own.
///
/// A name registered here is read before the [`Aliases`] and before `Caster` is asked, so `with("date", ..)` replaces
/// the built-in `date`. Its factory gets what follows the `:` (`money:USD` gives `Some("USD")`).
///
/// ```
/// use laravel_casts::dynamic::{AttributeCast, CastError, CastSet, Mode, Registry};
/// use serde_json::{Value, json};
///
/// #[derive(Debug)]
/// struct Upper;
/// impl AttributeCast for Upper {
///     fn get(&self, value: &Value) -> Result<Value, CastError> {
///         Ok(json!(value.as_str().unwrap_or_default().to_uppercase()))
///     }
///     fn set(&self, value: &Value) -> Result<Value, CastError> {
///         Ok(value.clone())
///     }
/// }
///
/// let registry = Registry::default().with("upper", |_arguments| Ok(Box::new(Upper)));
/// let casts = CastSet::parse_in([("name", "upper"), ("copies", "integer")], &registry).unwrap();
/// let row = json!({ "name": "ana", "copies": "2" }).as_object().unwrap().clone();
///
/// let read = casts.apply(&row, Mode::Get).unwrap();
/// assert_eq!(read["name"], json!("ANA"));
/// assert_eq!(read["copies"], json!(2));
/// ```
#[derive(Clone, Default)]
pub struct Registry {
    aliases: Aliases,
    custom: BTreeMap<String, Factory>,
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registry")
            .field("aliases", &self.aliases)
            .field("custom", &self.custom.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Registry {
    /// The casts of this crate with the default [`Aliases`], and none of your own.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Use these aliases instead of the default ones.
    #[must_use]
    pub fn with_aliases(mut self, aliases: Aliases) -> Self {
        self.aliases = aliases;
        self
    }

    /// Register a cast by name. The factory gets the arguments after the `:`, if there are any.
    #[must_use]
    pub fn with(
        mut self,
        name: impl Into<String>,
        factory: impl Fn(Option<&str>) -> Result<Box<dyn AttributeCast>, CastError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.custom.insert(
            name.into(),
            Arc::new(move |arguments| factory(arguments).map(Arc::from)),
        );
        self
    }

    /// Reads a cast from its text: a registered name, or one of this crate.
    ///
    /// # Errors
    /// [`CastError::Unsupported`] for a name nobody knows, or whatever the cast says of its arguments.
    pub fn parse(&self, spec: &str) -> Result<Arc<dyn AttributeCast>, CastError> {
        // The name as written, then what it is an alias of.
        let (name, arguments) = split_arguments(spec);
        if let Some(factory) = self.custom.get(name) {
            return factory(arguments);
        }

        let resolved = self.aliases.resolve(spec)?;
        let (name, arguments) = split_arguments(&resolved);
        if let Some(factory) = self.custom.get(name) {
            return factory(arguments);
        }

        Ok(Arc::new(Caster::parse_with(spec, &self.aliases)?))
    }
}

/// How `cast_array()` tidies the value of a few casts, which it knows by their exact name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tidy {
    Integer,
    Float,
    Boolean,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Inner {
    Plain,
    Integer,
    Float,
    Text,
    Boolean,
    Decimal(u8),
    Json {
        unicode: bool,
        empty: Empty,
        collection: bool,
    },
    Date(DateSpec),
    Hashed,
    Encrypted(Sealed),
}

/// What an `encrypted` cast seals: text, or JSON written as text first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sealed {
    Text,
    Json { empty: Empty, collection: bool },
}

/// What a JSON cast reads from nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Empty {
    List,
    Object,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DateSpec {
    kind: Kind,
    parse_set: bool,
    get: Option<Arc<Pattern>>,
    set: Option<Arc<Pattern>>,
}

/// One cast, read from its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caster {
    spec: String,
    inner: Inner,
    tidy: Option<Tidy>,
}

impl Caster {
    /// Reads a cast like `float`, `decimal:2` or `DateCast:true,m/Y,m/Y`, with the default [`Aliases`].
    /// An empty text is no cast: values pass through.
    ///
    /// # Errors
    /// [`CastError::Unsupported`] for a name this port does not know, [`CastError::Invalid`] or
    /// [`CastError::Pattern`] for arguments it cannot use.
    pub fn parse(spec: &str) -> Result<Self, CastError> {
        Self::parse_with(spec, &Aliases::default())
    }

    /// Like [`Caster::parse`], with your own aliases.
    ///
    /// # Errors
    /// The same as [`Caster::parse`].
    pub fn parse_with(spec: &str, aliases: &Aliases) -> Result<Self, CastError> {
        // `cast_array()` tidies by the name as written, before any alias.
        let tidy = match spec {
            "integer" => Some(Tidy::Integer),
            "float" | "double" => Some(Tidy::Float),
            "boolean" => Some(Tidy::Boolean),
            _ => None,
        };

        let resolved = aliases.resolve(spec)?;
        let (name, arguments) = split_arguments(&resolved);

        let inner = match name {
            "" => Inner::Plain,
            "integer" | "int" => Inner::Integer,
            "float" | "double" | "real" => Inner::Float,
            "string" => Inner::Text,
            "boolean" | "bool" => Inner::Boolean,
            "decimal" => Inner::Decimal(decimal_places(spec, arguments)?),
            "json" if arguments == Some("unicode") => Inner::Json {
                unicode: true,
                empty: Empty::List,
                collection: false,
            },
            "array" | "json" | "collection" => Inner::Json {
                unicode: false,
                empty: Empty::List,
                collection: name == "collection",
            },
            "object" => Inner::Json {
                unicode: false,
                empty: Empty::Object,
                collection: false,
            },
            "hashed" if arguments.is_none() => Inner::Hashed,
            "encrypted" => Inner::Encrypted(match arguments {
                None => Sealed::Text,
                Some("array" | "json") => Sealed::Json {
                    empty: Empty::List,
                    collection: false,
                },
                Some("collection") => Sealed::Json {
                    empty: Empty::List,
                    collection: true,
                },
                Some("object") => Sealed::Json {
                    empty: Empty::Object,
                    collection: false,
                },
                Some(_) => return Err(CastError::Unsupported(spec.to_owned())),
            }),
            other => match class_kind(other) {
                Some(kind) => Inner::Date(date_spec(spec, kind, arguments)?),
                None => return Err(CastError::Unsupported(spec.to_owned())),
            },
        };

        Ok(Self {
            spec: spec.to_owned(),
            inner,
            tidy,
        })
    }

    /// The value as it is read from storage.
    ///
    /// # Errors
    /// [`CastError::Invalid`] for a value the cast cannot take (an array as an integer, text that is not a number
    /// as a decimal).
    pub fn get(&self, value: &Value) -> Result<Value, CastError> {
        if value.is_null() {
            return Ok(Value::Null);
        }

        match &self.inner {
            Inner::Plain => Ok(value.clone()),
            Inner::Integer => to_integer(&self.spec, value),
            Inner::Float => to_float(&self.spec, value),
            Inner::Text => to_text(&self.spec, value),
            Inner::Boolean => Ok(Value::Bool(to_bool(value))),
            Inner::Decimal(places) => to_decimal(&self.spec, value, *places),
            Inner::Json {
                empty, collection, ..
            } => from_json(&self.spec, value, *empty, *collection),
            Inner::Date(date) => date.get(&self.spec, value),
            // The hash is what is stored and what is read.
            Inner::Hashed => Ok(value.clone()),
            Inner::Encrypted(sealed) => self.open(*sealed, value),
        }
    }

    /// The value as it is stored.
    ///
    /// # Errors
    /// [`CastError::Invalid`] for a JSON value that cannot be written.
    pub fn set(&self, value: &Value) -> Result<Value, CastError> {
        match &self.inner {
            // Nothing stays nothing: Eloquent writes a JSON cast's `null` as `null`.
            Inner::Json { .. } if value.is_null() => Ok(Value::Null),
            Inner::Json { unicode, .. } => Ok(Value::String(to_json(value, *unicode))),
            Inner::Date(date) => date.set(&self.spec, value),
            Inner::Hashed if value.is_null() => Ok(Value::Null),
            Inner::Hashed => Err(CastError::NeedsAsync(self.spec.clone())),
            Inner::Encrypted(sealed) => self.seal(*sealed, value),
            // Eloquent leaves the others as they come; `cast_array()` tidies a few afterwards.
            _ => Ok(value.clone()),
        }
    }

    /// Like [`Caster::set`], and the way to write a `hashed` cast: a text that is not yet a bcrypt hash is hashed with
    /// `laravel::hash::make`, which needs the application and a Tokio runtime. A bcrypt hash is kept as it is when it
    /// is a `$2y$` hash whose cost is not above the configured rounds, as Laravel's `hashed` cast requires.
    ///
    /// # Errors
    /// The same as [`Caster::set`]; [`CastError::Invalid`] for a bcrypt hash that does not fit the configuration;
    /// [`CastError::Failed`] outside the application, or when hashing fails (a password longer than bcrypt reads).
    pub async fn set_async(&self, value: &Value) -> Result<Value, CastError> {
        if !matches!(self.inner, Inner::Hashed) || value.is_null() {
            return self.set(value);
        }

        let text = match to_text(&self.spec, value)? {
            Value::String(text) => text,
            _ => return Err(invalid(&self.spec, "only text can be hashed")),
        };

        self.inside_the_application()?;

        // A hash is stored as it is: hashing it again would make it a password nobody typed. One the application would
        // not make is refused: it came from outside, and its cost is what every later login would pay.
        if is_bcrypt_hash(&text) {
            return if fits_the_configuration(&text, laravel::config().hashing.rounds) {
                Ok(Value::String(text))
            } else {
                Err(invalid(
                    &self.spec,
                    "the bcrypt hash does not match the configured algorithm and rounds",
                ))
            };
        }

        let hash = laravel::hash::make(&text)
            .await
            .map_err(|error| failed(&self.spec, &error))?;

        Ok(Value::String(hash.as_str().to_owned()))
    }

    fn open(&self, sealed: Sealed, value: &Value) -> Result<Value, CastError> {
        let Value::String(payload) = value else {
            return Err(invalid(&self.spec, "an encrypted value is text"));
        };
        self.inside_the_application()?;
        let plain =
            laravel::crypt::decrypt_string(payload).map_err(|error| failed(&self.spec, &error))?;

        match sealed {
            Sealed::Text => Ok(Value::String(plain)),
            Sealed::Json { empty, collection } => {
                from_json(&self.spec, &Value::String(plain), empty, collection)
            }
        }
    }

    fn seal(&self, sealed: Sealed, value: &Value) -> Result<Value, CastError> {
        if value.is_null() {
            return Ok(Value::Null);
        }

        let plain = match sealed {
            Sealed::Text => match to_text(&self.spec, value)? {
                Value::String(text) => text,
                _ => return Err(invalid(&self.spec, "only text can be encrypted")),
            },
            Sealed::Json { .. } => to_json(value, false),
        };
        self.inside_the_application()?;
        let payload =
            laravel::crypt::encrypt_string(&plain).map_err(|error| failed(&self.spec, &error))?;

        Ok(Value::String(payload))
    }

    /// `laravel::hash` and `laravel::crypt` panic without an application; this crate answers an error instead.
    fn inside_the_application(&self) -> Result<(), CastError> {
        if laravel::context::Context::current().is_some() {
            return Ok(());
        }

        Err(failed(
            &self.spec,
            &"it needs the application: a request, a command, `Application::scope` or `laravel::task::spawn`",
        ))
    }

    fn tidy(&self, value: Value) -> Value {
        match (self.tidy, &value) {
            (_, Value::Null) | (None, _) => value,
            // A number that does not fit stays as it came.
            (Some(Tidy::Integer), _) => integer_value(&value).map_or(value, Value::Number),
            (Some(Tidy::Float), _) => float_value(&value)
                .and_then(Number::from_f64)
                .map_or(value, Value::Number),
            (Some(Tidy::Boolean), _) => Value::Bool(filter_bool(&value)),
        }
    }

    /// Whether `cast_array()` leaves an empty text alone for this cast: nothing typed is not zero.
    fn skips_empty(&self) -> bool {
        self.tidy.is_some()
    }
}

/// What can stand for a cast in a list of `(field, cast)`: its text (`"decimal:2"`), or the cast itself.
///
/// Texts are read with the [`Registry`] (aliases, your registered names, the casts of this crate). A cast in code,
/// anything that implements [`AttributeCast`], is used as it is. A list has one type of cast, so to mix texts and
/// objects in one list wrap each in a [`Spec`].
pub trait IntoCast {
    /// The cast, read with `registry` if it is a text.
    ///
    /// # Errors
    /// [`CastError::Unsupported`] or [`CastError::Invalid`] for a text that is not a cast.
    fn into_cast(self, registry: &Registry) -> Result<Arc<dyn AttributeCast>, CastError>;
}

impl IntoCast for &str {
    fn into_cast(self, registry: &Registry) -> Result<Arc<dyn AttributeCast>, CastError> {
        registry.parse(self)
    }
}

impl IntoCast for String {
    fn into_cast(self, registry: &Registry) -> Result<Arc<dyn AttributeCast>, CastError> {
        registry.parse(&self)
    }
}

impl IntoCast for &String {
    fn into_cast(self, registry: &Registry) -> Result<Arc<dyn AttributeCast>, CastError> {
        registry.parse(self)
    }
}

impl IntoCast for Arc<dyn AttributeCast> {
    fn into_cast(self, _registry: &Registry) -> Result<Arc<dyn AttributeCast>, CastError> {
        Ok(self)
    }
}

impl IntoCast for Box<dyn AttributeCast> {
    fn into_cast(self, _registry: &Registry) -> Result<Arc<dyn AttributeCast>, CastError> {
        Ok(Arc::from(self))
    }
}

impl<C: AttributeCast + 'static> IntoCast for C {
    fn into_cast(self, _registry: &Registry) -> Result<Arc<dyn AttributeCast>, CastError> {
        Ok(Arc::new(self))
    }
}

/// A cast that is a text or an object, for a list that has both.
///
/// ```
/// use laravel_casts::dynamic::{AttributeCast, CastError, Mode, Spec, cast_array};
/// use serde_json::{Value, json};
///
/// #[derive(Debug)]
/// struct Cents;
/// impl AttributeCast for Cents {
///     fn get(&self, value: &Value) -> Result<Value, CastError> {
///         Ok(json!(value.as_i64().unwrap_or_default() as f64 / 100.0))
///     }
///     fn set(&self, value: &Value) -> Result<Value, CastError> {
///         Ok(value.clone())
///     }
/// }
///
/// let row = json!({ "copies": "3", "price": 1250 }).as_object().unwrap().clone();
/// let read = cast_array(
///     [("copies", Spec::from("integer")), ("price", Spec::from(Cents))],
///     &row,
///     Mode::Get,
/// )
/// .unwrap();
///
/// assert_eq!(read["copies"], json!(3));
/// assert_eq!(read["price"], json!(12.5));
/// ```
#[derive(Debug, Clone)]
pub enum Spec {
    /// A cast written as text.
    Text(String),
    /// A cast that is already an object.
    Cast(Arc<dyn AttributeCast>),
}

impl From<&str> for Spec {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Spec {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl<C: AttributeCast + 'static> From<C> for Spec {
    fn from(cast: C) -> Self {
        Self::Cast(Arc::new(cast))
    }
}

impl IntoCast for Spec {
    fn into_cast(self, registry: &Registry) -> Result<Arc<dyn AttributeCast>, CastError> {
        match self {
            Self::Text(text) => registry.parse(&text),
            Self::Cast(cast) => Ok(cast),
        }
    }
}

/// A list of `(field, cast)` where each cast is a text or an object, without wrapping each one in a [`Spec`].
///
/// ```
/// use laravel_casts::casts;
/// use laravel_casts::dynamic::{AttributeCast, CastError, Mode, cast_array};
/// use serde_json::{Value, json};
///
/// #[derive(Debug)]
/// struct Cents;
/// impl AttributeCast for Cents {
///     fn get(&self, value: &Value) -> Result<Value, CastError> {
///         Ok(json!(value.as_i64().unwrap_or_default() as f64 / 100.0))
///     }
///     fn set(&self, value: &Value) -> Result<Value, CastError> {
///         Ok(value.clone())
///     }
/// }
///
/// let row = json!({ "copies": "3", "price": 1250 }).as_object().unwrap().clone();
/// let read = cast_array(
///     casts! { "copies" => "integer", "price" => Cents },
///     &row,
///     Mode::Get,
/// )
/// .unwrap();
///
/// assert_eq!(read["copies"], json!(3));
/// assert_eq!(read["price"], json!(12.5));
/// ```
#[macro_export]
macro_rules! casts {
    ($($field:expr => $cast:expr),* $(,)?) => {
        [$(($field, $crate::dynamic::Spec::from($cast))),*]
    };
}

/// A map of casts, read once: `field -> cast`.
#[derive(Debug, Clone, Default)]
pub struct CastSet(BTreeMap<String, Arc<dyn AttributeCast>>);

impl CastSet {
    /// Reads `(field, cast)` pairs with the default [`Aliases`].
    ///
    /// # Errors
    /// The first cast that [`Caster::parse`] rejects.
    pub fn parse<K, V>(casts: impl IntoIterator<Item = (K, V)>) -> Result<Self, CastError>
    where
        K: Into<String>,
        V: IntoCast,
    {
        Self::parse_in(casts, &Registry::default())
    }

    /// Like [`CastSet::parse`], with your own aliases.
    ///
    /// # Errors
    /// The first cast that [`Caster::parse_with`] rejects.
    pub fn parse_with<K, V>(
        casts: impl IntoIterator<Item = (K, V)>,
        aliases: &Aliases,
    ) -> Result<Self, CastError>
    where
        K: Into<String>,
        V: IntoCast,
    {
        Self::parse_in(casts, &Registry::new().with_aliases(aliases.clone()))
    }

    /// Like [`CastSet::parse`], with a [`Registry`]: your own casts, by name.
    ///
    /// # Errors
    /// The first cast that [`Registry::parse`] rejects.
    pub fn parse_in<K, V>(
        casts: impl IntoIterator<Item = (K, V)>,
        registry: &Registry,
    ) -> Result<Self, CastError>
    where
        K: Into<String>,
        V: IntoCast,
    {
        casts
            .into_iter()
            .map(|(field, cast)| Ok((field.into(), cast.into_cast(registry)?)))
            .collect::<Result<_, CastError>>()
            .map(Self)
    }

    /// Give a field a cast of your own (or replace the one it has).
    #[must_use]
    pub fn with(mut self, field: impl Into<String>, cast: impl AttributeCast + 'static) -> Self {
        self.0.insert(field.into(), Arc::new(cast));
        self
    }

    /// The cast of a field, if it has one.
    #[must_use]
    pub fn get(&self, field: &str) -> Option<&dyn AttributeCast> {
        self.0.get(field).map(Arc::as_ref)
    }

    /// Casts every field of `data` that has a cast, and leaves the rest as they are.
    ///
    /// # Errors
    /// The first value a cast cannot take.
    pub fn apply(
        &self,
        data: &Map<String, Value>,
        mode: Mode,
    ) -> Result<Map<String, Value>, CastError> {
        let mut data = data.clone();

        for (field, value) in &mut data {
            let Some(caster) = self.0.get(field) else {
                continue;
            };

            // An empty text is not zero: in a dictionary the `0` is an answer.
            if caster.skips_empty() && value.as_str() == Some("") {
                continue;
            }

            let cast = match mode {
                Mode::Get => caster.get(value)?,
                Mode::Set => caster.set(value)?,
            };
            *value = caster.tidy(cast);
        }

        Ok(data)
    }

    /// Like [`CastSet::apply`], and the way to apply a set that has a `hashed` cast.
    ///
    /// # Errors
    /// The first value a cast cannot take.
    pub async fn apply_async(
        &self,
        data: &Map<String, Value>,
        mode: Mode,
    ) -> Result<Map<String, Value>, CastError> {
        let mut data = data.clone();

        for (field, value) in &mut data {
            let Some(caster) = self.0.get(field) else {
                continue;
            };

            if caster.skips_empty() && value.as_str() == Some("") {
                continue;
            }

            let cast = match mode {
                Mode::Get => caster.get(value)?,
                Mode::Set => caster.set_async(value).await?,
            };
            *value = caster.tidy(cast);
        }

        Ok(data)
    }
}

/// `cast_array($casts, $data, $mode)`: the fields of `data` that have a cast, cast; the rest untouched.
///
/// # Errors
/// A cast that cannot be read, or a value it cannot take.
///
/// ```
/// use laravel_casts::dynamic::{Mode, cast_array};
/// use serde_json::json;
///
/// let data = json!({ "copies": "3", "note": "x" }).as_object().unwrap().clone();
/// let cast = cast_array([("copies", "integer")], &data, Mode::Get).unwrap();
///
/// assert_eq!(cast["copies"], json!(3));
/// assert_eq!(cast["note"], json!("x"));
/// ```
pub fn cast_array<K, V>(
    casts: impl IntoIterator<Item = (K, V)>,
    data: &Map<String, Value>,
    mode: Mode,
) -> Result<Map<String, Value>, CastError>
where
    K: Into<String>,
    V: IntoCast,
{
    CastSet::parse(casts)?.apply(data, mode)
}

/// [`cast_array`], for casts that include `hashed`.
///
/// # Errors
/// A cast that cannot be read, or a value it cannot take.
pub async fn cast_array_async<K, V>(
    casts: impl IntoIterator<Item = (K, V)>,
    data: &Map<String, Value>,
    mode: Mode,
) -> Result<Map<String, Value>, CastError>
where
    K: Into<String>,
    V: IntoCast,
{
    CastSet::parse(casts)?.apply_async(data, mode).await
}

/// [`cast_array`] with a [`Registry`]: your own casts, by name.
///
/// # Errors
/// A cast that cannot be read, or a value it cannot take.
pub fn cast_array_in<K, V>(
    casts: impl IntoIterator<Item = (K, V)>,
    registry: &Registry,
    data: &Map<String, Value>,
    mode: Mode,
) -> Result<Map<String, Value>, CastError>
where
    K: Into<String>,
    V: IntoCast,
{
    CastSet::parse_in(casts, registry)?.apply(data, mode)
}

/// [`cast_array_async`] with a [`Registry`].
///
/// # Errors
/// A cast that cannot be read, or a value it cannot take.
pub async fn cast_array_in_async<K, V>(
    casts: impl IntoIterator<Item = (K, V)>,
    registry: &Registry,
    data: &Map<String, Value>,
    mode: Mode,
) -> Result<Map<String, Value>, CastError>
where
    K: Into<String>,
    V: IntoCast,
{
    CastSet::parse_in(casts, registry)?
        .apply_async(data, mode)
        .await
}

fn failed(spec: &str, error: &impl std::fmt::Display) -> CastError {
    CastError::Failed {
        cast: spec.to_owned(),
        message: error.to_string(),
    }
}

/// Laravel's `Hash::verifyConfiguration`: PHP's bcrypt (`$2y$`) with a cost bcrypt accepts and not above `rounds`.
fn fits_the_configuration(hash: &str, rounds: u32) -> bool {
    hash.starts_with("$2y$")
        && hash
            .get(4..6)
            .and_then(|cost| cost.parse::<u32>().ok())
            .is_some_and(|cost| (4..=rounds).contains(&cost))
}

/// `$2y$10$` and 53 more characters: bcrypt, as PHP's `password_hash` and `laravel::hash::make` write it.
fn is_bcrypt_hash(text: &str) -> bool {
    let bytes = text.as_bytes();

    bytes.len() == 60
        && bytes.starts_with(b"$2")
        && matches!(bytes[2], b'a' | b'b' | b'x' | b'y')
        && bytes[3] == b'$'
        && bytes[4..6].iter().all(u8::is_ascii_digit)
        && bytes[6] == b'$'
        && bytes[7..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'/'))
}

// ---- scalars -------------------------------------------------------------------------------------------------------

/// The most places a `decimal` cast takes: no `DECIMAL` column of MySQL holds more digits. The number of places
/// comes with the cast, from stored data, so it has to be bounded.
const MAX_DECIMAL_PLACES: u8 = 65;

/// The most digits, and the largest base-10 exponent, of a value read as a decimal. These are the limits of
/// `laravel::numeric::Decimal` since `laravel-rust` 0.1.4, kept here so that every version has them.
const MAX_DECIMAL_DIGITS: usize = 1024;
const MAX_DECIMAL_EXPONENT: i32 = 1000;

fn decimal_places(spec: &str, arguments: Option<&str>) -> Result<u8, CastError> {
    // A definition may ask for a decimal without saying how many places.
    arguments.map_or(Ok(2), |places| {
        places
            .parse()
            .ok()
            .filter(|places| *places <= MAX_DECIMAL_PLACES)
            .ok_or_else(|| {
                invalid(
                    spec,
                    format!("the decimal places are a number from 0 to {MAX_DECIMAL_PLACES}"),
                )
            })
    })
}

/// The number a text starts with, as PHP's `(int)` and `(float)` read it. Empty when it starts with none.
fn leading_number(text: &str) -> &str {
    let text = text.trim_start();
    let bytes = text.as_bytes();
    let mut end = 0;
    let digits = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };

    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end += 1;
    }

    let whole = digits(end);
    end += whole;

    let mut fraction = 0;
    if bytes.get(end) == Some(&b'.') {
        fraction = digits(end + 1);
        if whole > 0 || fraction > 0 {
            end += 1 + fraction;
        }
    }

    if whole == 0 && fraction == 0 {
        return "";
    }

    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        let power = digits(exponent);
        if power > 0 {
            end = exponent + power;
        }
    }

    &text[..end]
}

/// PHP's `(float)`: the number a text starts with, or 0.
fn leading_float(text: &str) -> f64 {
    leading_number(text).parse().unwrap_or(0.0)
}

/// A whole number as JSON holds one, from `i64::MIN` to `u64::MAX`.
fn whole_number(text: &str) -> Option<Number> {
    text.parse::<i64>()
        .map(Number::from)
        .or_else(|_| text.parse::<u64>().map(Number::from))
        .ok()
}

/// A float cut to its whole part, or `None` when that does not fit.
fn truncated(float: f64) -> Option<Number> {
    // The first values past each end that a float can hold: -2^63 - 2048 and 2^64.
    const BELOW: f64 = -9_223_372_036_854_777_856.0;
    const ABOVE: f64 = 18_446_744_073_709_551_616.0;

    if !(float > BELOW && float < ABOVE) {
        return None;
    }

    Some(if float < 0.0 {
        Number::from(float as i64)
    } else {
        Number::from(float as u64)
    })
}

fn float_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => Some(leading_float(text)),
        Value::Bool(flag) => Some(f64::from(u8::from(*flag))),
        // PHP: an empty array is 0 and any other is 1.
        container => Some(f64::from(u8::from(is_filled(container)))),
    }
}

fn is_filled(value: &Value) -> bool {
    match value {
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        _ => false,
    }
}

/// PHP's `(int)`, exact: text and numbers that are already whole never pass through a float. `None` when the number
/// does not fit: PHP saturates, which would store another number.
fn integer_value(value: &Value) -> Option<Number> {
    match value {
        Value::Number(number) if number.is_f64() => number.as_f64().and_then(truncated),
        Value::Number(number) => number
            .as_i64()
            .map(Number::from)
            .or_else(|| number.as_u64().map(Number::from)),
        Value::String(text) => match leading_number(text) {
            "" => Some(Number::from(0)),
            number if number.contains(['.', 'e', 'E']) => number.parse().ok().and_then(truncated),
            number => whole_number(number),
        },
        Value::Bool(flag) => Some(Number::from(u8::from(*flag))),
        container => Some(Number::from(u8::from(is_filled(container)))),
    }
}

fn to_integer(spec: &str, value: &Value) -> Result<Value, CastError> {
    integer_value(value)
        .map(Value::Number)
        .ok_or_else(|| invalid(spec, "the number does not fit in an integer"))
}

fn to_float(spec: &str, value: &Value) -> Result<Value, CastError> {
    // PHP converts an array to an integer (0 or 1) but refuses to make it a float.
    if matches!(value, Value::Array(_) | Value::Object(_)) {
        return Err(invalid(spec, "an array is not a number"));
    }

    let float = float_value(value).ok_or_else(|| invalid(spec, "not a number"))?;

    Number::from_f64(float)
        .map(Value::Number)
        .ok_or_else(|| invalid(spec, "a JSON number cannot be infinite or NaN"))
}

fn to_text(spec: &str, value: &Value) -> Result<Value, CastError> {
    match value {
        Value::String(_) => Ok(value.clone()),
        Value::Bool(true) => Ok(Value::String("1".into())),
        Value::Bool(false) => Ok(Value::String(String::new())),
        Value::Number(number) => Ok(Value::String(match number.as_f64() {
            // PHP prints `10.0` as `10`.
            Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < 1e15 => {
                format!("{float:.0}")
            }
            _ => number.to_string(),
        })),
        _ => Err(invalid(spec, "an array is not text")),
    }
}

/// Eloquent's boolean cast takes any text as true; this one reads `1`, `true`, `on` and `yes`, as a form sends them.
fn to_bool(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::String(text) => matches!(
            text.trim().to_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        ),
        Value::Number(number) => number.as_f64().is_some_and(|float| float != 0.0),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        Value::Null => false,
    }
}

/// `filter_var($v, FILTER_VALIDATE_BOOLEAN)`: `1`, `true`, `on` and `yes` (any case); anything else, a number or an
/// array included, is false.
fn filter_bool(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::String(text) => matches!(
            text.trim().to_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        ),
        Value::Number(number) => number.as_f64() == Some(1.0),
        _ => false,
    }
}

fn to_decimal(spec: &str, value: &Value, places: u8) -> Result<Value, CastError> {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => if *flag { "1" } else { "" }.to_owned(),
        _ => return Err(invalid(spec, "only a number or numeric text is a decimal")),
    };
    let decimal =
        bounded_decimal(&text).ok_or_else(|| invalid(spec, format!("`{text}` is not a number")))?;

    Ok(Value::String(round_half_up(&decimal, places)))
}

/// An optional sign, digits with at most one point and an optional exponent, within the limits above. Checked before
/// the number is built: `1e1000000000` is a short text and a very long number.
fn bounded_decimal(text: &str) -> Option<BigDecimal> {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());

    if let Some(exponent) = exponent {
        let power = exponent.parse::<i32>().ok()?;
        if !(-MAX_DECIMAL_EXPONENT..=MAX_DECIMAL_EXPONENT).contains(&power) {
            return None;
        }
    }

    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let length = whole.len() + fraction.len();

    if length == 0 || length > MAX_DECIMAL_DIGITS || !digits(whole) || !digits(fraction) {
        return None;
    }

    text.parse().ok()
}

/// `1.005` to two places is `1.01`: the cast of Laravel rounds half away from zero. The text is always plain, with
/// exactly the places asked for.
fn round_half_up(decimal: &BigDecimal, places: u8) -> String {
    // The number in units of the last place: 1.01 to two places is 101.
    let (units, _) = decimal
        .with_scale_round(i64::from(places), RoundingMode::HalfUp)
        .as_bigint_and_exponent();
    let units = units.to_string();
    let (sign, magnitude) = units
        .strip_prefix('-')
        .map_or(("", units.as_str()), |magnitude| ("-", magnitude));
    let places = usize::from(places);

    if places == 0 {
        return format!("{sign}{magnitude}");
    }

    let digits = format!("{magnitude:0>width$}", width = places + 1);
    let (whole, fraction) = digits.split_at(digits.len() - places);

    format!("{sign}{whole}.{fraction}")
}

// ---- JSON ----------------------------------------------------------------------------------------------------------

/// How many arrays and objects inside one another `serde_json` reads. PHP's `json_decode` reads 512.
const MAX_JSON_DEPTH: usize = 127;

/// Whether the brackets of a text, outside its strings, nest deeper than `limit`.
fn nests_deeper_than(text: &str, limit: usize) -> bool {
    let (mut depth, mut in_string, mut escaped) = (0_usize, false, false);

    text.bytes().any(|byte| {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_string => escaped = true,
            b'"' => in_string = !in_string,
            b'[' | b'{' if !in_string => depth += 1,
            b']' | b'}' if !in_string => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth > limit
    })
}

fn from_json(
    spec: &str,
    value: &Value,
    empty: Empty,
    collection: bool,
) -> Result<Value, CastError> {
    // Eloquent reads `json_decode((string) $value)`: a number or a boolean is decoded from its own text.
    let decoded = match value {
        Value::Array(_) | Value::Object(_) if empty == Empty::Object => {
            return Err(invalid(spec, "an array is not JSON text"));
        }
        Value::Array(_) | Value::Object(_) => return Ok(value.clone()),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(decoded) => decoded,
            // JSON too deep to be read is not nothing: reading it as `[]` would let a rewrite erase it.
            Err(_) if nests_deeper_than(text, MAX_JSON_DEPTH) => {
                return Err(invalid(
                    spec,
                    format!("JSON nested deeper than {MAX_JSON_DEPTH} levels"),
                ));
            }
            // What is not JSON is read as nothing, as `json_decode` does.
            Err(_) => Value::Null,
        },
        Value::Bool(false) => Value::Null,
        scalar => match scalar {
            Value::Bool(true) => Value::from(1),
            other => other.clone(),
        },
    };

    Ok(match (decoded, empty) {
        (Value::Null, Empty::List) => Value::Array(Vec::new()),
        (Value::Null, Empty::Object) => Value::Object(Map::new()),
        // A collection of one thing is a list of it.
        (scalar @ (Value::Bool(_) | Value::Number(_) | Value::String(_)), _) if collection => {
            Value::Array(vec![scalar])
        }
        (decoded, _) => decoded,
    })
}

/// `json_encode`, as Laravel calls it: slashes escaped, and non-ASCII as `\uXXXX` unless the cast is `json:unicode`.
fn to_json(value: &Value, unicode: bool) -> String {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "null".into());
    let mut out = String::with_capacity(text.len());

    for character in text.chars() {
        match character {
            '/' => out.push_str("\\/"),
            character if character.is_ascii() || unicode => out.push(character),
            character => {
                let mut units = [0u16; 2];
                for unit in character.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }

    out
}

// ---- dates ---------------------------------------------------------------------------------------------------------

/// `DateCast`, `DateTimeCast`, with or without a namespace.
fn class_kind(name: &str) -> Option<Kind> {
    match name.rsplit(['\\', '/']).next()? {
        "DateCast" => Some(Kind::Date),
        "DateTimeCast" => Some(Kind::DateTime),
        _ => None,
    }
}

/// PHP's `parseBoolean`.
fn parse_flag(text: &str) -> bool {
    matches!(
        text.trim().to_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// An empty pattern, or `false`, asks for the configured one.
fn pattern_argument(spec: &str, text: Option<&str>) -> Result<Option<Arc<Pattern>>, CastError> {
    text.filter(|text| !matches!(*text, "" | "false"))
        .map(|text| {
            Pattern::compile(text)
                .map(Arc::new)
                .map_err(|error| invalid(spec, error.to_string()))
        })
        .transpose()
}

fn date_spec(spec: &str, kind: Kind, arguments: Option<&str>) -> Result<DateSpec, CastError> {
    let mut parts = arguments.unwrap_or_default().split(',');
    let parse_set = parts.next().is_some_and(parse_flag);
    let get = pattern_argument(spec, parts.next())?;
    let set = pattern_argument(spec, parts.next())?;

    Ok(DateSpec {
        kind,
        parse_set,
        get,
        set,
    })
}

impl DateSpec {
    /// The cast's own pattern, compiled when it was read, or the configured one.
    fn pattern(&self, own: Option<&Arc<Pattern>>) -> Arc<Pattern> {
        own.map_or_else(|| config::pattern(self.kind), Arc::clone)
    }

    fn read(&self, value: &Value, origin: &Pattern) -> Option<DateTime> {
        match value {
            Value::Number(number) => number
                .as_i64()
                .or_else(|| number.as_f64().map(|float| float as i64))
                .and_then(from_timestamp),
            Value::String(text) if text.is_empty() => None,
            Value::String(text) => {
                if text.bytes().all(|byte| byte.is_ascii_digit()) {
                    match text.len() {
                        10 => return text.parse().ok().and_then(from_timestamp),
                        13 => {
                            return text
                                .parse::<i64>()
                                .ok()
                                .and_then(|ms| from_timestamp(ms / 1000));
                        }
                        _ => {}
                    }
                }

                origin
                    .parse(text)
                    .or_else(|| origin.parse_typed(text))
                    .or_else(|| free_text(text))
            }
            _ => None,
        }
    }

    fn get(&self, spec: &str, value: &Value) -> Result<Value, CastError> {
        refuse_containers(spec, value)?;

        let Some(date) = self.read(value, config::storage(self.kind)) else {
            return Ok(Value::Null);
        };

        Ok(Value::String(
            self.pattern(self.get.as_ref()).format(&self.keep(date)),
        ))
    }

    fn set(&self, spec: &str, value: &Value) -> Result<Value, CastError> {
        if matches!(value, Value::Null) || value.as_str() == Some("") {
            return Ok(Value::Null);
        }

        refuse_containers(spec, value)?;

        if !self.parse_set {
            // Like PHP: only a date object is written in the storage format; text stays as it came.
            return Ok(value.clone());
        }

        Ok(match self.read(value, &self.pattern(self.set.as_ref())) {
            Some(date) => Value::String(config::storage(self.kind).format(&self.keep(date))),
            None => Value::Null,
        })
    }

    /// A `DateCast` keeps the day and drops the time.
    fn keep(&self, date: DateTime) -> DateTime {
        match self.kind {
            Kind::Date => date.date().at(0, 0, 0, 0),
            Kind::DateTime => date,
        }
    }
}

fn refuse_containers(spec: &str, value: &Value) -> Result<(), CastError> {
    match value {
        Value::Array(_) | Value::Object(_) => Err(invalid(spec, "an array is not a date")),
        _ => Ok(()),
    }
}

fn from_timestamp(seconds: i64) -> Option<DateTime> {
    let moment = laravel::time::Timestamp::from_second(seconds).ok()?;

    Some(moment.in_tz("UTC").ok()?.datetime())
}

/// The shapes `Carbon::parse` reads that a date column is likely to hold: `2026-01-31`, `2026/01/31`,
/// `2026-01-31 10:00[:00[.5]]` and the ISO form with `T`, with or without a zone (the wall time as written is kept).
fn free_text(text: &str) -> Option<DateTime> {
    let text = text.trim().replace('/', "-");
    let text = strip_zone(&text);

    // A date-time first: read as a `Date`, jiff would drop the time.
    if let Ok(date_time) = text.parse::<DateTime>() {
        return Some(date_time);
    }

    text.parse::<Date>().ok().map(|date| date.at(0, 0, 0, 0))
}

fn strip_zone(text: &str) -> &str {
    if let Some(stripped) = text.strip_suffix(['Z', 'z']) {
        return stripped;
    }

    // `+02:00`, `-0600` or `+02`, after a time.
    let Some(time_at) = text.find(['T', ' ']) else {
        return text;
    };

    match text[time_at..].rfind(['+', '-']) {
        Some(sign) if is_offset(&text[time_at + sign + 1..]) => &text[..time_at + sign],
        _ => text,
    }
}

/// `HH`, `HHMM` or `HH:MM`, without the sign. Anything else is not a zone, and the text is not a date.
fn is_offset(text: &str) -> bool {
    let (hours, minutes) = match text.len() {
        2 => (Some(text), Some("00")),
        4 => (text.get(..2), text.get(2..)),
        5 if text.get(2..3) == Some(":") => (text.get(..2), text.get(3..)),
        _ => return false,
    };
    let at_most = |part: Option<&str>, limit: u8| {
        part.filter(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|part| part.parse::<u8>().ok())
            .is_some_and(|number| number <= limit)
    };

    at_most(hours, 23) && at_most(minutes, 59)
}
