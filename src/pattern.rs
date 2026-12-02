//! `php_dates::PhpDatePattern` over jiff's civil types, which laravel-rust columns decode into.

use crate::Result;
use laravel::time::civil::DateTime;
use php_dates::PhpDatePattern;

pub(crate) struct Pattern(PhpDatePattern);

impl Pattern {
    /// A letter that is not a PHP token is an error, not a literal: it is almost always a typo.
    pub(crate) fn compile(pattern: &str) -> Result<Self> {
        PhpDatePattern::compile_strict(pattern).map(Self)
    }

    pub(crate) fn format(&self, date: &DateTime) -> String {
        self.0.format(*date)
    }

    pub(crate) fn parse(&self, text: &str) -> Option<DateTime> {
        self.0.parse(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_prints_names_and_numbers() {
        let pattern = Pattern::compile("M - Y").unwrap();
        let date = pattern.parse("Feb - 2026").unwrap();
        assert_eq!(date.to_string(), "2026-02-01T00:00:00");
        assert_eq!(pattern.format(&date), "Feb - 2026");
        assert!(pattern.parse("31/02/2026").is_none());
        assert!(Pattern::compile("Y-m-d q").is_err());
    }
}
