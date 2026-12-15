use super::*;
use axum::{
    Json,
    routing::{get, post},
};
use std::fs;

async fn import(app: &TestApp, cookie: &str) -> Value {
    let body = json!({"folder":"https://drive.google.com/drive/folders/trip", "service":false});
    let started = expect_json(
        api(app, "POST", "/drive/import", Some(cookie), Some(body)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(started["folder"], "trip");
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let status = expect_json(
                api(app, "GET", "/drive", Some(cookie), None).await,
                StatusCode::OK,
            )
            .await;
            if status["busy"] == false {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn drive_oauth_import_index_refresh_and_disconnect() {
    let mut app = test_app().await;
    let seeded = app
        .seed_event("Fixture", "pw", &[photo("a.png", RED, GREEN)])
        .await;
    let image = fs::read(Path::new(&seeded.photo_dir).join("a.png")).unwrap();
    let size = image.len().to_string();
    let downloads = Arc::new(AtomicUsize::new(0));
    let counter = downloads.clone();
    let server = Router::new()
        .route("/token",post(|| async {Json(json!({"access_token":"fake-access","refresh_token":"fake-refresh","expires_in":3600}))}))
        .route("/files/trip",get(|| async {Json(json!({"id":"trip","name":"Trip","mimeType":"application/vnd.google-apps.folder","capabilities":{"canListChildren":true}}))}))
        .route("/files",get(move || async move {Json(json!({"files":[{"name":"a.png","id":"p","mimeType":"image/png","version":"1","size":size,"capabilities":{"canDownload":true}}]}))}))
        .route("/files/p",get(move || async move {counter.fetch_add(1,Ordering::SeqCst);image}));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, server).await.unwrap() });
    app.state.drive = Arc::new(crate::admin::drive::Drive::fixture(&base));
    app.rebuild_routers();
    let config = app.state.cfg.data_dir.join("connectors");
    fs::create_dir(&config).unwrap();
    let redirect = "http://localhost:8470/admin/";
    fs::write(config.join("google-client.json"),json!({"web":{"client_id":"client","client_secret":"fake-secret","redirect_uris":[redirect]}}).to_string()).unwrap();
    let cookie = app.admin_cookie().await;
    let start = expect_json(
        api(
            &app,
            "POST",
            "/drive/start",
            Some(&cookie),
            Some(json!({"redirect_uri":redirect})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let url = url::Url::parse(start["url"].as_str().unwrap()).unwrap();
    let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;
    let callback = json!({"state":state,"code":"example"});
    assert_eq!(
        api(&app, "POST", "/drive/finish", Some(&cookie), Some(callback))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    let first = import(&app, &cookie).await;
    assert!(first["error"].is_null(), "{first}");
    assert!(!first.to_string().contains("fake-"));
    let dir = Path::new(first["imports"][0]["photo_dir"].as_str().unwrap());
    let event = create_event(&app, &cookie, "Imported", dir).await;
    let id = event["id"].as_i64().unwrap();
    let path = format!("/events/{id}/index");
    assert_eq!(
        api(
            &app,
            "POST",
            &path,
            Some(&cookie),
            Some(json!({"action":"start"}))
        )
        .await
        .status(),
        StatusCode::OK
    );
    let done = wait_index(&app, &cookie, id, "done").await;
    assert_eq!(done["errors"], 0);
    assert_eq!(done["total"], 1);
    assert_eq!(import(&app, &cookie).await["imports"][0]["count"], 1);
    assert_eq!(downloads.load(Ordering::SeqCst), 1);
    assert_eq!(
        api(&app, "POST", "/drive/disconnect", Some(&cookie), None)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    let disconnected = import(&app, &cookie).await;
    assert_eq!(disconnected["connected"], false);
    assert!(disconnected["error"].is_string());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    assert_eq!(
        call(
            &app.public,
            Request::get("/admin/api/drive")
                .body(Body::empty())
                .unwrap()
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
}
