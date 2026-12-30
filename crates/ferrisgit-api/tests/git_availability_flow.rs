// What someone without an account can send to the Git endpoint must not keep the others from cloning and pushing.

mod common;

use std::time::Duration;

use common::{Options, spawn_with};
use reqwest::StatusCode;
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Opens a request and sends the start of its body, never the rest.
async fn unfinished_request(addr: std::net::SocketAddr, path: &str) -> TcpStream {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(
            format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    stream
}

#[sqlx::test(migrations = "../../migrations")]
async fn unfinished_anonymous_requests_do_not_hold_up_the_others(pool: PgPool) {
    let server = spawn_with(pool, Options::default(), |_| {}).await;
    let mut held = vec![];
    for service in ["git-upload-pack", "git-receive-pack"] {
        for _ in 0..12 {
            held.push(
                unfinished_request(server.addr, &format!("/nobody/nothing.git/{service}")).await,
            );
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;

    let answer = tokio::time::timeout(
        Duration::from_secs(5),
        server
            .client
            .get(format!(
                "http://{}/nobody/nothing.git/info/refs?service=git-upload-pack",
                server.addr
            ))
            .send(),
    )
    .await
    .expect("another Git request waits behind the unfinished ones")
    .unwrap();
    assert_eq!(answer.status(), StatusCode::UNAUTHORIZED);

    // Refused from its headers, without waiting for a body.
    let mut first = [0u8; 12];
    tokio::time::timeout(Duration::from_secs(5), held[0].read_exact(&mut first))
        .await
        .expect("no answer before the end of the body")
        .unwrap();
    assert_eq!(&first, b"HTTP/1.1 401");
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_the_requests_of_the_git_protocol_are_served(pool: PgPool) {
    let server = spawn_with(pool, Options::default(), |_| {}).await;
    for path in [
        "info/refs",
        "info/refs?service=git%2Dreceive-pack",
        "info/refs?service=git-upload-pack&service=git-receive-pack",
        "info/refs?service=git-upload-archive",
        "HEAD",
        "objects/info/packs",
        "config",
    ] {
        let response = server
            .client
            .get(format!("http://{}/nobody/nothing.git/{path}", server.addr))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}
