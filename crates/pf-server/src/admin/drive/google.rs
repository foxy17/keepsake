use std::{collections::HashSet, path::Path, time::Duration};

use reqwest::{Client, RequestBuilder, Response, StatusCode, redirect};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use url::Url;

use super::{PhotoSource, RemotePhoto};

const FOLDER: &str = "application/vnd.google-apps.folder";
const BAD_FOLDER: &str = "Paste a Google Drive folder link or folder ID.";
const DENIED: &str =
    "Check that the connected account can read this Drive folder and download its photos.";
const INCOMPLETE: &str = "Drive returned an incomplete folder listing. Try again.";
const NETWORK: &str = "Cannot reach Google Drive. Check your connection and try again.";
const CHANGED: &str = "A Drive photo changed or its download was interrupted. Try again.";
const STORAGE: &str =
    "Cannot save the photo. Check free space and write access to the data folder.";
pub(super) const EXPIRED: &str = "Google Drive access expired. Reconnect and try again.";

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(super) fn folder_id(input: &str) -> Result<String, String> {
    let input = input.trim();
    let url;
    let id = if valid_id(input) {
        input
    } else {
        url = Url::parse(input).map_err(|_| BAD_FOLDER)?;
        if url.scheme() != "https"
            || url.host_str() != Some("drive.google.com")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return Err(BAD_FOLDER.into());
        }
        let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
        match parts.as_slice() {
            ["drive", "folders", id]
            | ["drive", "u", _, "folders", id]
            | ["drive", "mobile", "folders", id] => *id,
            _ => return Err(BAD_FOLDER.into()),
        }
    };
    if !valid_id(id) || id == "root" {
        return Err(BAD_FOLDER.into());
    }
    Ok(id.to_owned())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    name: String,
    mime_type: String,
    drive_id: Option<String>,
    #[serde(default)]
    trashed: bool,
    #[serde(default)]
    capabilities: Capabilities,
    size: Option<String>,
    version: Option<String>,
    sha256_checksum: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Capabilities {
    can_download: bool,
    can_list_children: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    files: Vec<Entry>,
    next_page_token: Option<String>,
    #[serde(default)]
    incomplete_search: bool,
}

pub(super) struct GoogleDrive {
    client: Client,
    token: String,
    files: String,
}

impl GoogleDrive {
    #[cfg(test)]
    pub(super) fn with_endpoint(mut self, url: String) -> Self {
        self.files = url;
        self
    }

    pub(super) fn new(token: String) -> Result<Self, String> {
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(pf_core::fetch::READ_TIMEOUT)
            .timeout(Duration::from_secs(900))
            .build()
            .map_err(|_| NETWORK)?;
        Ok(Self {
            client,
            token,
            files: "https://www.googleapis.com/drive/v3/files".into(),
        })
    }

    fn file(&self, id: &str) -> Result<RequestBuilder, String> {
        if !valid_id(id) {
            return Err(INCOMPLETE.into());
        }
        Ok(self.client.get(format!("{}/{id}", self.files)))
    }

    async fn get(&self, request: RequestBuilder) -> Result<Response, String> {
        let response = request
            .bearer_auth(&self.token)
            .query(&[("supportsAllDrives", "true")])
            .send()
            .await
            .map_err(|_| NETWORK)?;
        let message = match response.status() {
            StatusCode::OK => return Ok(response),
            StatusCode::UNAUTHORIZED => EXPIRED,
            StatusCode::FORBIDDEN => {
                "Drive refused access. Check sharing, download restrictions and the Drive API quota."
            }
            StatusCode::NOT_FOUND => DENIED,
            StatusCode::TOO_MANY_REQUESTS => {
                "Google Drive is limiting requests. Wait a few minutes and try again."
            }
            _ => "Google Drive could not complete the request. Try again.",
        };
        Err(message.into())
    }

    async fn page(
        &self,
        parent: &str,
        drive: Option<&str>,
        token: Option<&str>,
    ) -> Result<Page, String> {
        let query = format!("'{parent}' in parents and trashed = false");
        let mut request = self.client.get(&self.files).query(&[
            ("q", query.as_str()),
            ("includeItemsFromAllDrives", "true"),
            ("pageSize", "1000"),
            (
                "fields",
                concat!(
                    "nextPageToken,incompleteSearch,files(id,name,mimeType,trashed,",
                    "size,version,sha256Checksum,capabilities(canListChildren,canDownload))"
                ),
            ),
        ]);
        if let Some(id) = drive {
            request = request.query(&[("corpora", "drive"), ("driveId", id)]);
        }
        if let Some(value) = token {
            request = request.query(&[("pageToken", value)]);
        }
        self.get(request)
            .await?
            .json()
            .await
            .map_err(|_| INCOMPLETE.into())
    }
}

impl Entry {
    fn photo(self, folders: &[String]) -> Result<RemotePhoto, String> {
        if !self.capabilities.can_download {
            return Err(DENIED.into());
        }
        let size = self.size.and_then(|s| s.parse().ok()).ok_or(INCOMPLETE)?;
        let version = if let Some(sum) = self.sha256_checksum {
            if sum.len() != 64 || !sum.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(INCOMPLETE.into());
            }
            format!("sha256:{sum}")
        } else {
            self.version.ok_or(INCOMPLETE)?
        };
        Ok(RemotePhoto {
            id: self.id,
            name: self.name,
            folders: folders.to_vec(),
            version,
            size,
        })
    }
}

impl PhotoSource for GoogleDrive {
    async fn list(&self, folder: &str) -> Result<Vec<RemotePhoto>, String> {
        let request = self.file(folder)?.query(&[(
            "fields",
            "id,name,mimeType,driveId,trashed,capabilities(canListChildren)",
        )]);
        let root: Entry = self
            .get(request)
            .await?
            .json()
            .await
            .map_err(|_| INCOMPLETE)?;
        if root.id != folder
            || root.trashed
            || root.mime_type != FOLDER
            || !root.capabilities.can_list_children
        {
            return Err(DENIED.into());
        }
        let mut seen = HashSet::from([root.id.clone()]);
        let mut pending = vec![(root.id, Vec::<String>::new())];
        let mut photos = Vec::new();
        while let Some((parent, folders)) = pending.pop() {
            let mut tokens = HashSet::new();
            let mut token = None::<String>;
            loop {
                let page = self
                    .page(&parent, root.drive_id.as_deref(), token.as_deref())
                    .await?;
                if page.incomplete_search {
                    return Err(INCOMPLETE.into());
                }
                for file in page.files {
                    if file.trashed || file.name.starts_with('.') {
                        continue;
                    }
                    if !valid_id(&file.id) || !seen.insert(file.id.clone()) {
                        return Err(INCOMPLETE.into());
                    }
                    if file.mime_type == FOLDER {
                        if !file.capabilities.can_list_children {
                            return Err(DENIED.into());
                        }
                        let mut path = folders.clone();
                        path.push(file.name);
                        pending.push((file.id, path));
                    } else if !file.mime_type.starts_with("application/vnd.google-apps.")
                        && pf_imaging::is_supported(Path::new(&file.name))
                    {
                        photos.push(file.photo(&folders)?);
                    }
                }
                let Some(next) = page.next_page_token else {
                    break;
                };
                if next.is_empty() || !tokens.insert(next.clone()) {
                    return Err(INCOMPLETE.into());
                }
                token = Some(next);
            }
        }
        Ok(photos)
    }

    async fn download(&self, photo: &RemotePhoto, path: &Path) -> Result<(), String> {
        let request = self.file(&photo.id)?.query(&[("alt", "media")]);
        let mut response = self.get(request).await?;
        let (file, tmp) = tempfile::NamedTempFile::new_in(path.parent().ok_or(STORAGE)?)
            .map_err(|_| STORAGE)?
            .into_parts();
        let mut output = tokio::fs::File::from_std(file);
        let mut remaining = photo.size;
        let mut hash = Sha256::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| CHANGED)? {
            remaining = remaining.checked_sub(chunk.len() as u64).ok_or(CHANGED)?;
            output.write_all(&chunk).await.map_err(|_| STORAGE)?;
            hash.update(&chunk);
        }
        if remaining != 0
            || photo
                .version
                .strip_prefix("sha256:")
                .is_some_and(|sum| !hex::encode(hash.finalize()).eq_ignore_ascii_case(sum))
        {
            return Err(CHANGED.into());
        }
        output.flush().await.map_err(|_| STORAGE)?;
        drop(output);
        tmp.persist_noclobber(path).map_err(|_| STORAGE)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use axum::{Json, Router, extract::Query, http::HeaderMap, response::Redirect, routing::get};
    use serde_json::json;

    use super::*;

    #[test]
    fn parses_account_links_without_accepting_other_hosts_or_search_expressions() {
        let id = "ABC_42-X";
        assert_eq!(folder_id(id).unwrap(), id);
        for path in ["drive/folders", "drive/u/2/folders", "drive/mobile/folders"] {
            let link = format!("https://drive.google.com/{path}/{id}/?usp=sharing");
            assert_eq!(folder_id(&link).unwrap(), id);
        }
        for bad in [
            "root",
            "../folder",
            "x' or trashed = true",
            "https://drive.google.com@other.example/drive/folders/ABC",
            "https://drive.google.com/file/d/ABC/view",
            "https://drive.google.com/drive/folders/abc%2Fdef",
        ] {
            assert!(folder_id(bad).is_err());
        }
    }

    async fn mock(routes: Router) -> GoogleDrive {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut drive = GoogleDrive::new("fixture-token".to_string()).unwrap();
        drive.files = format!("http://{}/files", socket.local_addr().unwrap());
        let router = routes.route(
            "/files/trip",
            get(|| async {
                Json(json!({
                    "id":"trip","name":"Album","mimeType":FOLDER,"driveId":"shared",
                    "capabilities":{"canListChildren":true}
                }))
            }),
        );
        tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
        drive
    }

    type Params = Query<HashMap<String, String>>;

    #[tokio::test]
    async fn shared_drive_walks_all_pages_and_downloads_the_selected_id() {
        async fn listing(headers: HeaderMap, params: Params) -> Json<serde_json::Value> {
            assert_eq!(headers["authorization"], "Bearer fixture-token");
            assert_eq!(params["supportsAllDrives"], "true");
            assert_eq!(params["includeItemsFromAllDrives"], "true");
            assert_eq!(params["corpora"], "drive");
            assert_eq!(params["driveId"], "shared");
            if params["q"].starts_with("'trip'") {
                if !params.contains_key("pageToken") {
                    return Json(json!({"files": [], "nextPageToken": "a+b="}));
                }
                assert_eq!(params["pageToken"], "a+b=");
                return Json(json!({"files": [
                    {"id":"nested", "name":"Day 1", "mimeType":FOLDER,
                     "capabilities":{"canListChildren":true}},
                    {"id":"link", "name":"link.jpg", "mimeType":"application/vnd.google-apps.shortcut"},
                    {"id":"gone", "name":"gone.jpg", "mimeType":"image/jpeg", "trashed":true},
                    {"id":"movie", "name":"video.mp4", "mimeType":"video/mp4"}
                ]}));
            }
            assert!(params["q"].starts_with("'nested'"));
            assert!(!params.contains_key("pageToken"));
            let first = json!({
                "id":"A", "name":"pic.JPG", "mimeType":"image/jpeg", "size":"3", "version":"17",
                "capabilities":{"canDownload":true}
            });
            let mut second = first.clone();
            second["id"] = json!("B");
            second["sha256Checksum"] = json!(hex::encode(Sha256::digest(b"pic")));
            Json(json!({"files": [first, second]}))
        }

        let router = Router::new().route("/files", get(listing)).route(
            "/files/B",
            get(|params: Params| async move {
                assert_eq!(params["alt"], "media");
                assert_eq!(params["supportsAllDrives"], "true");
                "pic"
            }),
        );
        let drive = mock(router).await;
        let files = drive.list("trip").await.unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].folders, ["Day 1"]);
        assert_eq!(files[0].name, files[1].name);
        assert_eq!(files[0].version, "17");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("download.jpg");
        drive.download(&files[1], &path).await.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"pic");
    }

    #[tokio::test]
    async fn incomplete_search_cannot_replace_an_existing_gallery() {
        let drive = mock(Router::new().route(
            "/files",
            get(|| async { Json(json!({"files":[], "incompleteSearch":true})) }),
        ))
        .await;
        assert!(matches!(drive.list("trip").await, Err(msg) if msg == INCOMPLETE));
    }

    #[tokio::test]
    async fn permission_lost_on_a_later_page_invalidates_the_whole_result() {
        let drive = mock(Router::new().route(
            "/files",
            get(|params: Params| async move {
                if params.contains_key("pageToken") {
                    return Json(json!({"files": [{
                        "id":"locked", "name":"locked.jpg", "mimeType":"image/jpeg",
                        "capabilities":{"canDownload":false}
                    }]}));
                }
                Json(json!({"nextPageToken":"more", "files":[{
                    "id":"A", "name":"ok.jpg", "mimeType":"image/jpeg", "size":"3",
                    "version":"17", "capabilities":{"canDownload":true}
                }]}))
            }),
        ))
        .await;
        assert!(matches!(drive.list("trip").await, Err(msg) if msg == DENIED));
    }

    #[tokio::test]
    async fn failed_or_changed_downloads_leave_no_partial_files_and_never_overwrite() {
        let drive = mock(
            Router::new()
                .route("/files/short", get(|| async { "ab" }))
                .route("/files/long", get(|| async { "abcd" }))
                .route("/files/changed", get(|| async { "def" }))
                .route(
                    "/files/expired",
                    get(|| async { (StatusCode::UNAUTHORIZED, "secret") }),
                )
                .route(
                    "/files/redirect",
                    get(|| async { Redirect::temporary("/files/good") }),
                )
                .route("/files/good", get(|| async { "abc" })),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved.jpg");
        let mut photo = RemotePhoto {
            id: String::new(),
            folders: vec![],
            name: "test.jpg".into(),
            size: 3,
            version: format!("sha256:{}", hex::encode(Sha256::digest(b"abc"))),
        };
        for id in ["short", "long", "changed", "expired", "redirect"] {
            photo.id = id.into();
            let error = drive.download(&photo, &path).await.unwrap_err();
            if id == "expired" {
                assert_eq!(error, EXPIRED);
            }
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
        std::fs::write(&path, b"original").unwrap();
        photo.id = "good".into();
        assert!(drive.download(&photo, &path).await.is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"original");
    }
}
