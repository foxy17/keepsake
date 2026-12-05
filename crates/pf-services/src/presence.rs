//! Live guests: who sent a heartbeat recently.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use pf_core::api::LiveGuest;
use pf_core::config::LIVE_WINDOW_SECS;
use pf_core::types::{EventId, GuestId};

const LIVE_WINDOW: Duration = Duration::from_secs(LIVE_WINDOW_SECS);

/// Guests seen in the last [`LIVE_WINDOW_SECS`] seconds, keyed by guest id.
pub struct Presence {
    guests: Mutex<HashMap<GuestId, (LiveGuest, Instant)>>,
}

impl Presence {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            guests: Mutex::new(HashMap::new()),
        })
    }

    /// Records a heartbeat, replacing what was known about `guest.guest_id`.
    pub fn beat(&self, guest: LiveGuest, now: Instant) {
        self.guests.lock().insert(guest.guest_id, (guest, now));
    }

    /// Guests seen within the live window, most recent first. Drops everyone else.
    pub fn active(&self, now: Instant) -> Vec<LiveGuest> {
        let mut guests = self.guests.lock();
        guests.retain(|_, (_, seen)| now.saturating_duration_since(*seen) <= LIVE_WINDOW);
        let mut live: Vec<(LiveGuest, Instant)> = guests.values().cloned().collect();
        drop(guests);
        live.sort_by(|(a, ta), (b, tb)| tb.cmp(ta).then(a.guest_id.cmp(&b.guest_id)));
        live.into_iter().map(|(g, _)| g).collect()
    }

    pub fn remove(&self, guest_id: GuestId) {
        self.guests.lock().remove(&guest_id);
    }

    pub fn remove_event(&self, event_id: EventId) {
        self.guests
            .lock()
            .retain(|_, (g, _)| g.event_id != event_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_core::api::GuestPage;

    fn guest(guest_id: i64, event_id: i64, page: GuestPage) -> LiveGuest {
        LiveGuest {
            guest_id,
            event_id,
            event_name: format!("Event {event_id}"),
            name: format!("Guest {guest_id}"),
            device: "iPhone · Safari".into(),
            country: None,
            page,
            last_seen: 1_700_000_000,
        }
    }

    #[test]
    fn active_within_45_s_only() {
        let p = Presence::new();
        let t0 = Instant::now();
        p.beat(guest(1, 1, GuestPage::Landing), t0);
        assert_eq!(p.active(t0 + Duration::from_secs(44)).len(), 1);
        assert!(p.active(t0 + Duration::from_secs(46)).is_empty());
    }

    #[test]
    fn active_is_most_recent_first() {
        let p = Presence::new();
        let t0 = Instant::now();
        p.beat(guest(1, 1, GuestPage::Landing), t0);
        p.beat(guest(2, 1, GuestPage::Landing), t0 + Duration::from_secs(2));
        p.beat(guest(3, 1, GuestPage::Landing), t0 + Duration::from_secs(1));
        let ids: Vec<i64> = p
            .active(t0 + Duration::from_secs(3))
            .iter()
            .map(|g| g.guest_id)
            .collect();
        assert_eq!(ids, vec![2, 3, 1]);
    }

    #[test]
    fn beat_updates_page() {
        let p = Presence::new();
        let t0 = Instant::now();
        p.beat(guest(1, 1, GuestPage::Landing), t0);
        p.beat(guest(1, 1, GuestPage::Mine), t0 + Duration::from_secs(30));
        let active = p.active(t0 + Duration::from_secs(60));
        assert_eq!(active.len(), 1, "second beat refreshes last seen");
        assert_eq!(active[0].page, GuestPage::Mine);
    }

    #[test]
    fn remove_drops_one_guest() {
        let p = Presence::new();
        let t0 = Instant::now();
        p.beat(guest(1, 1, GuestPage::Landing), t0);
        p.beat(guest(2, 1, GuestPage::Landing), t0);
        p.remove(1);
        let active = p.active(t0);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].guest_id, 2);
    }

    #[test]
    fn remove_event_drops_its_guests() {
        let p = Presence::new();
        let t0 = Instant::now();
        p.beat(guest(1, 1, GuestPage::Landing), t0);
        p.beat(guest(2, 1, GuestPage::All), t0);
        p.beat(guest(3, 2, GuestPage::Viewer), t0);
        p.remove_event(1);
        let active = p.active(t0);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].guest_id, 3);
    }
}
