# Keepsake smoke test

Run on the owner's Windows PC with a desktop browser. No webcam is needed: always use "Upload a photo instead".
Report pass/fail per step, with a screenshot for every failure.

## Facts
- App: C:\Users\arnav\orca\projects\PhotoAI\dist\photofinder-windows-x64\photofinder.exe
- Data folder for this test: C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-data (delete it before starting)
- Sample photos (293): C:\Users\arnav\orca\projects\PhotoAI\assets\sample-event\photos
  (293 files counting the subfolders `distractors` (100) and `group` (1); File Explorer shows 192 photos and 2 folders at the top level.
  Count them with `(Get-ChildItem -Recurse -File "<Sample photos>").Count`.)
- Selfie 1: C:\Users\arnav\orca\projects\PhotoAI\assets\sample-event\selfies\George_W_Bush.jpg (he is in 24 photos)
- Selfie 2: C:\Users\arnav\orca\projects\PhotoAI\assets\sample-event\selfies\Serena_Williams.jpg (she is in 24 photos)
- Admin password to set: smoke-admin-1      Event password: rose-garden
- Ports: dashboard http://localhost:8470/admin/, guests http://localhost:8471/e/sample-engagement/
- Reference run (2026-12-06, this PC): models ready about 40 s after the first start, indexing 7 s on DirectML,
  result "Done · 293 photos · 357 faces", public link up in 6 s and loading 4 s later. Both selfies found 24 of 24, nobody else.
- iPhone photos for section H: C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-heic (not in the repo; make it yourself,
  see H0). A second folder C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-heic-timing holds the H11 photos.
- HEIC timing (H11, fill in): JPEG ___ photos/s, HEIC ___ photos/s, measured on ____ (date), provider ____.

## 0. Start
0.1 In PowerShell:
    `Remove-Item -Recurse -Force C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-data -ErrorAction SilentlyContinue`
    then `& "C:\Users\arnav\orca\projects\PhotoAI\dist\photofinder-windows-x64\photofinder.exe" --data-dir "C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-data"`.
    Expect: the console prints `Admin:  http://localhost:8470/admin/` (also `Guests:`, `Data:` and "Close this window or press Ctrl+C to stop.")
    and the default browser opens that page. If no browser opens, open http://localhost:8470/admin/ yourself and note it.
    Keep this console open: A13 and A15 press Ctrl+C in it.

## A. Owner dashboard (part 1)
A1  The page says "Set an admin password". Type smoke-admin-1 in both fields ("Password" and "Type it again") and click
    "Save and continue". Expect: the dashboard with an Events screen (top bar: Events, Live now, Access log, Settings, Log out).
A2  If a "Downloading face models…" banner shows (with a progress bar and an "n / m MB" figure), wait until it disappears
    (first run only, about 280 MB; it may read "Loading face models…" for a few seconds at the end). Then open Settings (top bar)
    and read the hint under "Use the graphics card (DirectML)": "Currently running on: <provider>". Record the provider
    (`directml` or `cpu`; the reference run's console said "face models loaded on DirectML"), then click Events.
A3  In the "Create an event" form on the right: Event name `Sample Engagement`, "Photo folder on this computer" = the Sample photos
    path, "Guest password" `rose-garden`, click "Create event".
    Expect: an event card "Sample Engagement" reading "Not indexed yet" and `/e/sample-engagement/`.
A4  Click the card. On the Indexing tab click "Start indexing".
    Expect: "Looking for photos in the folder…", then "n / 293 photos · n faces · … left" with a progress bar, and it ends at
    "Done · 293 photos · 357 faces" (the face count may differ slightly on another PC) with no "… couldn't be read" link.
    Record how long it took (reference run: 7 s).
A5  Sharing tab, click "Start public link". The first time it may say "Getting ready (first time only: downloading the Cloudflare
    connector)…" and then "Starting the public link…".
    Expect: within about 30 s (allow 2 min the first time) a link like https://<words>.trycloudflare.com/e/sample-engagement/,
    a QR code, and an "Invite guests" box. Click "Copy link": the button briefly reads "Copied!".
    Write the link down: G1 and A11 use it.

## G. Guest (new private/incognito window, Ctrl+Shift+N; keep the admin window open)
G1  Open the public link from A5. Expect: a page with the heading "Sample Engagement" (tab title too),
    "See the photos from the celebration. Yours are picked out for you.", and the fields "Your name"
    and "Event password" (no phone or email: a new event does not ask) with a "View photos" button.
    (If the tunnel link does not load on this network after 60 s, use http://localhost:8471/e/sample-engagement/ and say so in the report.)
G2  Name `Smoke Tester`, password `wrong`, click "View photos". Expect: "That password isn't right."
G3  Password `rose-garden`, click "View photos". Expect: "Take a selfie to find your photos".
G4  Click "Upload a photo instead". In the Windows file dialog, paste the Selfie 1 path into "File name" and press Enter.
    Expect: "Finding your photos…" (it can be very brief) and then the "Your photos" tab with a grid.
G5  Expect: the line under the tabs reads "24 photos" (at least 20 passes), nearly all of the same grey-haired man in a suit
    (at most 2 of anyone else; the reference run had none).
G6  Click "Show more": the count stays the same or grows. Click "Show fewer" twice: it stays the same or shrinks (compared with
    before "Show more"). Click "Show more" once more to get back to the default; the count is the G5 number again.
    (On this sample all four clicks keep 24.)
G7  Open "All photos". Expect: many different people; the count reads "293 photos"; scrolling down keeps loading more
    (60 at a time) until all 293 are shown.
G8  Open "Your photos" and click any photo. Expect: a full-screen view with "n of 24" at the top; the arrows at the left and right
    edges (or the Left/Right keys) change the photo; the download icon at the top right saves a .jpg (named like
    George_W_Bush_0015.jpg) to Downloads; the X at the top left (or Esc) returns to the grid.
G9  On "Your photos" click "Select" (top right), click 6 photos ("6 selected"), click "Download selected (6)".
    Expect: the notice "Preparing 6 photos. Look for the ZIP in Downloads." and sample-engagement-photos.zip in Downloads;
    opening it shows 6 .jpg files.
G10 Click "Select" again, then "Select all". Expect: "24 selected", equal to the number of your photos. Click "Cancel" (top right).
G11 Click "Not you? Retake selfie", then "Upload a photo instead" and choose Selfie 2.
    Expect: the grid now shows a woman tennis player (often in a pink headband), "24 photos" (at least 18 passes).
G12 Reload the page (F5). Expect: still on "Your photos" with her 24 photos; no password or selfie prompt.

## A. Owner dashboard (part 2; guest window still open)
A6  Click "Live now". Expect: a row "Smoke Tester" with event "Sample Engagement", a device such as "Windows · Chrome"
    (or "Windows · Edge", matching the guest browser), a country code or "—" under Where, "Their photos" under Doing,
    last seen "just now" or a few seconds ago; and the "Upload speed in use" card shows a bandwidth figure (for example 0.3 KB/s).
A7  Click "Access log". Expect a list of names: "Smoke Tester" and "Failed passwords", with no activity shown.
    Open "Smoke Tester": a table of that guest's activity appears under the name. Click "Timeline". Expect rows for: "Wrong password (typed name: Smoke Tester)", "Entered the event",
    two "Searched with a selfie · 24 matches", at least one "Viewed photo #n", one "Downloaded photo #n",
    and "Downloaded 6 photos as a zip".
    Type `smoke` in "Search guests" and tick "Hide failed passwords": only that guest's rows remain.
    Click "Export CSV": photofinder-log.csv downloads; its first line is `time,event,guest,phone,email,kind,detail,ip,country,device`.
    Clear the search and untick "Hide failed passwords".
A8  Events → Sample Engagement → Settings tab: untick 'Show the "All photos" tab' (a "Saved" notice shows). Reload the guest window:
    the "All photos" tab is gone. Tick it again.
    Set "Downloads" to "No downloads (view only)". Reload the guest window: no "Select" button, and the full-screen view has no
    download icon. Set "Downloads" back to "Original photos (full quality)".

## X. Choosing what guests see (guest window open on "All photos")
X1  Guest window: press F12, right-click the first photo in "All photos" and choose "Inspect". In the Elements panel the
    `<button>` just above the highlighted `<img>` carries `data-photo-id="<n>"`: note n. (The image's own address is a `blob:`
    address, which is no use here.) Close DevTools, open a new tab in the same private window and type the guest page's address
    followed by `api/photos/<n>/thumb`, for example http://localhost:8471/e/sample-engagement/api/photos/<n>/thumb (on the public
    link, its origin instead). Expect: that photo's thumbnail. Keep that tab.
    Dashboard: Events → Sample Engagement → Photos tab. Expect: a grid of thumbnails, "293 photos",
    a filter ("All photos"), a folder list with `distractors (100, 0 not shared)` and `group (1, 0 not shared)`.
X2  Click the share toggle in the corner of the first thumbnail. Expect: it dims with a "Not shared" badge, the line reads
    "293 photos · 1 not shared", and "1 photo is no longer shared." Do NOT reload the guest window: within 20 s the first
    photo disappears from "All photos" and the count reads "292 photos".
X3  Reload the thumbnail tab from X1 (the address you typed, ending in /api/photos/<n>/thumb) with Ctrl+F5.
    Expect: `{"error":"not_found","message":"Not found.",...}`. Change the number in its address to 99999999: exactly the same
    text. (A plain F5 may show the copy the browser saved earlier; that is expected.)
X4  Dashboard: click the 2nd thumbnail, then Shift+click the 5th. Expect: "4 selected". Click "Don't share selected (4)".
    Expect: "293 photos · 5 not shared". Set the filter to "Not shared": exactly 5 thumbnails. Click "Select all on this page",
    then "Share selected again (5)". Expect: "Every photo is shared with guests." and "293 photos". Set the filter back to "All photos".
X5  Choose `distractors` in the folder list, click "Don't share this folder". Expect: "100 photos are no longer shared."
    Reload the guest window: "All photos" reads "193 photos". Guest: "Select" → "Select all" → "Download selected": the zip
    holds 193 files and none from `distractors/`.
X6  Guest: "Your photos" still reads 24 photos (Selfie 2's photos are not in `distractors`). Dashboard: set the folder list to
    "Every folder", page forward to a file named Serena_Williams_… (hover a thumbnail to read its name), toggle it to not shared.
    Reload the guest: "Your photos" reads 23. Toggle it back: 24 after a reload.
X7  Settings tab → Cover photo: the picker shows no photo from `distractors`. Pick any photo ("Cover set"). Photos tab: toggle
    that same photo to not shared. Expect: the status line ends "The cover photo was one of them, so this event has no cover now."
    Open the guest link in a second private window: no cover image above the event name. Toggle the photo back to shared.
X8  Leave `distractors` not shared for A13.

## T. Tunnel budget (guest window on the public link from A5, which is still running)
T1  Guest window: press F12. On the Application tab, open "Cache storage" and delete every `keepsake-thumbs-v1:…` entry
    (right-click > Delete), so the page has no thumbnails stored. Switch to the Network tab, type `thumbs` in its filter box
    and reload the page (F5). Expect: the first screen of photos arrives with one `thumbs?ids=…` request, and the grid fills in.
T2  Reload again (F5). Expect: the grid fills in with no `thumbs?ids=` request at all (the thumbnails come from the browser's
    own store).
T3  Change the Network filter to `preview` and click a photo. Expect: one `preview` request, then a second one (the next photo,
    fetched in the background) that starts only after the first has finished: in the Waterfall column its bar begins where the
    first one's ends. Close the photo and DevTools.
T4  Dashboard: click "Live now". Expect: a "Requests your PC is answering" card reading `n right now` (n is small, often 0)
    above "Highest in the last minute: m."

## R. Rebuild thumbnails (guest window still open)
R1  Find the event's number: `Get-ChildItem C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-data\cache` (the newest folder).
    Record the thumbnails' total size:
    `(Get-ChildItem C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-data\cache\<n>\thumb | Measure-Object Length -Sum).Sum`
R2  Dashboard: Events → Sample Engagement → Indexing tab, click "Rebuild thumbnails", then "Rebuild" in the
    "Rebuild thumbnails?" dialog. Expect: a line "Rebuilding thumbnails… n of 293" that counts up and ends at
    "Thumbnails rebuilt · 293 photos". While it runs, use the guest window: scroll "All photos", open a photo and close it.
    Expect: the photos keep showing and nothing in the guest window breaks.
R3  Guest window: press F12, open the Network tab and reload the page (F5). Expect: the `thumbs?ids=…` requests end in `&v=1`,
    and clicking a photo requests `…/preview?v=1`. Close the photo and DevTools.
R4  Run the R1 size command again. Expect: a smaller total than in R1.

A9  Guests tab: click "Revoke" on the "Smoke Tester" row (it then shows "Revoked"). Reload the guest window.
    Expect: the name and password page.
A10 Settings tab, "Password and removal" card: click "Change password", type `lily-pond` in "New guest password", click
    "Change password" (a "Password changed" notice shows). In the guest window, name `Smoke Tester`: `rose-garden` is refused
    ("That password isn't right.") and `lily-pond` is accepted (the selfie page shows: a revoked guest comes back as a new guest).
A11 Open http://localhost:8471/admin/ and <public link origin>/admin/ (for example https://<words>.trycloudflare.com/admin/).
    Expect for both: a 404 page whose text is `{"error":"not_found","message":"Not found.",...}`.
A12 Sharing tab: "Stop public link". Expect: the button turns back into "Start public link", and reloading the public link shows a
    Cloudflare error or "can't reach this page" within about 10 s.
A13 Press Ctrl+C in the console. Expect: the console returns to the prompt and http://localhost:8470/admin/ no longer loads.
    Start the app again with the same command (without deleting the data folder). If asked, log in with smoke-admin-1
    (in the reference run the dashboard session survived the restart, so no login was asked).
    Expect: the event card reads "293 photos · 357 faces · 2 guests"; its Indexing tab shows "293 photos · 357 faces" and a
    "Rescan folder" button, with no progress bar (no re-indexing).
    Expect also: the Photos tab still reads "293 photos · 100 not shared". Click "Rescan folder" on the Indexing tab and wait
    for it to finish: still "100 not shared", and the guest's "All photos" still reads "193 photos" (after A10 the guest
    window is on the selfie page: upload Selfie 2 first). Then choose `distractors`, click "Share this folder again", and
    "Share again" in the "Share this folder again?" dialog, which reads "This shares all 100 photos in "distractors" with
    guests." ("293 photos").
    Sharing tab: "Start public link". Expect: a different link and the notice "Your public link changed since you last shared it.
    Re-share the new link." Then click "Stop public link".
A14 Settings tab: "Delete event", and "Delete event" again in the "Delete "Sample Engagement"?" dialog.
    Expect: back on Events with "No events yet"; the Sample photos folder still contains 293 files (count command in Facts).

## H. iPhone photos (HEIC; the app is still running after A14)
H0  Copy two real iPhone photos (`.HEIC`) from a phone into the smoke-heic folder (Facts): one taken upright (portrait),
    one landscape. Make a copy of the landscape one in the same folder and rename the copy's extension to `.jpg`, so
    `IMG_0001.HEIC` gets a twin `IMG_0001.jpg` that is really HEIC. Record the folder before indexing:
    `Get-ChildItem -Recurse -File "<smoke-heic>" | Select-Object Name,Length,LastWriteTime | Format-Table | Out-File $env:TEMP\heic-before.txt`
H1  Events: create an event `HEIC Test`, photo folder = the smoke-heic folder, guest password `rose-garden`. Indexing tab:
    "Start indexing". Expect: "Done · 3 photos · n faces" with no "… couldn't be read" link. Photos tab: all three thumbnails
    are upright (the portrait one is taller than wide).
H2  Sharing tab: "Start public link" (or use http://localhost:8471/e/heic-test/). In a private window enter with `rose-garden`,
    upload Selfie 1 (it matches nobody here), then open "All photos" and click each photo. Expect: every preview is upright and
    the colours match the photo on the phone (not washed out).
H3  Click the download icon on the portrait photo. Expect: a file named `IMG_xxxx.jpg` (the HEIC's name with `.jpg`) in
    Downloads. It opens in Windows Photos, upright. Right-click > Properties > Details: "Date taken" is when the photo was taken.
H4  "Select" > "Select all" > "Download selected (3)". Expect three separate JPEGs. Check that each opens upright.
H5  Run the H0 command again with `heic-after.txt`, then
    `Compare-Object (Get-Content $env:TEMP\heic-before.txt) (Get-Content $env:TEMP\heic-after.txt)`.
    Expect: no output (same files, sizes and dates; Keepsake wrote nothing into the photo folder).
H6  Find the event's number: `Get-ChildItem C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-data\cache` (the newest folder).
    Expect: `cache\<n>\full\` holds three `.jpg` files. Indexing tab: "Rescan folder". Expect: it finishes at once with
    "3 photos" and no progress bar counting through the photos (nothing is indexed again), and `full\` still holds the same three
    files (same names and dates).
H7  Delete the `full` folder, then "Rescan folder". Expect: the three photos are indexed again and `full\` holds three new
    `.jpg` files (new names: the photo numbers change). The guest still downloads JPEGs after a reload.
H8  Delete the portrait `.HEIC` from the smoke-heic folder, then "Rescan folder". Expect: "2 photos", and `full\` holds two files.
H9  Photos tab: click the eye on `IMG_0001.HEIC` ("Not shared"). Replace that file in the smoke-heic folder with another
    iPhone photo under the same name. "Rescan folder". Expect: the Photos tab still shows `IMG_0001.HEIC` as "Not shared"
    and the guest's "All photos" leaves it out after a reload. Then Settings tab: "Delete event".
H10 Copy `C:\Users\arnav\orca\projects\PhotoAI\dist\photofinder-windows-x64.zip` to a PC without Visual Studio (or the vcpkg
    folder), unzip it and run `.\photofinder.exe formats` in that folder.
    Expect: `JPEG, PNG: yes` and `HEIC: yes (libheif 1.23.5, decoder libde265)`, exit code 0 (`$LASTEXITCODE`).
H11 Timing. Put 20 iPhone HEICs in `smoke-heic-timing\heic` and the same 20 photos saved as JPEG (similar pixel count and file
    size) in `smoke-heic-timing\jpeg`. Create one event per folder and time "Start indexing" to "Done" for each.
    Write both rates (photos per second) into the Facts block. Delete both events.

## P. Phase 1: link expiry, guest uploads, photo analysis
A separate run with its own data folder and a copy of the sample photos (Keepsake must not write into the real
sample folder, and P4 adds files to the copy). The browser tests in `web/e2e/tests/suite-phase1.spec.ts` cover the
same flows; this section is the check by eye.

Facts for this section:
- App: `target\release\photofinder.exe` (build with `pwsh scripts/build.ps1`).
- Data folder: C:\Users\arnav\orca\projects\PhotoAI\dist\phase1-data (delete it before starting).
- Photo folder: C:\Users\arnav\orca\projects\PhotoAI\dist\phase1-photos, a copy of the Sample photos made with
  `robocopy "<Sample photos>" "<phase1-photos>" /E /COPY:DAT /DCOPY:T` (keeps the file dates, which decide bursts).
- Upload test files: C:\Users\arnav\orca\projects\PhotoAI\assets\samples\t1.jpg and Tom_Hanks_54745.png, plus a
  text file renamed to `.jpg`: `Set-Content $env:TEMP\notes.jpg "not a photo"`.
- The sample photos alone make no bursts at the default Cleanup strictness (Normal): they have no EXIF times, and
  photos with file times form a burst only when they are near copies. Measured with real models on 2026-12-08
  (`cargo test -p pf-eval --release --test sample_bursts -- --ignored --nocapture`); P4's copies make the one burst.
- Guest window: a phone-sized window (Chrome DevTools device toolbar, iPhone 12 Pro, 390 x 844).

P0  Start: `& target\release\photofinder.exe --data-dir C:\Users\arnav\orca\projects\PhotoAI\dist\phase1-data`.
    Set the admin password, create an event `Phase One` with the phase1-photos folder and password `rose-garden`,
    index it ("Done · 293 photos · …"). In the guest window enter as `Phase Tester` and upload Selfie 1.
    Record the photo folder's file list:
    `Get-ChildItem -Recurse -File "<phase1-photos>" | Select-Object FullName,Length,LastWriteTime | Format-Table | Out-File $env:TEMP\p1-before.txt`
P1  Event settings. Event settings tab. For each control below, change it and read the note beside it, then reload
    the page (F5) and open the tab again: every value reads back as saved.
    - Access: "Link works until" (a date next year; note "Link end saved."), "Downloads close at" (a day earlier;
      "Download end saved."). Click into the year of "Link works until" and type a new year digit by digit: only the
      full year is saved (after a reload the field shows the year typed, not 0002 or 0203).
    - Photo analysis: "Background faces" slider ("Background faces saved."), "Cleanup strictness" ("Cleanup
      strictness saved.").
    - Guest uploads: tick "Guests can add photos" ("Guests can now add photos."); then "Uploads per guest",
      "Max upload size (MB)" (type a value and press Tab) and "Uploads open until".
    Refused values: set "Downloads close at" later than "Link works until". Expect: "Not saved. Downloads can't close
    after the link does." and the field goes back. Type 0 in "Uploads per guest" and press Tab. Expect: "Not saved.
    Uploads per guest must be between 1 and 500."
    Put everything back: "Clear" on all three times, Uploads per guest 50, Max upload size 40. Leave "Guests can add
    photos" ticked for P3.
P2  Expiry. Set "Link works until" to two minutes from now. Keep the guest window open on "All photos" and do not
    reload it. Expect: within about 15 s of that time passing (one heartbeat), the guest page changes by itself to
    "This album closed on <today's date>." Events list: the card reads "Closed" (before the time it read "Closes in
    under an hour"). Click "Clear" next to "Link works until" ("The link no longer closes."). Reload the guest window.
    Expect: the gallery again, with no password asked.
    Set "Downloads close at" to a minute ago. Reload the guest window. Expect: "Downloads for this album have closed.",
    no "Select" button and no download icon in the full-screen view. Click "Clear" ("Downloads now close with the
    link.") and reload: the download controls are back.
P3  Uploads. Guest window: Tap Upload in the phone bar. Check the remaining allowance, formats and file size limit. Choose photos: t1.jpg, Tom_Hanks_54745.png and notes.jpg (all three at once
    if the file dialog allows, else one by one). Expect: notes.jpg reads "Only JPEG and PNG photos can be added." and
    is never sent (DevTools Network: two POST requests to `uploads`, not three); the other two read "Received · Pending approval";
    "2 of 50 added." and "1 photo was not added.". Click "Done".
    Dashboard: reload the event. Expect: the "Uploads" tab shows a badge "2". Open it: two photos with the guest's
    name, file name and size. Select t1.jpg, click "Approve" ("Approved. They appear in the album once indexed."). Select
    the PNG, click "Reject", then "Reject" in the dialog ("1 photo rejected."). Expect: "No photos are waiting.", no
    badge.
    Guest window: reload, "All photos" reads "294 photos" within about 30 s, and the new photo opens full screen.
    "Add your photos" now reads "1 of 50 added." (the rejected photo no longer counts).
    Dashboard Photos tab: the folder list has a "Guest uploads" entry holding that photo.
    Run the P0 command again with `p1-after.txt`, then
    `Compare-Object (Get-Content $env:TEMP\p1-before.txt) (Get-Content $env:TEMP\p1-after.txt)`. Expect: no output.
    Uploads tab, Show "Approved": type an existing empty folder (for example `C:\Temp\p1-export`) in "Folder on this
    computer" and click "Export guest uploads". Expect: "Copied 1, skipped 0 already there." and
    `C:\Temp\p1-export\Guest uploads\Phase Tester\` holds the photo. Export again: "Copied 0, skipped 1 already there."
P4  Analysis. Copy one photo three times into a new subfolder, 1 s apart:
    `New-Item -ItemType Directory "<phase1-photos>\burst"; 1..3 | % { $f = "<phase1-photos>\burst\frame-$_.jpg";
    Copy-Item "<phase1-photos>\George_W_Bush_0002.jpg" $f; (Get-Item $f).LastWriteTime = (Get-Date '2021-06-05 14:00').AddSeconds($_) }`
    Indexing tab: "Rescan folder". Expect: it ends at "Done" and the Photos tab's folder list has `burst (3, 0 not shared)`.
    Settings (top bar): tick "Extra photo analysis". Expect: "Downloading… n of 28 MB" (first time only), then
    "On. Photos indexed earlier need Analyse photos on the event's Indexing tab."
    Event > Indexing tab: "Analyse photos". Expect: "Analysing photos… n of 297" counting up, ending at
    "Analysed 297, skipped 0."
    Photos tab: Show "In a burst". Expect: 3 photos (P4's copies; the sample photos make none, see Facts). Write down
    the number if it differs.
    Open the "Analysis" panel of ten photos, including `group\t1.jpg`, `burst\frame-1.jpg` and the uploaded photo.
    Expect for each: a box sits on every face; boxes of faces in the background are dashed; a face row per box; the
    "Eyes" column reads "Open" on clearly open eyes and "Can't tell" on a face turned well to the side; on "Main" faces
    "Eye opening", "Quality" and "Smile" show numbers, not "not measured". For `burst\frame-1.jpg`: "Its burst" shows three frames and
    exactly one is marked "Best"; clicking another frame shows that photo.
P5  Own photos (only if the owner offers some). Put one photo with a known blink and one with a known blurry face in
    the photo folder, rescan, and open their Analysis panels. Expect: the blink reads "Closed" in "Eyes" and the blurry
    face has a low "Sharpness" (well under 120). Write the "Eye opening" (`eye_ratio`) and "Sharpness" (`blur`) values
    you see into the checkpoint notes.
P6  Tunnel budget. Sharing tab: "Start public link". Open the link on four phones (or four private windows), enter,
    and have each add 5 photos at the same time. Dashboard "Live now": the "Requests your PC is answering" card stays
    well under 150 the whole time (each upload holds one request; at most four are received at once).
    Stop the public link.

## Q. Phase 2: people, links, family views, cleanup
A separate run with its own data folder and a copy of the sample photos, plus three small sets that give each check one
expected result. The browser tests in `web/e2e/tests/suite-phase2.spec.ts` seed the same sets and cover the same flows;
this section is the check by eye. These are the Task 26 checkpoint checks.

Facts for this section:
- App: `target\release\photofinder.exe` (build with `pwsh scripts/build.ps1`).
- Data folder: C:\Users\arnav\orca\projects\PhotoAI\dist\phase2-data (delete it before starting).
- Photo folder: C:\Users\arnav\orca\projects\PhotoAI\dist\phase2-photos, a copy of the Sample photos made with
  `robocopy "<Sample photos>" "<phase2-photos>" /E /COPY:DAT /DCOPY:T`, then, in PowerShell 7 from that folder:
  - the burst trio (as P4): `New-Item -ItemType Directory 00-burst; 1..3 | % { $f = "00-burst\frame-$_.jpg";
    Copy-Item George_W_Bush_0002.jpg $f; (Get-Item $f).LastWriteTime = (Get-Date '2021-06-05 14:00').AddSeconds($_) }`.
    The folder name sorts first, so the burst is the first tile in All photos.
  - two photos of Tony Blair and Gerhard Schroeder side by side, which make a family once the couple is marked:
    `Add-Type -AssemblyName System.Drawing; New-Item -ItemType Directory family; foreach ($n in 2, 3) {
    $a = [Drawing.Image]::FromFile("$PWD\Tony_Blair_000$n.jpg"); $b = [Drawing.Image]::FromFile("$PWD\Gerhard_Schroeder_000$n.jpg");
    $c = [Drawing.Bitmap]::new($a.Width + $b.Width, [Math]::Max($a.Height, $b.Height)); $g = [Drawing.Graphics]::FromImage($c);
    $g.DrawImage($a, 0, 0); $g.DrawImage($b, $a.Width, 0); $c.Save("$PWD\family\together-$($n - 1).jpg", [Drawing.Imaging.ImageFormat]::Jpeg);
    $g.Dispose(); $c.Dispose(); $a.Dispose(); $b.Dispose(); (Get-Item "family\together-$($n - 1).jpg").LastWriteTime = (Get-Date "2020-0$n-01 12:00") }`
  - one blurred copy, which "Collapse and hide bad shots" hides: open `Ariel_Sharon_0004.jpg` in any editor, apply a
    Gaussian blur of radius 5, save it as `blurred\Ariel_Sharon_0004.jpg` and set its date apart:
    `(Get-Item blurred\Ariel_Sharon_0004.jpg).LastWriteTime = Get-Date '2019-01-01 12:00'`. Its Analysis panel should
    show a Sharpness under 25; blur it more if not.
  The folder then holds 299 photos.
- Selfies: the files in `assets\sample-event\selfies` (George_W_Bush.jpg, Colin_Powell.jpg, ...).
- Guest windows: phone-sized private windows (Ctrl+Shift+N, then Chrome DevTools device toolbar, iPhone 12 Pro, 390 x 844).
- Reference (browser tests, 2026-12-08, this PC): 8 people, one per sample person; no family until the couple is marked,
  then exactly one suggestion (Tony Blair and Gerhard Schroeder). Write down what you see if it differs.

Q0  Start: `& target\release\photofinder.exe --data-dir C:\Users\arnav\orca\projects\PhotoAI\dist\phase2-data`.
    Set the admin password, create an event `Phase Two` with the phase2-photos folder and password `rose-garden`,
    index it ("Done · 299 photos · …"). If the owner offers their own photos, make a second event for them and repeat
    Q1, Q2 and Q5 on it.
Q1  People tab (right after Uploads; at 320 px wide the tab bar scrolls sideways and every tab can be reached). Expect:
    the grid loads with a face picture and a photo count on every card. Open five people and judge whether each is one
    person (the photos and the Faces list). Note every wrong merge (two people on one card) and split (one person on
    several cards). If there are any, set "Grouping strictness" in Event settings to Strict, then Loose; the People tab
    shows "Grouping faces into people…" and then the new grid. Note at which strictness each mistake goes away. Put it
    back to Normal.
Q2  Corrections. Click "Merge people", pick Hugo Chavez then Ariel Sharon, "Merge", confirm. Expect: one card fewer, and
    the kept card's count is the sum of the two. Open it, tick one face under "Faces", "Not this person", "Someone
    new", "Move faces". Expect: a new card with that one face. Open Donald Rumsfeld, type the name `Donald` and press
    Enter. Open another person and click "Hide this person", "Hide": they move to "Hidden people". Open George W Bush
    and Colin Powell and tick "One of the couple" on each (a "Couple" badge on their cards).
    Click "Regroup" and wait for "Regroup" to come back. Expect: the merge, the new person, the name, the hidden person
    and the couple are all still there.
    Touch one of Donald's files so its size changes: `Add-Content -Encoding Byte -Value 0,0,0,0 "<phase2-photos>\Donald_Rumsfeld_0005.jpg"`
    (PowerShell 7: `-AsByteStream`). Indexing tab: "Rescan folder", wait for "Done". Expect: every correction above is
    still there, and Donald's page still lists Donald_Rumsfeld_0005.jpg.
Q3  Links. People tab, "Families": one suggestion, Tony Blair and Gerhard Schroeder. Click "Accept", name it `The Test
    Family` (Enter). Expect: it moves to "Accepted" with a "Share link" section. Click "Create link" there, and on
    Serena Williams's page too. Sharing tab: "Start public link"; the links now read as full addresses with "Copy".
    Open each link in its own phone-sized private window. Expect: the password page; after a name and the password,
    the first tab is the person's (or family's) photos, with no selfie asked for. Serena's link shows her photos only;
    the family link shows both men's photos, the two photos of them together included.
    Revoke Serena's link ("Revoke", "Revoke"). In her open window tap "All photos", then her tab again. Expect: "This
    link is no longer active. Ask the hosts for a new one." and her tab goes; the visit goes on in All photos. Open the
    link in a new private window. Expect: the same sentence and "Continue to the album".
Q4  Guest. A phone-sized private window on the guest address: enter, upload George_W_Bush.jpg. Album menu, "Add a family
    member", upload Colin_Powell.jpg. Expect: "Your photos" opens on "My family", which counts more photos than "Me".
    Switch "Me", "My family" and "All of us together"; each loads its own list. In "Me" open a photo full screen and tap
    "Not me". Expect: "Removed from your photos." with "Undo", and the count drops by one. Tap "Undo": the photo and the
    count come back.
Q5  Cleanup. "All photos": the first tile is the burst, with "+2 similar". Tap it. Expect: the two other frames open in
    place right after it and the button reads "Show fewer". Event settings, "Cleanup": "Collapse and hide bad shots"
    ("Cleanup saved."). Photos tab, Show "Hidden": the blurred copy is there. Guest window, reload "All photos". Expect:
    a "Show hidden (n)" button; tap it and the blurred copy appears, marked "Hidden". Photos tab: "Show to guests" on the
    blurred copy; after a guest reload it is in "All photos" without "Show hidden".
    "Hide again" to undo. Set "Cleanup" back to "Collapse similar shots": no "Show hidden" button after a reload.
    "Your photos" (Me): the burst is one tile with "+2 similar", and its frames open in place. "Select", "Select all"
    reads the same number as the photo count; "Download" gives a zip with that many photos, all three frames included.
Q6  Network. DevTools Network panel open on the guest window, "Preserve log" on, filter cleared. Open and close a burst,
    tap "Show hidden" (with "Collapse and hide bad shots" on). Expect: no request besides `thumbs?ids=` batches (and the
    `heartbeat`) when a burst opens, and one `photos?…&show_hidden=true` list for Show hidden; no request for single
    photos. Type `people`, then `faces`, then `crop` in the filter box: no request matches any of them, through the
    whole visit from Q4 on.
Q7  Expiry. Event settings, "Link works until": a minute from now. When it passes, the windows opened through the family
    link and through a new person link show "This album closed on <date>.", like every guest. Click "Clear": the link
    windows work again after a reload.

## Clean up
A15 Press Ctrl+C in the console. Expect: `Get-Process photofinder,cloudflared -ErrorAction SilentlyContinue` prints nothing and
    `Get-NetTCPConnection -LocalPort 8470,8471 -ErrorAction SilentlyContinue` prints nothing.
    Delete the data folder: `Remove-Item -Recurse -Force C:\Users\arnav\orca\projects\PhotoAI\dist\smoke-data`.
