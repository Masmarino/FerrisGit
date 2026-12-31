mod common;

use sqlx::PgPool;

/// index.html has no content hash, so without no-cache a browser could keep an old shell pointing at old bundles. Hashed assets are left alone.
#[sqlx::test]
async fn the_html_shell_is_never_cached_but_a_hashed_asset_is_left_alone(pool: PgPool) {
    let app = common::spawn_app(pool).await;
    std::fs::write(app.static_dir.join("main-ABC123.js"), "console.log(1)").unwrap();
    let addr = app.addr;

    let client = reqwest::Client::new();

    let shell_res = client.get(format!("http://{addr}/")).send().await.unwrap();
    assert_eq!(
        shell_res.headers().get("cache-control").unwrap(),
        "no-cache"
    );

    let unmatched_route_res = client
        .get(format!("http://{addr}/some/deep/spa/route"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        unmatched_route_res.headers().get("cache-control").unwrap(),
        "no-cache",
        "the page fallback also serves the html shell and must not be cached either"
    );

    let asset_res = client
        .get(format!("http://{addr}/main-ABC123.js"))
        .send()
        .await
        .unwrap();
    assert!(
        asset_res.headers().get("cache-control").is_none(),
        "a real hashed asset must be left alone, not forced to no-cache"
    );
}

/// After an upgrade the new interface would show the keys of the texts that an old translation file lacks.
#[sqlx::test]
async fn a_file_that_can_change_under_its_name_is_always_revalidated(pool: PgPool) {
    let app = common::spawn_app(pool).await;
    let addr = app.addr;
    let client = reqwest::Client::new();
    for folder in ["i18n", "fonts"] {
        std::fs::create_dir(app.static_dir.join(folder)).unwrap();
    }
    for (file, revalidated) in [
        ("i18n/fr.json", true),
        ("theme.js", true),
        ("manifest.webmanifest", true),
        ("icon-512.png", true),
        ("chunk-0yInMHDH.js", false),
        ("styles-I3TYDZUU.css", false),
        ("fonts/ibm-plex-sans-400.woff2", false),
    ] {
        std::fs::write(app.static_dir.join(file), "content").unwrap();
        let url = format!("http://{addr}/{file}");
        let res = client.get(&url).send().await.unwrap();
        assert_eq!(res.status().as_u16(), 200, "{file}");
        let cache_control = res.headers().get("cache-control");
        assert_eq!(
            cache_control.map(|value| value.to_str().unwrap()),
            revalidated.then_some("no-cache"),
            "{file}"
        );
        // What makes revalidating cheap: an unchanged file isn't sent again.
        let etag = res.headers().get("etag").unwrap();
        let again = client.get(&url).header("if-none-match", etag);
        assert_eq!(again.send().await.unwrap().status().as_u16(), 304, "{file}");
    }
}

/// Pages are routes of the frontend, so the server answers 200: crawlers and uptime checks take a 404 at its word.
#[sqlx::test]
async fn a_page_answers_200_but_a_missing_file_stays_a_404(pool: PgPool) {
    let app = common::spawn_app(pool).await;
    std::fs::create_dir(app.static_dir.join("docs")).unwrap();
    let addr = app.addr;
    let client = reqwest::Client::new();
    let status = async |path: &str| {
        let res = client
            .get(format!("http://{addr}{path}"))
            .send()
            .await
            .unwrap();
        res.status().as_u16()
    };

    for page in [
        "/",
        "/login",
        "/index.html",
        "/repositories/acme/app",
        "/repositories/acme/app/-/blob/main/src/main.rs",
        "/repositories/acme/app/-/releases/v0.3.0",
        "/docs",
        "/docs/ci-cd/reference-yaml",
    ] {
        assert_eq!(status(page).await, 200, "{page} is a page");
    }
    for file in ["/chunk-OLD123.js", "/favicon.svg", "/docs/ci-cd/missing.md"] {
        assert_eq!(status(file).await, 404, "{file} is a missing file");
    }
    let unknown = client
        .get(format!("http://{addr}/api/no/such/route"))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status().as_u16(), 404);
    assert_eq!(
        unknown.json::<serde_json::Value>().await.unwrap(),
        serde_json::json!({ "error": "no such API route" })
    );
}
