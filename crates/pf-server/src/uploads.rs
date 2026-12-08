//! Guest uploads in flight: the server-wide and per-guest slots (`UPLOADS_IN_FLIGHT_MAX`, one
//! per guest), plus the content sniff and the file names uploads are stored and exported under.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pf_core::config::UPLOADS_IN_FLIGHT_MAX;
use pf_core::types::GuestId;

/// The folder approved uploads are put under in a guest's zip and in an export.
pub const GUEST_UPLOADS_DIR: &str = "Guest uploads";

/// Reads the free space of the disk a folder is on; `None` when it cannot be told.
pub type FreeSpace = fn(&Path) -> Option<u64>;

/// Admits guest uploads while they are being received.
#[derive(Debug)]
pub struct UploadGate {
    guests: Mutex<HashSet<GuestId>>,
    /// [`free_space`], or a stand-in set by a test.
    free_space: Mutex<FreeSpace>,
}

/// Why [`UploadGate::try_enter`] said no.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateBusy {
    /// `UPLOADS_IN_FLIGHT_MAX` are running.
    Server,
    /// This guest already has one.
    Guest,
}

/// One upload being received; dropping it frees the slot.
#[derive(Debug)]
pub struct UploadPermit {
    gate: Arc<UploadGate>,
    guest: GuestId,
}

impl UploadGate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            guests: Mutex::new(HashSet::new()),
            free_space: Mutex::new(free_space),
        })
    }

    /// Free bytes on the disk `dir` is on; `None` when that cannot be told.
    pub fn free_space(&self, dir: &Path) -> Option<u64> {
        let read = *self
            .free_space
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        read(dir)
    }

    /// Replaces how free space is read (tests).
    pub fn set_free_space(&self, read: FreeSpace) {
        *self
            .free_space
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = read;
    }

    /// Locks the set, carrying on if a panicking thread poisoned it (the set is always valid).
    fn guests(&self) -> MutexGuard<'_, HashSet<GuestId>> {
        self.guests.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A slot for one upload by `guest`, freed when the permit is dropped.
    pub fn try_enter(self: &Arc<Self>, guest: GuestId) -> Result<UploadPermit, GateBusy> {
        let mut guests = self.guests();
        if guests.contains(&guest) {
            return Err(GateBusy::Guest);
        }
        if guests.len() >= UPLOADS_IN_FLIGHT_MAX {
            return Err(GateBusy::Server);
        }
        guests.insert(guest);
        Ok(UploadPermit {
            gate: Arc::clone(self),
            guest,
        })
    }

    pub fn in_flight(&self) -> usize {
        self.guests().len()
    }
}

impl Drop for UploadPermit {
    fn drop(&mut self) {
        self.gate.guests().remove(&self.guest);
    }
}

/// Free bytes for an unprivileged user on the disk `dir` is on. `None` when `dir` does not
/// exist, the system cannot say, or on a platform this does not cover (the check is then
/// skipped).
pub fn free_space(dir: &Path) -> Option<u64> {
    if !dir.is_dir() {
        return None;
    }
    sys::free_space(dir)
}

#[cfg(windows)]
mod sys {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            free_to_caller: *mut u64,
            total: *mut u64,
            total_free: *mut u64,
        ) -> i32;
    }

    pub(super) fn free_space(dir: &Path) -> Option<u64> {
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        // SAFETY: `wide` is NUL-terminated and outlives the call; the out pointers are valid
        // `u64`s or null, which the function allows for the two totals.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(free)
    }
}

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod sys {
    use std::ffi::{CString, c_char, c_int};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    /// The leading fields of `struct statvfs` on 64-bit Linux (glibc and musl agree on them:
    /// two `unsigned long`, then the 64-bit block counts), with room for the rest.
    #[repr(C)]
    #[derive(Default)]
    struct StatVfs {
        _bsize: u64,
        frsize: u64,
        _blocks: u64,
        _bfree: u64,
        bavail: u64,
        _rest: [u64; 16],
    }

    unsafe extern "C" {
        fn statvfs(path: *const c_char, buf: *mut StatVfs) -> c_int;
    }

    pub(super) fn free_space(dir: &Path) -> Option<u64> {
        let path = CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut buf = StatVfs::default();
        // SAFETY: `path` is NUL-terminated; `buf` is larger than the system's `struct statvfs`.
        let ok = unsafe { statvfs(path.as_ptr(), &mut buf) } == 0;
        ok.then(|| buf.bavail.saturating_mul(buf.frsize.max(1)))
    }
}

#[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
mod sys {
    use std::path::Path;

    pub(super) fn free_space(_dir: &Path) -> Option<u64> {
        None
    }
}

const JPEG_MAGIC: [u8; 3] = [0xFF, 0xD8, 0xFF];
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// "jpg" for a JPEG (FF D8 FF), "png" for a PNG (89 50 4E 47 0D 0A 1A 0A), by content only.
pub fn sniff(first_bytes: &[u8]) -> Option<&'static str> {
    if first_bytes.starts_with(&JPEG_MAGIC) {
        Some("jpg")
    } else if first_bytes.starts_with(&PNG_MAGIC) {
        Some("png")
    } else {
        None
    }
}

/// Longest stored file name stem, in characters.
const NAME_MAX_CHARS: usize = 80;
/// ... and in UTF-8 bytes, so `<upload id>-<stem>.<ext>` stays under the 255-byte name limit
/// of Linux file systems even when every character takes four bytes.
const NAME_MAX_BYTES: usize = 200;
/// Longest guest folder name (after `<guest id>-`), in characters.
const GUEST_MAX_CHARS: usize = 40;

/// Windows device names: a file or folder named like one (with any extension) cannot be
/// created there.
fn is_reserved(stem: &str) -> bool {
    let upper = stem.to_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let digit = |rest: &str| {
        let mut chars = rest.chars();
        matches!(
            (chars.next(), chars.next()),
            (Some('1'..='9' | '¹' | '²' | '³'), None)
        )
    };
    ["COM", "LPT"]
        .iter()
        .any(|p| upper.strip_prefix(p).is_some_and(digit))
}

/// Unicode letters and digits, space, `-` and `_` kept, anything else `_`; trimmed, cut to
/// `max_chars` characters and `max_bytes` bytes, trimmed again; `empty` when nothing is left;
/// a `_` in front of a Windows device name.
fn clean(raw: &str, max_chars: usize, max_bytes: usize, empty: &str) -> String {
    let mapped: String = raw
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut out = String::new();
    for c in mapped.trim().chars().take(max_chars) {
        if out.len() + c.len_utf8() > max_bytes {
            break;
        }
        out.push(c);
    }
    let out = out.trim();
    if out.is_empty() {
        empty.to_owned()
    } else if is_reserved(out) {
        format!("_{out}")
    } else {
        out.to_owned()
    }
}

/// A file name safe on Windows and Linux, ending in `.{ext}`: the part after the last `/` or
/// `\`, without its extension, through the character rule, at most 80 characters.
pub fn safe_name(raw: &str, ext: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = base.rfind('.').map_or(base, |dot| &base[..dot]);
    format!(
        "{}.{ext}",
        clean(stem, NAME_MAX_CHARS, NAME_MAX_BYTES, "photo")
    )
}

/// The guest's name as a folder name (the export's `Guest uploads/<this>`): the character
/// rule, at most 40 characters, `guest` when nothing is left.
pub fn safe_guest_name(name: &str) -> String {
    clean(name, GUEST_MAX_CHARS, usize::MAX, "guest")
}

/// `"<guest id>-<safe guest name>"`.
pub fn guest_folder(guest: GuestId, name: &str) -> String {
    format!("{guest}-{}", safe_guest_name(name))
}

/// Where approved upload `id` is stored, below the event's approved folder (forward slashes):
/// `<guest folder>/<upload id>-<file name>`. Unique per upload, whatever the guest named it.
pub fn approved_path(guest: GuestId, guest_name: &str, id: i64, file_name: &str) -> String {
    format!("{}/{id}-{file_name}", guest_folder(guest, guest_name))
}

#[cfg(test)]
mod tests {
    use pf_core::config::UPLOADS_IN_FLIGHT_MAX;

    use super::*;

    #[test]
    fn the_gate_holds_four_and_one_per_guest() {
        assert_eq!(UPLOADS_IN_FLIGHT_MAX, 4);
        let gate = UploadGate::new();
        let mut permits: Vec<UploadPermit> = (1..=4)
            .map(|g| gate.try_enter(g).expect("a free slot"))
            .collect();
        assert_eq!(gate.in_flight(), 4);
        assert_eq!(gate.try_enter(5).unwrap_err(), GateBusy::Server);
        assert_eq!(gate.try_enter(1).unwrap_err(), GateBusy::Guest);
        assert_eq!(gate.in_flight(), 4, "refusals hold nothing");

        // Dropping guest 1's permit frees both its own slot and a server slot.
        let first = permits.remove(0);
        assert_eq!(first.guest, 1);
        drop(first);
        assert_eq!(gate.in_flight(), 3);
        let again = gate.try_enter(1).expect("guest 1 may upload again");
        assert_eq!(gate.try_enter(5).unwrap_err(), GateBusy::Server);
        drop(again);
        let fifth = gate.try_enter(5).expect("the server slot is free");
        drop(fifth);
        drop(permits);
        assert_eq!(gate.in_flight(), 0);
    }

    #[test]
    fn names_are_sanitised_and_unique() {
        assert_eq!(safe_name("..\\..\\x.JPG", "jpg"), "x.jpg");
        assert_eq!(safe_name("/etc/passwd", "jpg"), "passwd.jpg");
        assert_eq!(safe_name("a/b\\c/IMG_1.jpeg", "jpg"), "IMG_1.jpg");
        let long = "n".repeat(300);
        assert_eq!(safe_name(&long, "jpg"), format!("{}.jpg", "n".repeat(80)));
        assert_eq!(safe_name("🎉 party!.png", "jpg"), "_ party_.jpg");
        assert_eq!(safe_name("", "jpg"), "photo.jpg");
        assert_eq!(safe_name(".jpg", "png"), "photo.png");
        assert_eq!(safe_name("   .jpg", "png"), "photo.png");
        assert_eq!(safe_name("fête à Noël.jpg", "jpg"), "fête à Noël.jpg");
        assert_eq!(
            safe_name("a:b*c?d\"e<f>g|h\0.png", "png"),
            "a_b_c_d_e_f_g_h_.png"
        );
        // Trimmed after the cut: a space at position 80 does not end the name.
        let spaced = format!("{} b", "a".repeat(79));
        assert_eq!(safe_name(&spaced, "jpg"), format!("{}.jpg", "a".repeat(79)));
        // Windows device names get a `_` in front, whatever their case.
        for (raw, want) in [
            ("CON.jpg", "_CON.jpg"),
            ("con", "_con.jpg"),
            ("Prn.JPG", "_Prn.jpg"),
            ("aux", "_aux.jpg"),
            ("NUL.png", "_NUL.jpg"),
            ("COM1.jpg", "_COM1.jpg"),
            ("lpt9", "_lpt9.jpg"),
            ("CONSOLE", "CONSOLE.jpg"),
            ("COM10", "COM10.jpg"),
            ("COM0", "COM0.jpg"),
        ] {
            assert_eq!(safe_name(raw, "jpg"), want, "{raw}");
        }
        // Many four-byte letters stay within a file name's byte limit.
        let wide = safe_name(&"𝐀".repeat(80), "jpg");
        assert!(wide.len() <= 204, "{} bytes", wide.len());
        assert!(wide.ends_with(".jpg"));

        assert_eq!(guest_folder(3, "Asha Rao"), "3-Asha Rao");
        assert_eq!(guest_folder(4, "..\\..\\evil"), "4-______evil");
        assert_eq!(guest_folder(5, ""), "5-guest");
        assert_eq!(guest_folder(5, "  "), "5-guest");
        assert_eq!(
            guest_folder(6, &"g".repeat(60)),
            format!("6-{}", "g".repeat(40))
        );
        let spaced = format!("{} b", "g".repeat(39));
        assert_eq!(guest_folder(7, &spaced), format!("7-{}", "g".repeat(39)));
        assert_eq!(guest_folder(8, "AUX"), "8-_AUX");
        assert_eq!(safe_guest_name("AUX"), "_AUX");
        assert_eq!(safe_guest_name("Com3"), "_Com3");
        assert_eq!(safe_guest_name(&spaced), "g".repeat(39));
        assert_eq!(safe_guest_name("a/b"), "a_b");
        assert_eq!(safe_guest_name(""), "guest");

        // Two guests upload a file with the same name: each is stored under its own folder and
        // its own upload id, so the paths differ.
        let a = approved_path(1, "Asha", 10, &safe_name("IMG_1.jpg", "jpg"));
        let b = approved_path(2, "Asha", 11, &safe_name("IMG_1.jpg", "jpg"));
        assert_eq!(a, "1-Asha/10-IMG_1.jpg");
        assert_eq!(b, "2-Asha/11-IMG_1.jpg");
        assert_ne!(a, b);
        // The same guest twice: the upload id keeps them apart.
        assert_ne!(
            approved_path(1, "Asha", 10, "IMG_1.jpg"),
            approved_path(1, "Asha", 12, "IMG_1.jpg")
        );
    }

    #[test]
    fn sniff_reads_content() {
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10]), Some("jpg"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF]), Some("jpg"));
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        assert_eq!(sniff(&png), Some("png"));
        assert_eq!(sniff(&png[..8]), Some("png"));
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic";
        assert_eq!(sniff(heic), None);
        let mp4 = b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2avc1mp41";
        assert_eq!(sniff(mp4), None);
        assert_eq!(sniff(b"GIF89a\x01\0\x01\0"), None);
        assert_eq!(sniff(&[]), None);
        assert_eq!(sniff(&[0xFF, 0xD8]), None);
        assert_eq!(sniff(&png[..7]), None);
    }
}
