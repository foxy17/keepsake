//! Text comparison for names, phones and emails, in Rust and (through two SQL functions) in
//! queries. SQLite's own `lower` and `LIKE` only know ASCII letters.

use pf_core::phone::{is_phone_text, phone_digits};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;

/// Lower case, with runs of white space made one space and trimmed off the ends.
pub(crate) fn fold(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The digits to look for when a search could be a phone number; `None` for any other text, so
/// "Table 5" does not match every phone with a 5.
pub(crate) fn phone_search(s: &str) -> Option<String> {
    Some(phone_digits(s)).filter(|d| is_phone_text(s) && !d.is_empty())
}

/// Adds [`fold`] and [`phone_digits`] to SQL as `fold(x)` and `digits(x)`; NULL stays NULL.
pub(crate) fn register(conn: &Connection) -> rusqlite::Result<()> {
    add(conn, "fold", fold)?;
    add(conn, "digits", phone_digits)
}

fn add(conn: &Connection, name: &str, apply: fn(&str) -> String) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    conn.create_scalar_function(name, 1, flags, move |ctx| {
        Ok(ctx.get::<Option<String>>(0)?.as_deref().map(apply))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_case_and_spacing_in_any_script() {
        assert_eq!(fold("  JOSÉ   García "), "josé garcía");
        assert_eq!(fold("आशा"), "आशा");
    }

    #[test]
    fn only_phone_like_text_searches_phones() {
        assert_eq!(phone_search("+91 987-65").as_deref(), Some("9198765"));
        assert_eq!(phone_search("Table 5"), None);
        assert_eq!(phone_search("+"), None);
    }
}
