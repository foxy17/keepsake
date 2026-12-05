//! URL slugs for event names.

/// Lowercase ASCII letters and digits joined by single hyphens; apostrophes are dropped
/// ("Rohan's" -> "rohans"). A name with nothing usable becomes "event".
pub fn slugify(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut gap = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c.to_ascii_lowercase());
        } else if !matches!(c, '\'' | '\u{2019}') {
            gap = true;
        }
    }
    if out.is_empty() {
        "event".to_owned()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(
            slugify("Asha & Rohan's Engagement!"),
            "asha-rohans-engagement"
        );
        assert_eq!(slugify("  Sangeet   Night 2026 "), "sangeet-night-2026");
        assert_eq!(slugify("शादी"), "event");
    }

    #[test]
    fn more_slugs() {
        assert_eq!(slugify(""), "event");
        assert_eq!(slugify("---"), "event");
        assert_eq!(slugify("Mehndi\u{2019}s_Day--2"), "mehndis-day-2");
    }
}
