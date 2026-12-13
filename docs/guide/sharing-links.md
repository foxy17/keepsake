# Sharing links

← Back to [Keepsake](../../README.md)

Contents:

- [Sharing with the public link](#sharing-with-the-public-link)
- [A permanent link (optional, manual)](#a-permanent-link-optional-manual)
  - [Option 1: a Cloudflare named tunnel](#option-1-a-cloudflare-named-tunnel)
  - [Option 2: a reverse proxy on a server](#option-2-a-reverse-proxy-on-a-server)

## Sharing with the public link

**Start public link** uses a free Cloudflare "quick tunnel". It needs no account and no
router setup, and the link uses HTTPS. The first time, Keepsake downloads the small
Cloudflare connector (`cloudflared`) into its `data` folder.

Things to know:

- **The Quick Tunnel link changes every time Keepsake restarts** (or you stop and start the link).
  The address looks like `https://some-random-words.trycloudflare.com/e/your-event/`. When it
  changes, the Sharing tab shows "Your public link changed since you last shared it". Send
  the new link to your guests.
- **The link only works while Keepsake is running** and your computer is
  awake and online. Turn off sleep while guests are using it
  (Settings > System > Power & battery > Screen and sleep).
- **Event settings → Clear password** signs current guests out and lets anyone with the
  existing link enter without a password. You can set a new password later. Guest name
  and contact requirements still apply.
- **Share QR image** opens your device's share menu where supported. **Download QR image**
  saves a PNG you can send or print. If you enter a password in Sharing, the QR code and
  invite include it. Only send them to people who should have access.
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

To keep printed QR codes working after a restart, use a permanent HTTPS address.
An old [Quick Tunnel](https://developers.cloudflare.com/tunnel/get-started/quick-tunnels/)
address expires when the connector stops.

1. Set up one of the routes below to the **guest port** shown in Sharing (default 8471).
   Keep the dashboard port private. Configure your tunnel or proxy to restart with the computer.
2. Open **Sharing → Permanent domain for all events**. Enter just the HTTPS origin,
   for example `https://photos.yourname.com`, and choose **Save domain**.
3. Test an event link from a different network before sending it out. Keepsake remembers
   the domain and uses it for links, invitations and QR codes across all events.
   Saving a domain does not configure DNS or start a named tunnel.
4. Use **Clear domain** to switch back to temporary links. This does not stop your
   external tunnel or reverse proxy.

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
