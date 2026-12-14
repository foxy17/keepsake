use std::{
    io::Write,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    time::Duration,
};

use axum::extract::{Json, State};
use pf_core::{config::UPLOAD_FREE_SPACE_MIN, sources, types::EventId};
use tokio::{
    net::{TcpStream, lookup_host},
    time::timeout,
};

use super::{ApiPath, load_event, tunnel::tunnel_status};
use crate::{
    auth::AdminSession,
    error::{ApiError, ApiResult, db},
    guest::{ExactPath, open_inside},
    state::AppState,
};

#[derive(serde::Serialize)]
pub(super) struct Checks {
    gallery_only: bool,
    photo_dir: String,
    data_dir: PathBuf,
    host_photos: Option<String>,
    host_data: Option<String>,
    readable: bool,
    checked: usize,
    unavailable: usize,
    writable: bool,
    low_space: Option<bool>,
    guest_port: u16,
    listening: bool,
    domain: Option<String>,
    resolves: Option<bool>,
}

fn probe(dir: &Path) -> std::io::Result<()> {
    let mut file = tempfile::tempfile_in(dir)?;
    file.write_all(b"ok")?;
    file.sync_data()
}

const WAIT: Duration = Duration::from_secs(3);

async fn resolves(domain: Option<&str>) -> Option<bool> {
    let name = domain?;
    Some(match timeout(WAIT, lookup_host((name, 443))).await {
        Ok(Ok(mut ips)) => ips.next().is_some(),
        _ => false,
    })
}

pub(super) async fn run(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<Checks>> {
    let event = load_event(&state, id).await?;
    let tunnel = tunnel_status(&state).await?;
    let domain = tunnel
        .permanent_url
        .or(tunnel.url)
        .and_then(|url| url.parse::<axum::http::Uri>().ok())
        .and_then(|uri| uri.host().map(str::to_owned));
    let guest_port = state.guest_port();
    let bind = state.cfg.bind;
    let ip = match bind {
        IpAddr::V4(a) if a.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(a) if a.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        _ => bind,
    };
    let photos = db(&state, move |s| s.list_photos(id, 0, 50)).await?;
    let checked = photos.len();
    let dir = PathBuf::from(&event.photo_dir);
    let uploads = state.uploads_dir();
    let cfg = state.cfg.clone();
    let files = tokio::task::spawn_blocking(move || {
        let unavailable = photos
            .iter()
            .filter(|photo| {
                let (root, rel) = sources::resolve(&dir, &uploads, id, &photo.rel_path);
                open_inside(&root, rel, ExactPath::No).is_err()
            })
            .count();
        let data = &state.cfg.data_dir;
        let free = state.upload_gate.free_space(data);
        (
            dir.read_dir().is_ok(),
            unavailable,
            probe(data).is_ok(),
            free,
        )
    });
    let (dns, guest, files) = tokio::join!(
        resolves(domain.as_deref()),
        timeout(WAIT, TcpStream::connect((ip, guest_port))),
        files
    );
    let (readable, unavailable, writable, free) = files.map_err(ApiError::internal)?;
    Ok(Json(Checks {
        gallery_only: cfg.gallery_only,
        readable,
        photo_dir: event.photo_dir,
        data_dir: cfg.data_dir.clone(),
        host_photos: std::env::var("KEEPSAKE_HOST_PHOTOS").ok(),
        host_data: std::env::var("KEEPSAKE_HOST_DATA").ok(),
        checked,
        unavailable,
        writable,
        low_space: free.map(|bytes| bytes < UPLOAD_FREE_SPACE_MIN),
        guest_port,
        domain,
        resolves: dns,
        listening: matches!(guest, Ok(Ok(_))),
    }))
}
