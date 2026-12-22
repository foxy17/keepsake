# Share a gallery

[All guides](../index.md) · [Guest instructions](guest.md)

## Link previews

Choose an event cover in **Event settings**. Messaging apps can use it when you share an event, person, family or folder link. The event name and cover are public before sign-in, including for password-protected events. Choose a photo you have permission to share publicly.

The preview shows the event cover even when that photo is outside the shared folder. Messaging apps can cache an old image after you change or remove it. Without a cover, they may show the Keepsake icon.

## Choose a link

| What you need | What to use |
| --- | --- |
| Try the gallery today from your own PC | [Temporary public link](#sharing-with-the-public-link) |
| Print a QR code or send invitations in advance | [Permanent HTTPS address](#permanent-addresses) |
| Send a handpicked set without the event password | [Share folder](#share-a-folder) |
| Share photos of one person or family | [Personal or family link](people-and-families.md#sharing-a-person-or-a-family) on either address |
| Host the guest album and dashboard on one server | [One domain with Caddy](docker-and-vps.md#one-domain-for-guests-and-the-dashboard) |

An invitation has two parts. In `https://photos.example.org/e/weekend/`, the first part is your public address and `/e/weekend/` identifies the event. Renaming the event keeps that ending. Changing the public address changes the whole invitation.

## Share a folder

1. Open **Photos** and select the pictures. You can also open **People**, choose a person and select pictures from their page.
2. Choose **Add to share folder**. Name a new folder or pick an existing one. You can add more photos from either page later.
3. Choose **Preview** to check the guest view. Use **Copy folder link** to send the address. **Copy local link** uses the dashboard’s address. Set up a public address in **Sharing** before sending the link to guests outside your network.

Guests enter their name and any [contact details you ask for](hosting-an-event.md#choose-what-guests-fill-in). Anyone with this link can open the folder without the event password or a selfie. They can forward the link. **Shared photos** lists only your folder picks. **Highlights** shows every published event highlight, including photos outside this folder. When face search is available, **My photos** on phones (**Your photos** on desktop) matches a selfie against the whole event. Photos marked **Not shared** stay private. Guests cannot browse **All photos** through this link.

If you enable guest uploads, anyone with the link can use **Upload** until the event’s upload deadline. Photos go to the event’s approval queue. Approving one does not add it to the folder. Event expiry and download settings still apply.

In **Sharing → Share folders**, choose **Manage** to rename a folder or remove pictures. The link stays the same. **Revoke link** deletes the share folder and stops future access. It leaves the original files alone. Copies guests already saved stay on their devices.

**Hide from All photos** still allows a photo to be shared through a folder. Use **Hide** to block it everywhere. Restoring a hidden photo makes it visible again in any folder that still includes it.

## Check an invitation before printing

Open **Sharing** and look beside the QR code. **Check access** shows entry requirements, the collections guests can browse, upload and download permissions and the expiry date. Personal links, family links and share folders have their own access summaries.

Choose **Try as a guest** to open the guest page. Your browser may remember a previous visit. For a fresh check, use a private tab on a phone with Wi-Fi off. Check that the link opens the right album and that guests can only see what you intended.

A temporary tunnel gets a new address after a restart. Before printing, use a permanent address and scan the same QR code again after restarting. Anyone with a QR code that includes a password also has that password.

## Send a reminder

Open **Sharing → After-event reminder**. Edit the message, keep the gallery link and choose **Copy reminder**. Paste it into the chat or email you use with guests. Send passwords separately.

When uploads are open, the message includes the earlier of the upload and event deadlines in your device’s time zone. If neither has a deadline, it leaves out the date. Keepsake checks the invitation again before copying. If the link changed, save any wording you want to keep before resetting the draft. A temporary link can change again after you send it.

If someone cannot open the link, try [Gallery and upload diagnostics](vps-diagnostics.md#check-from-the-dashboard).

## Sharing with the public link

1. Open the event and choose **Sharing → Start public link**. Keepsake downloads the Cloudflare connector on first use. Wait for an HTTPS address ending in your event name.
2. **Copy link** copies only the URL. **Copy invite message** also includes the password if you entered one in **Optional guest password**.
3. Choose **Download QR image** for a PNG, or **Share QR image** if your browser supports it. Entering a password in Sharing embeds it in the QR. Anyone who gets that image also gets the password.
4. Turn off Wi-Fi on a phone, open a private browser and try the invitation. Confirm the event name, which photos are visible and whether downloads work.

The temporary link uses a [Cloudflare Quick Tunnel](https://developers.cloudflare.com/tunnel/get-started/quick-tunnels/). Stopping the connector or quitting Keepsake ends that address for **all events** using it. Start the link again and send the new URL. A printed QR for the old address cannot follow the change.

### If photos load slowly

Check **Live now** for traffic and active requests. One person may make several requests at once. There is no reliable conversion from requests to guests. On a Quick Tunnel, each guest can run one ZIP download at a time. Test with several phones before a large event.

If the host's upload connection is the bottleneck, choose **Event settings → Smaller copies** under downloads. Full-size delivery sends original files, except supported HEIC images, which are delivered as full-size JPEG copies.

### Change who can enter

**Event settings → Clear password** signs current guests out. Anyone with the link can then enter an open event. **Set password** or **Change password** requires guests to use the new password. Update any invitation that contains the old one.

To pause a single event, [lock or close it](hosting-an-event.md#closing-the-link-on-a-date) instead of stopping the shared tunnel.

## Permanent addresses

1. Choose a domain you control and set up a route below. For a VPS, the [included Caddy configuration](docker-and-vps.md#one-domain-for-guests-and-the-dashboard) handles the dashboard and guest routes separately.
2. In **Sharing → Permanent domain for all events**, confirm the HTTPS address. Enter only the origin, such as `https://photos.example.org`, and select **Save domain**. Leave out `/admin/` and `/e/weekend/`.
3. Restart the connector and Keepsake before printing any QR codes. Scan the same image from another network and verify it still opens the event.

Saving a domain changes the links Keepsake generates. You must also configure DNS and the tunnel or proxy. **Clear domain** changes the links back without stopping the external service.

### Named Cloudflare tunnel

Use a [named tunnel](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/) if your server can connect out but cannot accept incoming web connections. Route the public hostname to the guest listener, normally `http://127.0.0.1:8471` when the connector runs on the same host. Configure the connector to start after a reboot. Keep the dashboard private or use an SSH tunnel.

### Existing reverse proxy

If you have Caddy or nginx on the same machine, route guest traffic to port 8471. Keep **Allow opening this dashboard through the public link** off. The default admin listener is 8470.

The guest listener uses forwarded IP headers from a local proxy for logging and rate limits. Overwrite untrusted client headers. For a separate private proxy, use `--trust-private-proxy` only if you restrict direct access to the guest listener. Docker enables that option by default.

**Caddy**, for a guest-only hostname:

```caddyfile
photos.example.org {
    reverse_proxy 127.0.0.1:8471 {
        header_up -Cf-Connecting-Ip
        header_up -Cf-Ipcountry
    }
}
```

**nginx**, inside an existing HTTPS server block:

```nginx
location / {
    proxy_pass http://127.0.0.1:8471;
    proxy_set_header Host $host;
    proxy_set_header Cf-Connecting-Ip $remote_addr;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Cf-Ipcountry "";
    client_max_body_size 96m;
    proxy_buffering off;
}
```

Use the host port you mapped in Docker if it differs from 8471. Check [VPS diagnostics](vps-diagnostics.md) if an invitation works locally but fails on mobile data.
