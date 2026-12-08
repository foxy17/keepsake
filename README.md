<p align="center">
  <img src="docs/images/keepsake-banner.png" alt="Keepsake" width="100%">
</p>

# Keepsake

Event photos, shared with every guest.

You point Keepsake at the folder of photos from your wedding or engagement on your own PC. It gives
you a link and a password to send to your guests. Each guest opens the link on their phone and gets
the photos they are in, picked out for them; they find them with one quick selfie. They can also
browse the whole album if you allow it, and download single photos or a zip.

You decide what is shared: mark any photo, or a whole folder, as "Not shared" and no guest can see
or download it.

I built it for my own engagement because Kwikpic and similar apps charge per event. With
Keepsake you pay nothing and the photos never leave your computer.

| | |
|---|---|
| **Guests** | Their own photos, picked out by a selfie. Password page, "show more / fewer", full album, pick photos and download one or a zip |
| **You** | Dashboard with events, passwords, choose which photos are shared, live viewers, access log (CSV export), revoke a guest, view-only mode |
| **Matching** | SCRFD face detector + ArcFace (glintr100), run locally on your graphics card (DirectML) or CPU |
| **People** | Faces grouped into people for you to correct and name, person and family links, family views for guests, similar shots stacked |
| **Sharing** | One click starts a Cloudflare quick tunnel. No router setup, no account, HTTPS link |
| **Size** | One Rust program with the web app built in. Windows exe or Docker |

Rough numbers from my PC: 10,000 photos at 24 MP index in about 10 minutes on the graphics
card, or about an hour on the CPU alone. The link stays up only while the program runs; close
it and the gallery goes offline.

The program file, Docker image and command names are still `photofinder`.

Supported photos: JPEG, PNG and HEIC/HEIF (iPhone). Camera RAW files are skipped. See
[iPhone (HEIC) photos](#troubleshooting) for what Keepsake does with HEIC files.

**Licence note:** the face models allow non-commercial use only. Fine for your own wedding,
not for paid photography work. See [Model licence](#model-licence).

---

## Quick start on Windows

You need Windows 10 or 11 (64-bit) and an internet connection the first time.

1. **Download** `photofinder-windows-x64.zip` from the
   [Releases](../../releases) page, or [build it yourself](#building-from-source).
2. **Unzip it** into a folder of its own that OneDrive does not sync, such as
   `C:\Keepsake`. (Right-click the zip, choose **Extract All**.) Keepsake saves its
   data (database, thumbnails, previews: several GB for a big event) in a `data` folder next
   to itself, so:
   - Not `Documents`, `Desktop` or `Pictures`: on most Windows 11 PCs OneDrive syncs those.
     It would upload the database while Keepsake is using it, which can damage it, and
     upload gigabytes of thumbnails over the same internet connection your guests download
     through.
   - Not inside the event's photo folder, or Keepsake would index its own thumbnails.
   - Not `Program Files`, and don't run it from inside the zip.

   Keep all the files together: `photofinder.exe` needs the `.dll` files beside it.
3. **Double-click `photofinder.exe`.**
   - If Windows says "Windows protected your PC", click **More info**, then **Run anyway**.
     This appears because the app isn't signed by a big publisher.
   - A black window opens. **Leave it open.** That window is Keepsake; closing it stops
     the app (and the Cloudflare connector with it) and takes the link offline.
   - Your web browser opens the dashboard. If it doesn't, go to
     <http://localhost:8470/admin/>.
4. **Choose an admin password.** This protects the dashboard. Guests never see it.
5. **Wait for the face models.** The first time, Keepsake downloads its face recognition
   models (about 280 MB). The dashboard shows the progress. You can carry on meanwhile.
6. **Create an event.** Under **Events**, fill in:
   - **Event name**, for example "Priya & Sam's engagement".
   - **Photo folder on this computer**, for example `D:\Photos\Engagement`. Subfolders are
     included. Keepsake only reads your photos; it never changes, moves or deletes them.
   - **Guest password**: what guests type to get in.
7. **Index the photos.** Open the event and click **Start indexing** on the Indexing tab.
   This finds the faces in every photo. It can take a while for thousands of photos, but
   guests can already search the photos that are done.
8. **Share the link.** Open the **Sharing** tab and click **Start public link**. After a few
   seconds a link appears. Click **Copy link** or **Copy invite message** and send it to your
   guests, or print the **QR code**.

That's it. Leave Keepsake running for as long as you want guests to have access.

To start it again later, double-click `photofinder.exe` again. Your events, settings and
indexed faces are kept in the `data` folder.

---

## Before and on the day of the event

A few days before:

- **Check the matching on your own photos.** The default strictness was chosen on small
  tests. Follow [Check the matching on your own photos](#check-the-matching-on-your-own-photos)
  (about an hour) and set the slider from the result.
- **Decide which link to use.** The free public link takes about a hundred guests opening the
  gallery at once (see [Sharing with the public link](#sharing-with-the-public-link)). If more
  will, for example from a QR code on every table, set up the
  [permanent link](#a-permanent-link-optional-manual) (Option 1).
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
- **Don't close the black Keepsake window.**

## Choosing what guests see

Every indexed photo is shared until you say otherwise. Open the event and go to the **Photos**
tab to see them all.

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

## Photo analysis

While indexing, Keepsake also notes when each photo was taken, how sharp each face is, which
way it is turned, and which photos are near copies of each other taken seconds apart (a
"burst"). Photos without a capture time from the camera (EXIF), such as downloads and
messaging-app images, use the file's time instead, and count as a burst only when they are
near-exact copies. In the **Photos** tab, **Show** has two more choices, **In a burst** and
**Hidden**, and each thumbnail has an **Analysis** button. It shows the photo with a box on
every face (solid for the people the photo is of, dashed for faces in the background), a row
of measurements per face, and the photo's burst, with its best frame marked "Best". What guests
see of bursts and weak shots is up to you: see [Tidying similar and bad shots](#tidying-similar-and-bad-shots).

**Extra photo analysis** (under **Settings**, off by default) adds three small models that
tell whether eyes are open or closed, how usable each face is, and how much each person is
smiling. Turning it on downloads them once (28 MB) into the `data` folder; the switch then
reads "On". They run on the CPU, alongside the face models. Without them the eye, quality and
smile columns read "not measured", and everything else still works.
A big smile narrows the eyes, so a broadly smiling face with narrow eyes reads "Can't tell"
rather than "Closed".

- **Photos indexed before** this version of Keepsake are not analysed, and photos indexed
  before you turned the extra models on lack the eye, quality and smile readings. Open the
  event's **Indexing** tab and click **Analyse photos**.
  It goes through the photos again without changing them or the faces already found. Guests
  can keep using the gallery while it runs.
- In the event's **Event settings** tab, **Background faces** sets how small a face must be,
  compared with the largest face in the photo, to count as background. **Cleanup strictness**
  sets how alike photos must be to form a burst, and how much worse than the best frame a
  shot must be to be marked hidden.
- **The thresholds are untuned defaults.** They come from published research, not from
  wedding photos. Check a few photos with the **Analysis** button before relying on them.

## People

After indexing, Keepsake groups the faces it found into people. Open the event's **People** tab
to see them: one card per person, with a face and the number of photos. The tab is for you
alone. Guests never get a list of people or faces, and the face pictures are served only on the
dashboard.

Grouping is a best guess, made from the face models alone. Expect some mistakes: one person
split over two or three cards, or two look-alikes on one card. Children, whose faces change
quickly, and people in heavy make-up often end up split into several people. You correct it
like this:

- **Merge:** click **Merge people**, pick the cards that are one person (the first one you pick
  is kept) and click **Merge**. Under **Maybe the same person** Keepsake suggests pairs it is
  unsure about: click **Same person** or **Different people**.
- **Move wrong faces out:** open a person, tick the faces that are someone else under **Faces**,
  click **Not this person** and choose **Someone new**, **Nobody** or **Someone else**.
- **Name, hide and mark the couple:** on a person's page, type a name, click **Hide this
  person** for anyone you don't want in the list (they move to **Hidden people**), and tick
  **One of the couple** on the two of you.
- A person's page lists their photos, with filters for **Alone**, **With others**,
  **Group (5+)**, **Together with…** someone else, and **Main subject only**.

Your corrections are kept. Keepsake regroups by itself after indexing and when you change a
grouping setting, and **Regroup** starts one by hand. Merges, moved faces, names, hidden people
and the couple stay as you set them, also after a rescan, and also when a photo was edited and
indexed again. Renaming or moving photos in the photo folder keeps them too: a correction whose
file has a new name finds its face again by how it looks.

If the tab says "Run Analyse photos on the Indexing tab to group people.", the photos were
indexed by an earlier version of Keepsake. Run **Analyse photos** on the **Indexing** tab once
and the people appear.

The **People** card in the event's **Event settings** tab holds the settings:

- **People grouping** turns grouping and the People tab on or off for the event.
- **Grouping strictness:** **Strict** joins two faces only when they look very much alike, so
  people are split more often. **Loose** joins faces more readily, so different people are
  merged more often. **Normal** is in between. If you see many split or merged people, try the
  other settings; the people are regrouped as soon as you change it, and your corrections stay.
- **Background faces** (in the **Photo analysis** card) also decides who a photo is "of": a face
  smaller than that share of the largest face in the photo is in the background, and does not
  count for families, links or the **Main subject only** filter. Faces that only become main
  subjects after you lower it have no eye, quality or smile readings.

Like the analysis ones, the grouping thresholds are research defaults. They were not tuned on
wedding photos.

## Sharing a person or a family

A person's page can make a link to that person's photos. Click **Create link** under **Share
link**. The link is the event's address with a code at the end (`/e/<event>/?k=…`). With the
public link running, **Copy** puts the full address on the clipboard; without it the page shows
only the part after the address. Whoever opens the link types their name and the event password,
and then sees that person's photos straight away, with no selfie. They can still take a selfie
for their own photos, and browse All photos if you allow it. Someone who already joined the
album in the same browser gets the link's photos as soon as they open it, without typing the
password again; a link opened later replaces an earlier one in that browser.

Guests who open the link see the name you gave the person (or the family) as the title of their
photos. Choose a name you are happy for them to read.

Keepsake also suggests **Families**: people who are often in photos together, leaving out the
couple. Until you tick **One of the couple** on two people, Keepsake takes the two people in the
most photos to be the couple. **Accept** a suggestion to give the family a name and a link of its
own, which shows the photos of every member. **Dismiss** the ones that are wrong.

- A link shows the shared photos in which the person, or a member of the family, is a main
  subject. Photos you mark "Not shared" stay out.
- The number of visits shows next to each link.
- **Revoke** stops a link at once. A guest who still has the page open is told "This link is no
  longer active." within about 15 seconds, and carries on as an ordinary guest. Anyone who opens the link later sees the same sentence and can go on to the album with
  the password.
- Turning off **Person links allowed** or **People grouping** (in the **People** card) stops
  every person and family link of the event until you turn it on again. A page that is open
  notices within about 15 seconds. A link also stops when the event's link closes
  or the event is closed.
- A link follows your corrections. A person merged into another keeps working as the merged
  person.

## Family views and Not me for guests

With **Guests can add a family member** on (the default), a guest who has taken a selfie can
choose **Add a family member** and take a photo of a partner, a child or a parent, up to six
people. Their **Your photos** tab then has three views: **Me**, **My family** (photos of the
guest or any of them) and **All of us together** (photos of all of them at once). **Remove
family members** forgets them. Like the selfie, these photos are only used for the search and
never saved to disk.

In the guest's own photos, the full-screen view has a **Not me** button. It takes the photo out
of their photos (and family views), with **Undo** for a few seconds. The choice is kept for that
guest, also after a new selfie or a restart. It changes nothing for anyone else, and the photo
stays in All photos.

## Tidying similar and bad shots

The **Cleanup** setting, in the **Photo analysis** card of **Event settings**, decides what
guests see of bursts and weak shots:

- **Off:** every shared photo shows on its own.
- **Collapse similar shots** (the default): a burst shows as one tile, its best frame, with a
  "+2 similar" button that opens the other frames in place.
- **Collapse and hide bad shots:** as above, and in All photos and on person and family links
  the weak shots are hidden. A frame of a burst is hidden when someone the photo is of has
  closed eyes or a badly blurred face and it scores well below the best frame. A photo on its
  own is hidden only when every face it is of is badly blurred. A burst never disappears whole.

Things to know:

- **Nothing is deleted.** Hiding only changes what the gallery lists, and never touches your
  photo folder. A hidden photo still opens and downloads like any other shared photo.
- **A guest's own photos are never hidden.** In **Your photos** and the family views a burst may
  be stacked, but every frame is there; **Select all** and the zip include every frame.
- **Guests can show hidden shots:** when something is hidden, All photos (and a person or family
  link) has a **Show hidden** button with the number hidden. It lists them too, marked "Hidden".
- **You can show a hidden photo to everyone:** in the **Photos** tab set **Show** to **Hidden**
  and click **Show to guests** on the photo (**Hide again** undoes it). The choice follows the
  file's path, so it survives re-analysis and rescans.
- **Cleanup strictness** (Strict, Normal, Loose) sets how alike photos must be to stack and how
  much worse a shot must be to be hidden. Strict stacks and hides the least.
- The extra models are optional. With **Extra photo analysis** off, closed eyes are not
  measured, so shots are hidden for blur alone, and the best frame is picked from sharpness,
  size and pose.
- The thresholds are research defaults, not tuned on wedding photos. Check the **Hidden**
  filter before the event.

---

## Sharing with the public link

**Start public link** uses a free Cloudflare "quick tunnel". It needs no account and no
router setup, and the link uses HTTPS. The first time, Keepsake downloads the small
Cloudflare connector (`cloudflared`) into its `data` folder.

Things to know:

- **The link changes every time Keepsake restarts** (or you stop and start the link).
  The address looks like `https://some-random-words.trycloudflare.com/e/your-event/`. When it
  changes, the Sharing tab shows "Your public link changed since you last shared it". Send
  the new link to your guests.
- **The link only works while the black Keepsake window is open** and your computer is
  awake and online. Turn off sleep while guests are using it
  (Settings > System > Power & battery > Screen and sleep).
- **Guests still need the event password.** Each event has its own password, and one
  event's password never opens another. If you type the password in the Sharing tab, the QR
  code and invite message include it, so guests get in with one tap.
- **It takes about a hundred guests opening the gallery at once.** Cloudflare's free quick
  tunnels are meant for testing and turn away anything beyond about 200 requests in flight.
  Each phone loads a screen of thumbnails in one request, so the free link takes on the order
  of a hundred guests opening the gallery in the same few seconds. When your PC is answering
  150 requests at once, Keepsake asks phones to wait a moment, and the photos then load by
  themselves. Cloudflare's count can be higher than your PC's, because Cloudflare keeps
  counting a photo while it is still on its way to a slow phone, so on a slow connection
  guests can still meet Cloudflare's limit first.
- **Live now shows the requests your PC is answering.** The **Requests your PC is
  answering** card shows how many guest requests from the free link Keepsake is answering
  right now, for example "37 right now", and the highest number in the last minute. It is
  not Cloudflare's count. When the last minute reached 150 it says "Busy: photos are waiting
  a moment before they load" instead. The card only appears while the free link is running.
- **Each guest can run one zip download at a time.** Many guests downloading zips at once
  share your upload speed and slow the gallery for everyone.
- For a big moment (a QR code on every table, an announcement) use the
  [permanent link](#a-permanent-link-optional-manual) (Option 1). A named tunnel or your own
  reverse proxy has none of these limits.
- **Downloads use your home upload speed.** If photos load slowly for guests, or many of them
  will download zips at a big event, open the event's **Settings** tab and set downloads to
  smaller copies. **Live now** shows how much upload
  speed is in use. Smaller copies are the same files guests see when they open a photo, and
  they are about 30% smaller than in earlier versions of Keepsake (for an older event, after
  you rebuild its thumbnails). Full-size photos are sent exactly as they are in your folder.
  The only exception is HEIC photos, which are sent as their full-size JPEG copies.
- The dashboard is not reachable through the public link unless you turn that on under
  **Settings > Security** (it still asks for the admin password).

## A permanent link (optional, manual)

If you want a link that never changes, for example `https://photos.yourname.com`, you need a
domain name. Keepsake doesn't set this up for you; pick one of these. Either way, point it
at the **guest port, 8471** (the dashboard port, 8470, should stay private), and don't also
use **Start public link**.

### Option 1: a Cloudflare named tunnel

Works from your home PC or a server, with no open ports. You need a free Cloudflare account
with your domain added to it.

1. Install `cloudflared` ([Cloudflare's instructions](https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/)).
2. In a terminal:

   ```
   cloudflared tunnel login
   cloudflared tunnel create photofinder
   cloudflared tunnel route dns photofinder photos.yourname.com
   cloudflared tunnel run --url http://127.0.0.1:8471 photofinder
   ```

3. Guests use `https://photos.yourname.com/e/<event link>/`. The event link is the last
   part of the link shown in the Sharing tab.

Keep `cloudflared tunnel run` running alongside Keepsake, or install it as a service
(`cloudflared service install`).

### Option 2: a reverse proxy on a server

On a server with a domain pointed at it, run a web server such as Caddy or nginx in front of
port 8471. **Important:** when a request comes from the same machine (`127.0.0.1`), port 8471
takes the visitor's IP address from the `Cf-Connecting-Ip` and `X-Forwarded-For` headers,
because that is how Cloudflare passes it on. Your proxy must overwrite those headers.
Otherwise a visitor can fake their IP address in your access log and get around the limits on
password guesses.

Requests from any other address have those headers ignored, so a proxy on another machine
makes every guest look like the proxy. If your proxy runs on another machine on a private
network (or reaches Keepsake through Docker), start Keepsake with `--trust-private-proxy`
(or set `PHOTOFINDER_TRUST_PRIVATE_PROXY=1`): the headers are then also taken from private
addresses (10.x, 172.16-31.x, 192.168.x, and IPv6 `fc00::/7`), never from public ones. The
Docker image turns this on. Anyone else on that private network who can reach port 8471
directly can then fake their address too.

Caddy (gets an HTTPS certificate automatically):

```
photos.yourname.com {
    reverse_proxy 127.0.0.1:8471 {
        header_up Cf-Connecting-Ip {remote_host}
        header_up -Cf-Ipcountry
    }
}
```

nginx (inside your HTTPS `server { … }` block):

```
location / {
    proxy_pass http://127.0.0.1:8471;
    proxy_set_header Host $host;
    proxy_set_header Cf-Connecting-Ip $remote_addr;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Cf-Ipcountry "";
    client_max_body_size 12m;   # selfies can be up to 10 MB
    proxy_buffering off;        # stream zip downloads instead of buffering them
}
```

---

## Running on a VPS with Docker

The same app runs on a Linux server with Docker. It uses the CPU only there (no graphics
card), which is fine for serving guests. Indexing thousands of photos on a small VPS is slow,
so you may prefer to [index on your PC and serve from the VPS](#index-on-your-pc-serve-from-the-vps).

A free server can be enough. Oracle Cloud's free Ampere A1 shape (2 OCPU and 12 GB of memory,
as of mid-2026) can serve an event if you index on your PC and copy the `data` folder across.
The free 1 GB AMD Micro shape is too small. The A1 is an arm64 machine, and the Docker setup
has not been confirmed to work on arm64 yet: the built-in public link downloads the x86-64
Cloudflare connector, and a fix for that is pending.

1. Copy this project folder to the server (you need `docker-compose.yml` and the source code
   to build the image).
2. In that folder, create the photo and data folders and let the app's user (ID 1000) write
   to `data`:

   ```sh
   mkdir -p photos data
   sudo chown -R 1000:1000 data
   ```

3. Put your event photos in `photos/` (one subfolder per event if you have several).
4. Build and start it with one command:

   ```sh
   docker compose up -d --build --wait
   ```

   The first build takes several minutes. `--wait` returns once the dashboard answers inside
   the container (`docker compose ps` shows it as `healthy`). On the first start the face
   models (about 280 MB) still download in the background; the dashboard shows the progress.
   `docker compose logs -f` follows the log (Ctrl+C stops watching the log, not the app).
5. Open the dashboard. It is only reachable from the server itself, so connect from your own
   computer with an SSH tunnel:

   ```sh
   ssh -L 8470:localhost:8470 you@your-server
   ```

   Then open <http://localhost:8470/admin/> on your computer and set the admin password.
6. Create an event with the photo folder `/photos` (or `/photos/<subfolder>`). That is the
   `photos/` folder as the app sees it inside Docker.
7. Share it with **Start public link**, exactly as on Windows, or set up a
   [permanent link](#a-permanent-link-optional-manual) with a reverse proxy pointed at
   `127.0.0.1:8471`.

What the Docker setup does:

- Photos are mounted read-only. Keepsake can't change them even by mistake.
- Both ports are published on `127.0.0.1` only, so nothing is open to the internet. The
  public link connects out from inside the container, so it needs no open ports.
- A reverse proxy on the server reaches the container from Docker's own network, not from
  `127.0.0.1`, so the image sets `PHOTOFINDER_TRUST_PRIVATE_PROXY=1`: the visitor's address
  is taken from the proxy's headers when they come from a private address (see
  [Option 2](#option-2-a-reverse-proxy-on-a-server)). Only remove the `127.0.0.1:` from the
  guest port in `docker-compose.yml` if a proxy on another machine must reach it, and read
  the header warning in Option 2 first: anyone on a private network who can reach port 8471
  directly can fake their IP address.
- Everything Keepsake creates (database, face models, thumbnails, the JPEG copies of HEIC
  photos, the downloaded Cloudflare connector) is kept in `data/` on the server. `docker compose down` stops and removes the
  container; `docker compose up -d --wait` starts it again with the same data. Rebuilding
  after an update (`docker compose up -d --build --wait`) keeps it too. To back up or move
  the gallery, stop it and copy `data/`.

**Changing the ports.** In Docker, `docker-compose.yml` decides the ports, not the dashboard:
inside the container Keepsake always listens on 8470 (dashboard) and 8471 (guests), and the
**Port** setting under **Settings** has no effect. To use other ports on the server, change
the host side only, for example with a `.env` file next to `docker-compose.yml`:

```sh
KEEPSAKE_ADMIN_PORT=9000
KEEPSAKE_GUEST_PORT=9001
```

or by editing the left-hand number of each port line (`"127.0.0.1:9000:8470"`). Then run
`docker compose up -d --wait` and point the SSH tunnel and any reverse proxy at the new
ports. The two ports don't have to be next to each other.

**Other folders.** `KEEPSAKE_PHOTOS_DIR` and `KEEPSAKE_DATA_DIR` (in the same `.env` file)
use other host folders instead of `./photos` and `./data`. A different data folder must also
be owned by user 1000.

**Small servers.** By default Keepsake indexes half as many photos at once as the server has
CPU cores (at least one), and each of them holds a full decoded photo in memory. On a small
VPS that is also serving guests, lower **Photos indexed at once (CPU threads)** under
**Settings** and restart (`docker compose restart`). It is a dashboard setting only; there
is no environment variable for it.

Without Compose:

```sh
docker build -f docker/Dockerfile -t photofinder:dev .
docker run -d --name photofinder --restart unless-stopped \
  -p 127.0.0.1:8470:8470 -p 127.0.0.1:8471:8471 \
  -v "$PWD/photos:/photos:ro" -v "$PWD/data:/data" photofinder:dev
```

To use other ports here, change the first number of each `-p` (`-p 127.0.0.1:9000:8470`).
The image has the same health check; `docker ps` shows its status.

## Index on your PC, serve from the VPS

Indexing is much faster on a desktop PC with a graphics card. You can index at home and then
move everything to the server:

1. On the PC, create the event and index it as usual. Then **close Keepsake** so its
   database is saved completely.
2. Copy two things to the server, next to `docker-compose.yml`:
   - **the photos**: the contents of the event's photo folder go into `photos/` on the
     server (or into `photos/<subfolder>/`). Keep the folders inside it exactly as they are.
   - **the `data` folder** that sits next to `photofinder.exe` becomes `data/` on the
     server. It holds the events, the indexed faces, thumbnails and the face models. It also
     holds the JPEG copies of any HEIC photos, so the server needs no conversion and serves
     them as they are.

   Use a tool that keeps file dates, such as WinSCP or `rsync -a`. If the dates change, a
   later **Rescan folder** would index every photo again.
3. On the server: `sudo chown -R 1000:1000 data`, then `docker compose up -d --build --wait`.
   The ports come from `docker-compose.yml`, so a different **Port** saved on your PC does
   not matter.
4. Open the dashboard through the SSH tunnel and log in with the **same admin password** as
   on your PC.
5. Open the event, go to its **Settings** tab, change **Photo folder** to `/photos` (or
   `/photos/<subfolder>`) and save. The photos are found under the new folder; nothing is
   indexed again.
6. Start the public link on the server. Remember that the link is new, so send it again.

---

## Tuning the matching

Each event has a **Matching strictness** slider (event **Settings** tab). Move it left if
guests miss photos they are in; move it right if they see photos of other people. Guests can
also nudge it a little themselves with "show more / fewer".

### Check the matching on your own photos

**Do this before you send the link.** The default strictness (0.30) was chosen on small
tests: 3000 pairs of faces from a public dataset and a sample event of 357 faces, where it
returned no wrong photos. That does not mean a real event gets none. A guest's selfie is
compared with every face in your event, often tens of thousands, and engagement guests are
often relatives who look alike. Expect a few wrong photos at the end of some guests' lists,
more on a big event and when a guest taps "show more". With **All photos** off, this also
decides how strictly guests are kept to their own photos. Only a test on your own photos
tells you how many to expect. Details: [docs/eval-baseline.md](docs/eval-baseline.md).

The built-in check measures, for a range of strictness values, how many of each person's
photos are found and how many wrong photos come back. It takes about an hour, most of it
labelling.

1. **Copy (don't move) a few hundred photos** from the event into a new folder, for example
   `C:\KeepsakeEval\photos`. Mix close-ups, groups and photos with people in the
   background.
2. **Pick 5 or more people** who appear in those photos, **including at least two relatives**
   (siblings, or a parent and child): look-alikes are where wrong matches come from. Take a
   phone selfie of each, the way guests will, and put them in `C:\KeepsakeEval\selfies`.
3. **List every photo each person is in**, in `C:\KeepsakeEval\labels.json`. Be thorough:
   a photo you forget to list counts as a wrong match in the results.

   ```json
   {
     "people": [
       { "name": "Priya", "selfie": "selfies/priya.jpg",
         "photos": ["ceremony/IMG_0012.jpg", "party/IMG_0450.jpg"] },
       { "name": "Sam", "selfie": "selfies/sam.jpg",
         "photos": ["ceremony/IMG_0013.jpg"] }
     ]
   }
   ```

   Selfie paths are relative to the folder `labels.json` is in. Photo paths are relative to
   the photo folder (`C:\KeepsakeEval\photos` here), with `/` between folders.
4. Open a terminal in the Keepsake folder (type `cmd` in the File Explorer address bar
   and press Enter) and run (Keepsake must have downloaded its models once):

   ```
   photofinder.exe eval folder --photos "C:\KeepsakeEval\photos" --labels "C:\KeepsakeEval\labels.json"
   ```

   Options: `--thresholds 0.20:0.60:0.02` (the values to try), `--provider cpu|directml|both`
   (which engine to time, default both), `--out results.json` (also save the numbers).
5. Read the table. `recall+exp` is the share of each person's photos that guests actually
   get (1.000 = all of them); `false (+exp)` is how many wrong photos come back per person.
   If a strictness value shows wrong photos, check whether they are really wrong or just
   missing from `labels.json`.
6. Choose the highest threshold that still has a recall you are happy with, and set the
   event's **Matching strictness** slider to it. Missing photos annoys guests more than a
   few extra ones. Remember that "show more" lets a guest go 0.06 below the slider, and that
   a full event has many more faces than your test folder, so leave some margin.

`photofinder.exe eval lfw …` runs the same check on the public LFW face dataset; it is a
sanity check for developers.

---

## Model licence

The Keepsake code is MIT licensed (see [LICENSE](LICENSE)). The face models are not.

Keepsake uses the InsightFace **SCRFD** face detector and **ArcFace (glintr100)** face
recogniser from the `antelopev2` model pack. The app downloads them on first run.

**These model weights are licensed for non-commercial use only.** That covers personal events
such as your own engagement or a family wedding. Using Keepsake for paid work (for
example, as a photographer delivering client galleries) needs a different pair of models
with a commercial-friendly licence, such as **YuNet + SFace** from the OpenCV Zoo. That swap
isn't built in.

**The extra photo analysis models** are downloaded only if you turn **Extra photo analysis**
on, and they have their own terms:

- InsightFace **2d106det** (eye contours): non-commercial research use only, the same terms
  as the face models above.
- **eDifFIQA(T)** from the OpenCV Zoo (face quality): CC-BY-4.0.
- **HSEmotion EfficientNet-B0** (smiles): the library's code is Apache-2.0, but the weights
  come with no licence of their own and were trained on AffectNet, a dataset offered for
  research use only.

So the extra analysis, like the face models, is for personal, non-commercial events. Sources,
pinned versions and the full terms are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Keepsake's Windows build also includes Microsoft's `DirectML.dll` and the Visual C++
runtime files (`MSVCP140*.dll`, `VCRUNTIME140*.dll`), which Microsoft allows applications to
ship.

**Third-party licences.** HEIC support uses libheif and libde265 (both LGPL-3.0). The Windows
download ships them as `heif.dll` and `libde265.dll`, with their licence texts in `licenses\`.
The Docker image uses Debian's packages, which also bring an AV1 decoder plugin (dav1d);
Keepsake still doesn't read AVIF. HEVC, the codec inside HEIC, is covered by patents that
these licences don't grant. Versions, sources and how to replace the libraries are in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), which also ships in the Windows zip and the
Docker image.

---

## Troubleshooting

**The black window flashes and closes straight away.**
Something stopped Keepsake from starting, and the window closed before you could read why.
Open the Keepsake folder, click the address bar, type `cmd` and press Enter. In the window
that opens, type `photofinder.exe` and press Enter. The message stays on screen.
If Windows instead says a `.dll` file was not found, the files were separated: unzip the
whole download again and keep every file in the same folder as `photofinder.exe`.

**"Port 8470 is already in use".**
Another program (or a second copy of Keepsake) is using the port. Close the other copy, or
start Keepsake on different ports from a terminal in its folder:

```
photofinder.exe --port 8480
```

The dashboard is then at <http://localhost:8480/admin/> and guests use port 8481. To make it
permanent, change **Port** under **Settings** and restart Keepsake. Keepsake always
uses two ports next to each other: the dashboard port and that number plus one.

**Indexing is slow / the graphics card isn't used (DirectML falls back to CPU).**
On Windows, Keepsake tries the graphics card first (DirectML). If the card or its driver
can't run the models, Keepsake quietly switches to the CPU. Everything still works; it is
just slower. **Settings > Face recognition** shows what it is currently running on.
To fix it:
- Update your graphics driver from AMD, NVIDIA or Intel.
- On a laptop with two graphics chips, Keepsake uses the main display adapter, which may
  be the slower built-in one.
- If the graphics card causes problems, turn off **Use the graphics card (DirectML)** and
  restart Keepsake to always use the CPU.

**iPhone (HEIC) photos.**
Keepsake reads HEIC/HEIF photos and makes a full-size JPEG copy of each one while it indexes,
in `data\cache\<event>\full\`. Guests see and download the JPEG, named like `IMG_1234.jpg`.
Keepsake never changes the files in your photo folder. The copies need disk space: plan for
about twice the size of your HEIC files. Marking a HEIC photo "Not shared" works as for any
other photo. Camera RAW files and AVIF photos are still skipped. A HEIC that can't be read
is listed under the event's Indexing tab, like any other damaged file. Some HEIF files from
other cameras (for example Canon .HIF photos shot in HDR) carry no ICC colour profile, so their
JPEG copies can look flatter than they did on the camera.

**"Face models are still loading" for a long time.**
The first run downloads about 280 MB. Check the internet connection; the dashboard shows the
progress and any error. Restart Keepsake to try again.

**The public link won't start.**
Check the internet connection. Some company or school networks block Cloudflare tunnels; try
another network. Antivirus software sometimes blocks the downloaded `cloudflared.exe`
(in `data\bin`).

**Guests say the page is closed or locked.** Check the event status in the event's
**Settings** tab.

**A guest sees "Your download is already running".** On the free public link each guest can
download one zip at a time. They should wait for the first zip to finish, then try again.

**I forgot the admin password.** Close Keepsake, move `data\photofinder.db` somewhere safe
and start again. This starts from scratch: you set a new password and recreate the events
(the photos themselves are not affected, and indexing has to run again).

---

## Command-line options

Double-clicking needs none of these. They also work as environment variables (shown in
brackets), which is how the Docker image sets them.

| Option | What it does |
|---|---|
| `--port N` (`PHOTOFINDER_PORT`) | Dashboard port; guests use N + 1. Default: the saved setting, else 8470. |
| `--data-dir DIR` (`PHOTOFINDER_DATA_DIR`) | Where the database, models and thumbnails go. Default: `data` next to the program. |
| `--models-dir DIR` (`PHOTOFINDER_MODELS_DIR`) | Where the face models are. Default: `<data dir>\models`. |
| `--bind IP` (`PHOTOFINDER_BIND`) | Network address to listen on. Default `127.0.0.1` (this computer only). |
| `--no-open` | Don't open the dashboard in a browser on start. |
| `--version`, `--help` | Show the version or all options. |
| `formats` | Show which photo formats this copy can read, for example `HEIC: yes (libheif 1.23.5, decoder libde265)`, then exit. |

## Building from source

Needs Rust (stable, via rustup, with the MSVC build tools on Windows) and Node.js 22
(or 20.19+).

```powershell
pwsh scripts/build.ps1      # web front ends, then target\release\photofinder.exe
pwsh scripts/package.ps1    # build.ps1, then dist\photofinder-windows-x64\ and a .zip of it
```

The web front ends are compiled into the program, so build the web part first (the scripts
do). The Docker image builds everything itself: `docker build -f docker/Dockerfile -t
photofinder:dev .`

HEIC support needs libheif and its HEVC decoder, libde265:

- **Windows:** run `pwsh scripts/setup-libheif.ps1` once. It clones vcpkg (tag `2026.10.16`)
  into `%LOCALAPPDATA%\keepsake\vcpkg`, installs `libheif[core]:x64-windows` and sets
  `VCPKG_ROOT` for your user. Open a new shell afterwards. `build.ps1` copies `heif.dll` and
  `libde265.dll` next to the exe, and `package.ps1` puts them in the zip.
- **Debian or Ubuntu:** `sudo apt-get install --no-install-recommends libheif-dev libheif-plugin-libde265 pkg-config`.
- **Without HEIC:** `cargo build --release -p photofinder --no-default-features`, or
  `pwsh scripts/build.ps1 -NoHeic` and `pwsh scripts/package.ps1 -NoHeic`. That build lists
  each HEIC photo under the Indexing tab as unreadable.

`photofinder formats` shows what a build can read.
