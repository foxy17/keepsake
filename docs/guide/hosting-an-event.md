# Hosting an event

[All guides](../index.md)

Contents:

- [Before and on the day of the event](#before-and-on-the-day-of-the-event)
- [Choosing what guests see](#choosing-what-guests-see)
- [Closing the link on a date](#closing-the-link-on-a-date)
- [Letting guests add photos](#letting-guests-add-photos)

## Before and on the day of the event

A few days before:

- **Check the matching on your own photos.** The default strictness was chosen on small
  tests. Follow [Check the matching on your own photos](tuning-matching.md#check-the-matching-on-your-own-photos)
  (about an hour) and set the slider from the result.
- **Decide which link to use.** The free public link takes about a hundred guests opening the
  gallery at once (see [Sharing with the public link](sharing-links.md#sharing-with-the-public-link)). If more
  will, for example from a QR code on every table, set up the
  [permanent link](sharing-links.md#a-permanent-link-optional-manual) (Option 1).
- **Rebuild thumbnails if you indexed the event with an earlier version of Keepsake.** Open
  the event's **Indexing** tab and click **Rebuild thumbnails** once. The button stays greyed
  out until indexing has finished. Guests then get the new, smaller thumbnails and previews,
  and the cover photo on phones gets its right colours back (some earlier versions showed it
  with wrong, greenish colours). It leaves
  your original photos alone, and guests can keep browsing while it runs. Do it before you
  share the link: after a rebuild every phone downloads the photos again.
- **Do a dress rehearsal**: index all the photos, start the link, and have 5 to 10 phones on
  the same Wi-Fi scan the QR code at the same moment. Watch **Live now** on the PC while the
  phones load.
- Go through the Photos tab and mark anything you don't want shared.

On the day:

- **Share the QR code or invite message with the password in it** (type the password in the
  Sharing tab first). Guests then get in with one tap instead of typing the password on a
  phone keyboard. Typos count: after 60 wrong passwords in 10 minutes from one network (the
  venue Wi-Fi, or a mobile carrier that puts many phones behind one address), everyone on it
  has to wait a few minutes.
- **Keep the PC awake and online**: turn off sleep, and pause Windows Update so it does not
  restart the PC (Settings > Windows Update > Pause updates). A restart takes the gallery
  offline and changes the free link.
- **Leave Keepsake running in the tray.** You can close the browser. Choosing **Quit Keepsake** stops sharing.

## Choosing what guests see

Every indexed photo is shared until you say otherwise. Open the event and go to the **Photos**
tab to see them all.

- **Show the “All photos” tab to guests** controls browsing for the whole event.
  When it is off, use a selfie match or a live personal link. Gallery-only guests need a link.
- **Hide from All photos** removes selected photos from browsing while keeping them
  available to matching guests and authorized person or family links. Filter by
  **Hidden from All photos** and choose **Restore to All photos** to undo it.
  Hiding a banner clears it from the public landing page.
- For a private photo that nobody should receive, use the global sharing controls below.

- **One photo:** click the eye on its thumbnail. It changes to a struck-through eye and the
  photo gets a "Not shared" badge. Click it again to share the photo again.
- **Several photos:** click thumbnails to select them (shift-click selects a range on the page,
  and **Select all on this page** selects every photo on it), then click **Don't share selected** or
  **Share selected again**.
- **A folder:** pick it in the **Folder** list and click **Don't share this folder** (or
  **Share this folder again**).
- **Check your choices:** set **Show** to **Not shared** to list only the hidden photos.

A photo marked "Not shared" never reaches a guest: it doesn't come up in a selfie search, in
All photos, in the photo counts or in downloads, and the server refuses it even if a guest
has its address. Guests with the gallery open see it disappear within about 15 seconds.

Things to know:

- **Folder marks are one-time.** "Don't share this folder" marks the photos in the folder
  now. Photos you add to that folder later and index are shared until you mark them too.
- **The mark follows the file's path.** It survives rescans and restarts. If you rename or
  move a photo, Keepsake sees a new file and shares it again.
- **You can't take back a copy.** A guest who already opened or downloaded a photo may still
  have it on their phone.
- If you hide the event's cover photo, the event has no cover until you pick another one.

## Closing the link on a date

An event's link can stop working by itself. Open the event's **Event settings** tab and use
the **Access** card:

- **Link works until:** the date and time the gallery closes. Times are in your computer's
  time zone. After that moment guests who open the link see "This album closed on" and the
  date, and nothing else works for them: no photos, no downloads, no new guests. The
  **Events** list shows "Closes in 3 days" (or hours) before it, and "Closed" after it.
- **Downloads close at:** an earlier time from which guests can still look at the photos but
  no longer download them. The download buttons go away and the gallery says "Downloads for
  this album have closed." Leave it empty to close downloads when the link closes.
- **Clear** removes a time. A time in the past closes the link (or downloads) at once.

Closing is not deleting. Nothing is removed, and the event's status (Open, Locked, Closed)
stays as you set it. To reopen, set a later time or click **Clear**: guests who were already
in carry on where they were, without typing the password again. A zip download that has
already started finishes. Keepsake refuses a download or upload end that comes after the
link's end, and says so beside the field.

## Letting guests add photos

Guests can send you their own photos from the gallery. It is off for every event until you
turn it on.

1. In the event's **Event settings** tab, tick **Guests can add photos** (under **Guest
   uploads**). You can also set **Uploads per guest** (50 by default, up to 500), **Max upload
   size (MB)** (40 by default, up to 90) and **Uploads open until** (empty keeps them open as
   long as the link works).
2. Guests then see **Add your photos** in the gallery (in the menu on a phone). They pick
   photos and watch them upload. The page counts how many they have added ("3 of 50 added").
3. Their photos wait in the event's **Uploads** tab, where the tab shows how many are waiting.
   Select photos and click **Approve** or **Reject**. Approved photos are indexed by
   themselves (after any indexing that is already running) and then join the album. In the
   **Photos** tab they are in a folder called "Guest uploads". Rejected photos are deleted
   and don't count against the guest's limit.

Things to know:

- **Only JPEG and PNG photos.** Keepsake looks at the file's content, not its name, so a
  renamed file is refused too. HEIC photos and videos are refused with "Only JPEG and PNG
  photos can be added."
- **Your photo folder is never written to.** Guests' photos are kept in Keepsake's own `data`
  folder, under `data/uploads` (waiting ones in `pending`, approved ones in `approved`). To
  back them up or move the gallery, copy `data` as usual.
- **To get the photos out**, open the **Uploads** tab, set **Show** to **Approved**, type a
  folder in **Folder on this computer** (it must already exist) and click **Export guest
  uploads**. Keepsake copies every approved photo into `Guest uploads\<guest name>\` inside
  that folder, as the guest sent it. Running it again copies only new photos and never
  overwrites a file. With Docker the folder is a path inside the container: use one under
  `/data`, such as `/data/export`, which is `data/export` on the server.
- **Uploads share the link with the gallery.** At most four photos are received at once
  across all guests, and one per guest, so uploads never crowd out guests looking at photos
  on the free link. A guest whose turn has not come yet sees "Waiting for a turn" and the
  photo goes when a slot is free. Each photo can be at most 90 MB, under Cloudflare's 100 MB
  limit. A photo that arrives very slowly (under 16 KB a second on average, or nothing for 30
  seconds) is dropped so it does not hold a slot, and the guest can try again.
- **The album has limits of its own.** It takes no new photo while 500 are waiting for you, or
  while the disk holding the `data` folder has less than 2 GB free. Guests are told "There is
  no room for more photos right now." in the second case.
- **Photos keep their details.** Original files are stored and downloaded exactly as they were
  sent, with their EXIF details, including the place a phone recorded (GPS) if it did. This is
  true of guests' photos and of your own photos alike: anyone who may download an original gets
  them. In a guest's zip, a guest's photo is named by number and file name, not by who sent it.

## Access log storage

Keepsake stores a guest's browser details once and reuses them for new activity from
the same browser. It keeps changes in browser details separately. This reduces growth
without deleting history. The log has no automatic cutoff. Export CSV includes the
retained entries for the selected filters.
