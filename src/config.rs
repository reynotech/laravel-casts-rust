//! Process-wide cast settings. `Decode`, `Serialize` and `Deserialize` receive no application
//! context, so the patterns live here; call [`configure`] once while the application boots.

use crate::Result;
use crate::kind::Kind;
use crate::pattern::Pattern;
use php_dates::{DateConfig, Purpose, formats};
use std::sync::RwLock;

static CONFIG: RwLock<Option<DateConfig>> = RwLock::new(None);

/// Replace the settings. Patterns are validated first, so a bad one fails at boot, not on a row.
///
/// # Errors
/// Returns [`php_dates::Error`] for a pattern that is empty or uses an unsupported token.
pub fn configure(config: DateConfig) -> Result<()> {
    for kind in [Kind::Date, Kind::DateTime] {
        Pattern::compile(&resolve(&config, kind)?)?;
    }
    *CONFIG
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(config);
    Ok(())
}

/// `dates.value.<kind>`, then `dates.<kind>`, then the legacy `app.date_format*`, then the cast's
/// own historical pattern.
fn resolve(config: &DateConfig, kind: Kind) -> Result<String> {
    let (kind, fallback) = match kind {
        Kind::Date => (php_dates::Kind::Date, "d/m/y"),
        Kind::DateTime => (php_dates::Kind::DateTime, "d/m/y h:i A"),
    };
    formats::format(config, kind, Purpose::Value, Some(fallback))
}

/// The pattern in effect for a kind. A bad pattern cannot be here: [`configure`] rejects it.
pub(crate) fn pattern(kind: Kind) -> String {
    let guard = CONFIG
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    resolve(&guard.clone().unwrap_or_default(), kind)
        .unwrap_or_else(|error| panic!("laravel-casts: {error}"))
}
