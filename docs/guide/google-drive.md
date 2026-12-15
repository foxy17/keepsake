# Use a Google Drive folder

[All guides](../index.md) · [Hosting an event](hosting-an-event.md) · [Backups](backup.md)

On the computer that indexes your photos, choose **New event → Google Drive**. The form opens automatically for your first event. For an existing event, open **Event settings → Event details → Google Drive**. Choose a connection.

| Connection | Choose it when | Where originals live |
| --- | --- | --- |
| [Drive for desktop](#drive-for-desktop) | You already see the album in File Explorer | Your Google Drive folder |
| [rclone mount](#rclone-mount) | The host already runs rclone or has little spare disk space | The mounted folder |
| [Service account](#service-account) | You want to share just one folder with a server | A local copy in the Keepsake data folder |
| [Google sign-in](#google-sign-in) | You own the Google Cloud project and want to sign in from the dashboard | A local copy in the Keepsake data folder |

Guests use the same Keepsake link. They do not need a Google account. Guest uploads stay in Keepsake. The connector never uploads to Drive.

For a gallery-only VPS, connect and index on your PC first. Then [export the finished event](docker-and-vps.md#index-on-your-pc-serve-from-the-vps). The export includes indexed originals and leaves the Google credentials on your PC.

## Drive for desktop

1. Open the event folder in [Drive for desktop](https://support.google.com/drive/answer/13401938). Make it available offline and wait for the files to finish syncing.
2. Choose **Drive for desktop**, browse to the folder and choose **Use mounted folder**.
3. Save the event and start indexing. Keep Drive running and the folder accessible to the Windows account that runs Keepsake.

## rclone mount

Configure a [Google Drive remote](https://rclone.org/drive/) with read-only access. Mount it on the machine running Keepsake. For example, on Linux with a remote named `drive` and an empty mount point at `/mnt/event`, run the following as the user who will read the files.

```sh
rclone mount drive:Wedding /mnt/event --read-only
```

Keep the [mount](https://rclone.org/commands/rclone_mount/) running. Choose **rclone mount**, enter `/mnt/event` and choose **Use mounted folder**. For Docker, mount the folder on the host first, set `KEEPSAKE_PHOTOS_DIR=/mnt/event` in `.env`, recreate the container and enter `/photos` in Keepsake. Check that the container user can read the mount.

Both mounted options use the existing folder scanner. Check the mount before a rescan. An offline mount can make originals unavailable even if thumbnails still load.

## Service account

Use a dedicated account for Keepsake. Anyone with its key can act as that account. Keep the key private and outside the photo folder.

1. Enable the [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com) in your project. [Create a service account](https://developers.google.com/workspace/guides/create-credentials) and download its JSON key. Reading an explicitly shared folder needs no project administrator role or domain-wide delegation.
2. In **App settings**, find the Keepsake data folder. Create a `connectors` subfolder and save the key as `google-service.json`. In Docker the container path is `/data/connectors/google-service.json`. Limit access to the account running Keepsake.
3. In Google Drive, share the event folder with the service account email as **Viewer**. Allow downloads. Keep general access restricted.
4. Choose **Service account**, check the connection and [import the folder](#import-and-refresh).

If your organization blocks service account keys or external sharing, use an approved sign-in or mount. See [Google’s key handling guidance](https://cloud.google.com/iam/docs/best-practices-for-managing-service-account-keys).

## Google sign-in

Google's [read-only Drive permission](https://developers.google.com/workspace/drive/api/guides/api-specific-auth) covers all files the account can read. Keepsake requests photos from the folder you specify. Any dashboard administrator on this installation can use the connection. Use a dedicated account if you need a narrower boundary.

1. Enable the [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com). Configure your OAuth consent screen and add your account as a test user if required.
2. Create a [web application OAuth client](https://developers.google.com/identity/protocols/oauth2/web-server). Under **Authorized redirect URIs**, paste the address shown by **Google sign-in**, including the final `/admin/`. Use HTTPS on a server or a loopback URL such as `http://localhost:8470/admin/` on your PC.
3. Download the JSON and save it in the data folder as `connectors/google-client.json`. Restrict access to this file. Keep query strings out of reverse proxy logs because the callback contains a short-lived authorization code.
4. Choose **Check connection**, then **Sign in with Google**. Allow the popup and complete the consent screen. Return to the dashboard.

Changing the domain, hostname or port changes the redirect address. Update the Google client and replace the downloaded JSON. External projects in testing can require [sign-in again after seven days](https://developers.google.com/identity/protocols/oauth2#expiration). Public applications using restricted scopes may need Google verification and a security assessment.

## Import and refresh

Paste the folder link or ID and choose **Import photos**. Keep enough room for the originals, previews and index. You can close the dialog and return to **Previous imports**. Choose **Use imported photos**, save the event, then start indexing.

To update the album, choose **Manage Google Drive → Refresh from Drive** in event settings. When the copy finishes, run **Rescan folder** on the Indexing tab. Refresh is manual. Supported images in subfolders are included. Shortcuts, trashed files and names beginning with a dot are skipped.

- Each folder and connection type has a local copy under `.sources/google`. Events using the same copy share updates. File names include a suffix to distinguish duplicate names and different versions.
- If the connection drops, retry the import. Completed downloads can be reused. If a photo changes, the old copy moves to `.previous`. Review visibility and highlights after rescanning.
- Removing a file from Drive, revoking access or disconnecting Google **does not unshare a local copy**. Use **Photos → Hide** in each event to withdraw it. Close the event first if you need to stop access immediately.
- **Disconnect Google account** removes the saved sign-in token for this installation. You can also revoke the app in your Google account. For a service account, revoke the key and remove its JSON file.

If an import fails, check the folder link, the selected account’s permissions, free space and outbound HTTPS access to Google. [Drive quotas](https://developers.google.com/workspace/drive/api/guides/limits) apply. Wait before retrying a rate-limited request.
