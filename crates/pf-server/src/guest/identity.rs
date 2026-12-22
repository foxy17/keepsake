//! Who a new guest says they are. Every way in (the album link, a person or family link, a
//! folder link) checks the entry form here and creates its guest here, so all of them ask for
//! what the event's [`EntryFields`] say.

use axum::http::StatusCode;
use pf_core::api::{EnterRequest, EntryFields, FieldRule, LogKind};
use pf_store::{Contact, EventRow, GuestRow, NewGuest};

use super::{invalid, log, log_entry};
use crate::client::ClientInfo;
use crate::error::{ApiError, ApiResult, db, now};
use crate::state::AppState;

const NAME_MAX_CHARS: usize = 80;
const CONTACT_MAX_CHARS: usize = 120;
/// The shortest phone number accepted, in digits.
const PHONE_MIN_DIGITS: usize = 6;

/// A checked entry form. Nothing here is verified to be true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) name: String,
    contact: Contact,
}

impl Identity {
    /// Trims the form and applies the event's rules. 422 `name_required`, `phone_required` or
    /// `email_required` for a missing field, `invalid` for one that is too long or malformed.
    pub(super) fn check(req: &EnterRequest, fields: EntryFields) -> ApiResult<Self> {
        let name = req.name.trim();
        if name.is_empty() {
            return Err(missing("name_required", "Please enter your name."));
        }
        if name.chars().count() > NAME_MAX_CHARS {
            return Err(invalid("That name is too long."));
        }
        let phone = apply(fields.phone, req.phone.as_deref())
            .map_err(|_| missing("phone_required", "Please enter your phone number."))?;
        if phone.is_some_and(|p| !is_phone(p)) {
            return Err(invalid("Please enter a valid phone number."));
        }
        let email = apply(fields.email, req.email.as_deref())
            .map_err(|_| missing("email_required", "Please enter your email address."))?;
        if email.is_some_and(|e| !is_email(e)) {
            return Err(invalid("Please enter a valid email address."));
        }
        Ok(Self {
            name: name.to_string(),
            contact: Contact {
                phone: phone.map(str::to_string),
                email: email.map(str::to_string),
            },
        })
    }
}

/// A required field was left empty.
struct Missing;

/// The trimmed value the rule lets through: a hidden field is dropped, an empty one is `None`.
fn apply(rule: FieldRule, value: Option<&str>) -> Result<Option<&str>, Missing> {
    let value = value.map(str::trim).filter(|v| !v.is_empty());
    match rule {
        FieldRule::Hidden => Ok(None),
        FieldRule::Optional => Ok(value),
        FieldRule::Required => value.map(Some).ok_or(Missing),
    }
}

fn missing(code: &'static str, message: &'static str) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
}

/// Digits (in any script) and the usual separators.
fn is_phone(s: &str) -> bool {
    s.chars().count() <= CONTACT_MAX_CHARS
        && s.chars()
            .all(|c| c.is_numeric() || c.is_whitespace() || "+-().".contains(c))
        && s.chars().filter(|c| c.is_numeric()).count() >= PHONE_MIN_DIGITS
}

/// `something@something` without white space: enough to catch a slip of the thumb.
fn is_email(s: &str) -> bool {
    s.chars().count() <= CONTACT_MAX_CHARS
        && !s.contains(char::is_whitespace)
        && s.split_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty() && !host.contains('@'))
}

/// The session and the way in of a guest about to be created.
pub(super) struct Admission {
    pub(super) token_hash: [u8; 32],
    /// The person or family link the guest came in through.
    pub(super) link_id: Option<i64>,
    /// The `detail` of the access-log entry.
    pub(super) detail: serde_json::Value,
}

/// Creates the guest and writes their `enter` row in the access log.
pub(super) async fn admit(
    state: &AppState,
    client: &ClientInfo,
    event: &EventRow,
    identity: Identity,
    admission: Admission,
) -> ApiResult<GuestRow> {
    let new_guest = NewGuest {
        event_id: event.id,
        name: identity.name,
        contact: identity.contact,
        token_hash: admission.token_hash,
        password_version: event.password_version,
        ip: Some(client.ip.clone()),
        country: client.country.clone(),
        user_agent: (!client.user_agent.is_empty()).then(|| client.user_agent.clone()),
        now: now(),
        link_id: admission.link_id,
    };
    let guest = db(state, move |s| s.create_guest(new_guest)).await?;
    let entry = log_entry(
        event.id,
        Some(guest.id),
        LogKind::Enter,
        admission.detail,
        client,
    );
    log(state, entry).await;
    Ok(guest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(name: &str, phone: &str, email: &str) -> EnterRequest {
        EnterRequest {
            name: name.into(),
            phone: Some(phone.into()),
            email: Some(email.into()),
            password: String::new(),
            link: None,
        }
    }

    fn rules(phone: FieldRule, email: FieldRule) -> EntryFields {
        EntryFields { phone, email }
    }

    fn code(req: &EnterRequest, fields: EntryFields) -> String {
        Identity::check(req, fields).unwrap_err().code().to_string()
    }

    #[test]
    fn a_required_field_must_be_filled_in() {
        use FieldRule::{Hidden, Optional, Required};
        assert_eq!(
            code(&form(" ", "", ""), rules(Hidden, Hidden)),
            "name_required"
        );
        assert_eq!(
            code(&form("Asha", " ", ""), rules(Required, Hidden)),
            "phone_required"
        );
        assert_eq!(
            code(&form("Asha", "", " "), rules(Optional, Required)),
            "email_required"
        );
        let blank = Identity::check(&form(" Asha ", " ", ""), rules(Optional, Optional)).unwrap();
        assert_eq!(blank.name, "Asha");
        assert_eq!(blank.contact, Contact::default());
    }

    #[test]
    fn a_hidden_field_is_neither_checked_nor_kept() {
        let id = Identity::check(&form("Asha", "junk", "junk"), EntryFields::default()).unwrap();
        assert_eq!(id.contact, Contact::default());
    }

    #[test]
    fn malformed_fields_are_refused() {
        let both = rules(FieldRule::Optional, FieldRule::Optional);
        for phone in ["12345", "call me", "asha@example.com", &"1".repeat(121)] {
            assert_eq!(code(&form("Asha", phone, ""), both), "invalid", "{phone}");
        }
        for email in ["asha", "@example.com", "asha@", "a b@example.com", "a@b@c"] {
            assert_eq!(code(&form("Asha", "", email), both), "invalid", "{email}");
        }
        assert_eq!(code(&form(&"x".repeat(81), "", ""), both), "invalid");
        for phone in ["+91 (98765) 432-10", "९८७६५४३२१०"] {
            let id = Identity::check(&form("Asha", phone, " a@b.in "), both).unwrap();
            assert_eq!(id.contact.phone.as_deref(), Some(phone));
            assert_eq!(id.contact.email.as_deref(), Some("a@b.in"));
        }
    }
}
