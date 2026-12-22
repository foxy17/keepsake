//! What a phone number may be written with. The entry form accepts and the access log searches
//! by the same rule; the guest page repeats it in `web/guest/src/lib/entryForm.ts`.

/// Digits (in any script), white space and the usual separators.
pub fn is_phone_text(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_numeric() || c.is_whitespace() || "+-().".contains(c))
}

/// Only the digits, so `+91 98765-43210` equals `919876543210`.
pub fn phone_digits(s: &str) -> String {
    s.chars().filter(|c| c.is_numeric()).collect()
}
