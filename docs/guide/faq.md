# Frequently asked questions

[All guides](../index.md) · [About Keepsake](#about-keepsake) · [Guest questions](#guest-questions) · [Host questions](#host-questions) · [Troubleshooting](troubleshooting.md)

## About Keepsake

### What is Keepsake?

Keepsake is a photo gallery you run yourself, on a Windows PC or a Linux server. You point it at a folder of wedding or event photos and send guests a link or QR code. They open it in a browser and find the pictures they're in with a selfie.

### How is it different from Kwikpic or a shared album?

Kwikpic also finds photos by selfie, but it stores them on its own cloud and limits photos by plan. A shared album makes everyone scroll through everything. With Keepsake, the photos stay on your machine and the limit is your disk. [Compare it with Kwikpic](kwikpic-alternative.md) or [with other self-hosted apps](compare.md).

### Is Keepsake free?

The app costs nothing and its code is MIT licensed. You pay for a server or domain only if you want one. The InsightFace models it downloads are limited to non-commercial research, so [check the model terms](model-licence.md) before you use face search.

### What's the easiest way to share wedding photos with guests?

For a small group, a shared album is enough. For hundreds of photos and many guests, let people search for themselves and keep a no-selfie option. [Compare the options and get a checklist](share-wedding-photos.md).

## Guest questions

### Do I need an app or an account?

Open the invitation in a browser and choose **View photos** after filling in the form. You do not need a Keepsake account. Ask the host for the guest password if the invitation does not include it.

### Can I see my photos without taking a selfie?

Ask the host for a [personal or family link](people-and-families.md#sharing-a-person-or-a-family). It opens the matching collection directly. A gallery-only server has no selfie search. If **All photos** is off, you can still open the host’s published Highlights. If both are off, ask the host for a link.

### Where does my selfie go?

Your browser sends it to the server running Keepsake. Keepsake uses it for matching and does not save the selfie image to disk. It keeps the matching data in memory while you use the gallery. After about an hour of inactivity, or after a server restart, you may need to take another selfie.

A photo submitted through **Add your photos** is different. The server saves it for the host to review. [See what face data is stored](selfie-privacy.md).

### Why do I see someone else in my matches?

Similar faces can produce a wrong match. Open the picture and choose **Not me**. That changes your results only. If a photo should come down for everyone, tell the host which one it is.

### Where did my download go?

Check your browser's downloads or the Downloads folder in your file manager. Up to five photos download separately. If a file is missing, tap it in **Separate downloads**. For six or more photos, extract the ZIP. See [Save a copy](guest.md#save-a-copy).

### Why is a photo I added missing?

**Received** means the upload reached the host. It still needs approval and processing. Use **Refresh status** to check or **Retry** for unconfirmed transfers. The guest uploader accepts JPEG and PNG. For an iPhone HEIC file, export a JPEG copy first.

## Host questions

### Which link should I send?

Use **Sharing → Copy link** for the event, or **People → Create link** for one person. Keep the dashboard address ending in `/admin/` private. Test the link as a guest using mobile data. [Compare sharing options](sharing-links.md).

### Can I print a QR code now and use it next month?

Only if the address will still work. Use a [permanent domain](sharing-links.md#permanent-addresses) and test it after restarting the server. A Quick Tunnel address expires when its connector stops. A saved QR image cannot update itself.

### Can I remove the guest password without changing the link?

Yes. Choose **Event settings → Clear password → Clear guest password**. Current guests sign out. Anyone with the link can then enter an open event. To protect it again, choose **Set password**. If an old QR includes a previous password, generate a fresh one.

### Which Hide button should I use?

- **Hide** prevents guest access to the selected photos, including personal links and downloads.
- **Hide from All photos** removes them from browsing. People can still see them through authorized matches or links.
- **Cleanup** can hide a weaker frame from the default view. Guests can reveal it.

[See the visibility table](hosting-an-event.md#choosing-what-guests-see) before sharing a sensitive album.

### Does the host have to leave the PC on?

Yes, if that PC serves the gallery. Close the browser if you like, but leave Keepsake running and the PC awake. If you [move the gallery to a VPS](docker-and-vps.md), only the server needs to stay online. [One line sets it up](docker-and-vps.md#quick-setup), and it can install new versions at night.

### Where are my photos and settings?

Your originals stay in the folder you selected. **App settings → Data folder** shows where Keepsake stores its database, previews and guest uploads. [Back up both locations](backup.md).

### Why did Analyse photos process zero files?

Indexing already does the basic analysis. **Analyse photos** only fills in missing results. Check **Photos → Analysis** on a picture. If the eye or smile fields are blank, see [Extra photo analysis](photo-cleanup.md#extra-photo-analysis).

### Why is the dashboard dark when I chose a light theme?

**Event settings** controls the guest gallery. **App settings** controls the dashboard for this browser. Open the guest link to see the event theme.

### Can I use Keepsake for paid photography?

The app and its downloaded models have separate licences. Review the [model terms](model-licence.md) and obtain the permissions you need before processing photos.
