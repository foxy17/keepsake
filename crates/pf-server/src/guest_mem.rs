//! Per-guest state that lives only in process memory: the selfie embedding, the family members'
//! embeddings, the set of photos the guest may open through their matches and the set their
//! person or family link grants. Nothing here is ever written to disk; a restart forgets it all.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use pf_core::config::FAMILY_MEMBERS_MAX;
use pf_core::types::{GuestId, PhotoId};

/// What a link's photo set was computed from. When any of it changes (an owner correction, a
/// regroup that wrote people, a sharing change, the background-face slider), the set must be
/// computed again before it grants anything.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkStamp {
    pub link_id: i64,
    pub people_rev: i64,
    /// `pf_indexer::people_generation`: regroups do not move `people_rev`. It starts at 0 on
    /// boot, which is safe because link sets, like it, live only in memory.
    pub people_generation: u64,
    pub exclusion_rev: i64,
    pub bg_face_ratio: f32,
}

struct LinkSet {
    ids: Arc<HashSet<PhotoId>>,
    /// `None`: not known to be current; checked again before it grants anything.
    stamp: Option<LinkStamp>,
}

#[derive(PartialEq)]
pub(crate) struct AlbumStamp {
    pub people_rev: i64,
    pub generation: u64,
    pub exclusion_rev: i64,
    pub threshold: f32,
    pub bg_face_ratio: f32,
}

pub(crate) struct FamilyAlbum {
    pub stamp: AlbumStamp,
    pub photos: Vec<PhotoId>,
    pub allowed: HashSet<PhotoId>,
}

#[derive(Default)]
struct Entry {
    last_seen: Option<Instant>,
    downloads: Arc<()>,
    selfie: Option<Arc<Vec<f32>>>,
    album: Option<Arc<FamilyAlbum>>,
    allowed: Option<Arc<HashSet<PhotoId>>>,
    /// The family members' matches, kept apart from the guest's own so that turning "Guests can
    /// add a family member" off closes them at once.
    family_allowed: Option<Arc<HashSet<PhotoId>>>,
    /// Family members' embeddings, in the order they were added.
    family: Vec<Arc<Vec<f32>>>,
    link_allowed: Option<LinkSet>,
}

/// Selfie and family embeddings and allowed-photo sets, keyed by guest.
#[derive(Default)]
pub struct GuestMemory {
    guests: Mutex<HashMap<GuestId, Entry>>,
}

impl GuestMemory {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<GuestId, Entry>> {
        self.guests.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn touch(&self, guest: GuestId, now: Instant) {
        if let Some(entry) = self.lock().get_mut(&guest) {
            entry.last_seen = Some(now);
        }
    }

    // Each producer holds one clone. Explicit revocation still removes the entry immediately.
    pub(crate) fn hold_for_zip(&self, guest: GuestId) -> Option<Arc<()>> {
        self.lock().get(&guest).map(|entry| entry.downloads.clone())
    }

    pub(crate) fn expire(&self, now: Instant) {
        self.lock().retain(|_, entry| {
            Arc::strong_count(&entry.downloads) > 1
                || now.saturating_duration_since(*entry.last_seen.get_or_insert(now))
                    < Duration::from_secs(3600)
        });
    }

    /// Replaces the guest's selfie embedding.
    pub fn set_selfie(&self, g: GuestId, embedding: Vec<f32>) {
        let mut guests = self.lock();
        let entry = guests.entry(g).or_default();
        entry.selfie = Some(Arc::new(embedding));
        entry.album = None;
    }

    pub(crate) fn album(&self, g: GuestId) -> Option<Arc<FamilyAlbum>> {
        self.lock().get(&g)?.album.clone()
    }

    pub(crate) fn remember_album(
        &self,
        g: GuestId,
        selfie: &Arc<Vec<f32>>,
        album: Arc<FamilyAlbum>,
    ) -> bool {
        let mut guests = self.lock();
        if let Some(entry) = guests.get_mut(&g)
            && entry
                .selfie
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, selfie))
        {
            entry.album = Some(album);
            return true;
        }
        false
    }

    pub fn selfie(&self, g: GuestId) -> Option<Arc<Vec<f32>>> {
        self.lock().get(&g).and_then(|e| e.selfie.clone())
    }

    /// Replaces the set of photos the guest may open through their own selfie (used when "All
    /// photos" is off). The family members' set is left as it is.
    pub fn set_allowed(&self, g: GuestId, ids: HashSet<PhotoId>) {
        self.lock().entry(g).or_default().allowed = Some(Arc::new(ids));
    }

    /// Replaces both sets: the guest's own matches and their family members' matches.
    pub fn set_allowed_with_family(
        &self,
        g: GuestId,
        own: HashSet<PhotoId>,
        family: HashSet<PhotoId>,
    ) {
        let mut guests = self.lock();
        let e = guests.entry(g).or_default();
        e.allowed = Some(Arc::new(own));
        e.family_allowed = Some(Arc::new(family));
    }

    /// The photo is in the guest's own matches. False when the guest has no allowed set yet.
    pub fn allowed(&self, g: GuestId, photo: PhotoId) -> bool {
        self.lock()
            .get(&g)
            .and_then(|e| e.allowed.as_ref())
            .is_some_and(|ids| ids.contains(&photo))
    }

    /// The photo is in the matches of a family member the guest added.
    pub fn family_allowed(&self, g: GuestId, photo: PhotoId) -> bool {
        self.lock()
            .get(&g)
            .and_then(|e| e.family_allowed.as_ref())
            .is_some_and(|ids| ids.contains(&photo))
    }

    /// Adds a family member's embedding and returns how many members the guest now has.
    /// `Err(())` when [`FAMILY_MEMBERS_MAX`] are held.
    #[allow(clippy::result_unit_err)]
    pub fn add_family(&self, g: GuestId, embedding: Vec<f32>) -> Result<usize, ()> {
        let mut guests = self.lock();
        let family = &mut guests.entry(g).or_default().family;
        if family.len() >= FAMILY_MEMBERS_MAX {
            return Err(());
        }
        family.push(Arc::new(embedding));
        Ok(family.len())
    }

    /// The family members' embeddings, in the order they were added.
    pub fn family(&self, g: GuestId) -> Vec<Arc<Vec<f32>>> {
        self.lock()
            .get(&g)
            .map(|e| e.family.clone())
            .unwrap_or_default()
    }

    /// Forgets every family member of the guest.
    pub fn clear_family(&self, g: GuestId) {
        if let Some(e) = self.lock().get_mut(&g) {
            e.family.clear();
        }
    }

    /// The photos the guest's link grants (replaced whenever the link's list is read), with no
    /// stamp: it is computed again before it grants anything.
    pub fn set_link_allowed(&self, g: GuestId, ids: HashSet<PhotoId>) {
        self.put_link_set(g, ids, None);
    }

    /// [`Self::set_link_allowed`] for a set computed at `stamp`.
    pub fn set_link_allowed_at(&self, g: GuestId, ids: HashSet<PhotoId>, stamp: LinkStamp) {
        self.put_link_set(g, ids, Some(stamp));
    }

    fn put_link_set(&self, g: GuestId, ids: HashSet<PhotoId>, stamp: Option<LinkStamp>) {
        self.lock().entry(g).or_default().link_allowed = Some(LinkSet {
            ids: Arc::new(ids),
            stamp,
        });
    }

    /// Read membership and its stamp together when another tab may be switching links.
    pub(crate) fn link_snapshot(
        &self,
        guest: GuestId,
    ) -> Option<(Arc<HashSet<PhotoId>>, Option<LinkStamp>)> {
        self.lock()
            .get(&guest)?
            .link_allowed
            .as_ref()
            .map(|set| (set.ids.clone(), set.stamp))
    }

    /// False when the guest has no link set (none read since entering or since a restart).
    /// The set may be out of date: see [`Self::link_stamp`].
    pub fn link_allowed(&self, g: GuestId, photo: PhotoId) -> bool {
        self.lock()
            .get(&g)
            .and_then(|e| e.link_allowed.as_ref())
            .is_some_and(|set| set.ids.contains(&photo))
    }

    /// What the guest's link set was computed from; `None` when unknown or there is no set.
    pub fn link_stamp(&self, g: GuestId) -> Option<LinkStamp> {
        self.lock()
            .get(&g)
            .and_then(|e| e.link_allowed.as_ref())
            .and_then(|set| set.stamp)
    }

    /// Drops the photos the guest's link granted (the link is no longer live).
    pub fn clear_link_allowed(&self, g: GuestId) {
        if let Some(e) = self.lock().get_mut(&g) {
            e.link_allowed = None;
        }
    }

    /// Drops everything held for the guest (revoked session).
    pub fn forget(&self, g: GuestId) {
        self.lock().remove(&g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_delay_expiry_but_not_revocation() {
        let mem = GuestMemory::default();
        let now = Instant::now();
        mem.set_allowed_with_family(1, HashSet::from([10]), HashSet::from([11]));
        mem.touch(1, now);
        let first = mem.hold_for_zip(1);
        let second = mem.hold_for_zip(1);
        drop(first);
        mem.expire(now + Duration::from_secs(7200));
        assert!(mem.allowed(1, 10) && mem.family_allowed(1, 11));
        drop(second);
        mem.expire(now + Duration::from_secs(7201));
        assert!(!mem.allowed(1, 10) && !mem.family_allowed(1, 11));
        mem.set_allowed(1, HashSet::from([10]));
        let _active = mem.hold_for_zip(1);
        mem.forget(1);
        assert!(!mem.allowed(1, 10));
    }

    #[test]
    fn idle_sessions_release_embeddings_and_photo_sets() {
        let mem = GuestMemory::default();
        let now = Instant::now();
        mem.set_selfie(1, vec![1.0]);
        mem.set_allowed(1, HashSet::from([2]));
        mem.set_selfie(2, vec![2.0]);
        mem.expire(now);
        mem.touch(2, now + Duration::from_secs(60));
        mem.expire(now + Duration::from_secs(3600));
        assert!(mem.selfie(1).is_none() && !mem.allowed(1, 2));
        assert!(mem.selfie(2).is_some());
    }

    #[test]
    fn guest_memory_is_per_guest() {
        let mem = GuestMemory::default();
        mem.set_selfie(1, vec![1.0, 0.0]);
        mem.set_allowed(1, HashSet::from([10, 11]));
        mem.set_selfie(2, vec![0.0, 1.0]);

        assert_eq!(*mem.selfie(1).unwrap(), vec![1.0, 0.0]);
        assert_eq!(*mem.selfie(2).unwrap(), vec![0.0, 1.0]);
        assert!(mem.selfie(3).is_none());
        assert!(mem.allowed(1, 10) && mem.allowed(1, 11));
        assert!(!mem.allowed(1, 12));
        assert!(!mem.allowed(2, 10), "guest 2 has no allowed set");

        // Replacing is per guest.
        mem.set_selfie(1, vec![0.5, 0.5]);
        mem.set_allowed(1, HashSet::from([12]));
        assert_eq!(*mem.selfie(1).unwrap(), vec![0.5, 0.5]);
        assert!(mem.allowed(1, 12) && !mem.allowed(1, 10));
        assert_eq!(*mem.selfie(2).unwrap(), vec![0.0, 1.0]);

        mem.forget(1);
        assert!(mem.selfie(1).is_none());
        assert!(!mem.allowed(1, 12));
        assert!(mem.selfie(2).is_some());
    }

    #[test]
    fn family_members_are_capped_and_cleared() {
        let mem = GuestMemory::default();
        assert!(mem.family(1).is_empty());
        for n in 1..=FAMILY_MEMBERS_MAX {
            assert_eq!(mem.add_family(1, vec![n as f32]), Ok(n));
        }
        assert_eq!(mem.add_family(1, vec![0.0]), Err(()));
        assert_eq!(mem.family(1).len(), FAMILY_MEMBERS_MAX);
        assert_eq!(*mem.family(1)[0], vec![1.0]);
        assert!(mem.family(2).is_empty(), "per guest");

        mem.set_selfie(1, vec![9.0]);
        mem.clear_family(1);
        assert!(mem.family(1).is_empty());
        assert!(mem.selfie(1).is_some(), "the own selfie stays");
        assert_eq!(mem.add_family(1, vec![1.0]), Ok(1));
        mem.forget(1);
        assert!(mem.family(1).is_empty());
    }

    #[test]
    fn link_sets_are_separate_from_matches() {
        let mem = GuestMemory::default();
        assert!(!mem.link_allowed(1, 10));
        mem.set_link_allowed(1, HashSet::from([10]));
        assert!(mem.link_allowed(1, 10) && !mem.link_allowed(1, 11));
        assert!(!mem.allowed(1, 10), "the link does not fill the match set");
        assert!(!mem.link_allowed(2, 10));
        mem.set_allowed(1, HashSet::from([11]));
        mem.clear_link_allowed(1);
        assert!(!mem.link_allowed(1, 10));
        assert!(mem.allowed(1, 11), "clearing the link keeps the matches");
        mem.set_link_allowed(1, HashSet::from([10]));
        assert_eq!(mem.link_stamp(1), None, "unstamped");
        let stamp = LinkStamp {
            link_id: 7,
            people_rev: 3,
            people_generation: 5,
            exclusion_rev: 4,
            bg_face_ratio: 0.33,
        };
        mem.set_link_allowed_at(1, HashSet::from([10]), stamp);
        assert_eq!(mem.link_stamp(1), Some(stamp));
        assert!(mem.link_allowed(1, 10));
        mem.forget(1);
        assert!(!mem.link_allowed(1, 10));
        assert_eq!(mem.link_stamp(1), None);
    }
}
