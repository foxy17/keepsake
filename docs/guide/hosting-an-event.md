# Host an event

[All guides](../index.md) · [Windows setup](windows.md) · [Guest instructions](guest.md)

## Find event settings

Use the section menu in **Event settings** to jump between groups. Switching sections keeps your unsaved changes in the form.

| Section | Controls |
| --- | --- |
| Gallery | Highlights, cover photo and guest theme |
| Guest access | Entry, downloads, deadlines and guest uploads |
| Photos and people | Selfie matching, photo analysis and people grouping |
| Event details | Event name, source folder, guest password and event removal |

## Before and on the day of the event

1. **Index a small sample.** Include groups and people who look alike. [Check the matches](tuning-matching.md) before indexing the full folder.
2. **Review the album.** Check the banner, what guests can browse, download quality and any deadlines. New files can become visible after a rescan.
3. **Test the invitation.** Open it in a private browser on a phone using mobile data. Try entering, finding a photo and downloading it. Check that a hidden photo stays private. Test a guest upload if you plan to allow them.
4. **Before printing**, set up a [permanent address](sharing-links.md#permanent-addresses). Restart the server and scan the same QR again.
5. **During the event**, keep the host awake and online. Check **Live now** if guests report slow loading. If you host at home, sending full-size photos uses your internet upload bandwidth.

## View a photo up close

Tap the eye on a photo to view it without changing your selection. On a computer, hover over the photo or focus it with the keyboard to reveal the eye. In **Photos**, use **Hide** below the picture to stop sharing it with guests. **Share** restores it.

Use **Zoom** to inspect details and **Fit** to see the whole picture. In a grid, use the arrows to browse the current page. Press **Escape** or choose **Close** to return. Pending uploads and face portraits use smaller previews.

## Choose highlights

On a computer, open an event and choose **Edit highlights** next to its name. On a phone, open **Photos → Edit highlights**. You can also use **Event settings → Gallery** to show or hide the collection.

Already picked photos in **Photos**? Choose **Add to highlights** in the selection bar. On narrow screens, open **Actions** first. Review the new photos alongside the existing picks before saving. Only photos eligible for Highlights can be added.

1. Search by filename, folder or a name you assigned in **People**. Search covers the whole event. Hidden people do not appear by name.
2. Choose **Time range** to narrow results. The ending minute is included. **Camera** shows the time recorded by the camera. **File** uses the file date in your browser’s time zone. Photos without a timestamp stay out of time searches.
3. Tap a photo to select it. Use the eye for a larger view. Move between photos with the arrows and choose **Select photo** to add a pick.
4. Choose **Selected** to review your picks across pages. **Save and enable** publishes them. **Cancel** leaves the previous selection in place.

Guests see your picks in a separate **Highlights** tab. **Best shots** ranks photos automatically and does not change your picks.

When upgrading from v0.4.0, albums with **All photos** off keep their picks hidden. Turn on **Show highlights** to publish those picks.

Highlights starts off. Turn off **Show highlights** to hide the tab and keep your selection. If you turn off **All photos**, guests can still open your published picks. To remove a photo from both collections, choose **Hide from All photos** on that photo.

## Choosing what guests see

Open **Photos**. Indexed photos are shared by default. Expand **Guest visibility** to check the All photos setting. Select photos to see available actions. On narrow screens, tap **Actions**.

| If you want to… | Choose |
| --- | --- |
| Block a photo for every guest | Select it and choose **Hide**. The button shows the number selected. |
| Allow only matches and personal links to show it | Select it and choose **Hide from All photos**. |
| Stop general browsing for the event | Turn off **Show the “All photos” tab to guests**. Guests still see published Highlights. Turn those off too if you want to limit access to matches and direct links. |
| Make a burst easier to browse | Use **Event settings → Photo analysis → Cleanup**. Guests can [reveal weak frames](photo-cleanup.md#tidying-similar-and-bad-shots). |

Hiding a photo stops future access through Keepsake. Guests may already have a saved copy.

**Check or undo a change.** In **Show**, select **Not shared** and use **Share** to restore access. For **Hidden from All photos**, use **Restore to All photos**. The **Hidden** filter is for automatic cleanup.

**Work in batches.** Select a range with Shift-click. **Select all on this page** covers the current page only, up to 200 photos. To hide an entire folder, select it under **Folder** and choose **Don't share this folder**. **Share this folder again** can also restore individually hidden photos in that folder.

**Check again after a rescan.** Folder actions apply to the photos present at the time. Visibility choices follow the file path. A new, moved or renamed file can be shared automatically.

**Choose a banner.** Select one shared picture and choose **Set as event banner**. People see it before they enter the password. Hiding that photo clears the banner. Use **Rename event → Save details** to change the title without changing the event URL.

## Closing the link on a date

Open **Event settings**. Choose **Locked** to stop new guests while letting current guests stay. Choose **Closed** to stop guest access. Neither action deletes your pictures.

Under **Access**, set **Link works until** for the closing date and time. The dashboard uses your browser's local time. Set **Downloads close at** for an earlier download cutoff. If left empty, downloads close with the link. Upload and download deadlines cannot be later than the link deadline.

A past deadline takes effect immediately. A ZIP that has already started can finish after the scheduled cutoff. To reopen, clear or extend the deadline and check that the event status is **Open**.

## Letting guests add photos

1. In **Event settings → Guest uploads**, turn on **Guests can add photos**. Set **Uploads per guest**, **Max upload size (MB)** and **Uploads open until**.
2. Guests choose **Add your photos** in the gallery. On a phone, tap **Upload** in the floating bottom bar. [Instructions for guests](guest.md#send-your-own-photos).
3. In **Uploads**, select entries and choose **Approve** or **Reject**. Rejecting deletes the submission and frees that guest's allowance.

**Full mode** indexes approved photos automatically after any current indexing job. They appear under **Guest uploads** in Photos. **Gallery-only mode** saves approved files on the server. Export them and process them on your PC before adding them to the gallery. A new VPS export will not merge into an existing server.

### Upload limits

| Limit | Default | Maximum |
| --- | ---: | ---: |
| Photos per guest | 50 | 500 |
| Size per file | 40 MB | 90 MB |

Guests can send JPEG and PNG. The server accepts up to four uploads at once and one per guest. If the queue is full, the guest may see **Waiting for a turn**. Check storage if uploads stop. Keepsake pauses new submissions when 500 are awaiting review or the data drive has less than 2 GB free. A proxy can impose a lower file size limit.

### Export approved photos

In **Uploads**, set **Show** to **Approved**. Choose an existing folder under **Folder on this computer** and select **Export guest uploads**. Keepsake creates a `Guest uploads` folder with one subfolder per guest. Repeating the export skips existing files. In Docker, use a writable path such as `/data/export`.

Uploads live in the data folder, separate from your originals. Full-size originals may include the camera's GPS coordinates and other metadata. Check what guests can download before sharing.

## Choose what guests fill in

Every link asks for a name: the album, personal, family and share folder links. In **Event settings → Guest access**, set **Phone number** and **Email address** to **Don't ask**, **Optional** or **Required**. Changes apply to new guests. Keepsake does not verify what guests type.

## Access log

Open **Access log** to see who visited. Choose a name to see what that person did and on which device. **Timeline** shows every action in order. Search by name, phone or email, or filter by event or action. **Hide failed passwords** leaves out wrong password attempts. **Export CSV** uses the current filters.

Keepsake lists guests of an event together when their name, phone and email match. Two people who give the same name and nothing else appear as one.

Keepsake reuses repeated browser details to save space. There is no automatic history cutoff. Treat exported logs as private.
