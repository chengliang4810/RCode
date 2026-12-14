use gcode_ai::{Client, Error, Protocol};
use serde_json::json;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

async fn discover(
    protocol: Protocol,
    query: &str,
    pages: Vec<(u16, String)>,
) -> (Result<Vec<String>, Error>, Vec<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/proxy/v1{query}", listener.local_addr().unwrap());
    let key = std::process::id().to_string();
    let client = Client::new(protocol, &url, &key).unwrap();
    let server = tokio::spawn(async move {
        let mut paths = Vec::new();
        for (status, body) in pages {
            let (socket, _) = listener.accept().await.unwrap();
            let mut input = BufReader::new(socket);
            let mut line = String::new();
            input.read_line(&mut line).await.unwrap();
            assert!(line.starts_with("GET "));
            paths.push(line.split_whitespace().nth(1).unwrap().to_owned());
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(input.read_line(&mut headers).await.unwrap(), 0);
            }
            let headers = headers.to_lowercase();
            if protocol == Protocol::Anthropic {
                assert!(headers.contains("anthropic-version: 2023-06-01"));
                assert!(headers.contains(&format!("x-api-key: {key}")));
            } else {
                assert!(headers.contains(&format!("authorization: bearer {key}")));
            }
            let response = format!(
                "HTTP/1.1 {status} Result\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            input
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
        }
        paths
    });
    let result = client.models().await;
    let paths = tokio::time::timeout(std::time::Duration::from_secs(2), server)
        .await
        .expect("missing expected model request")
        .unwrap();
    (result, paths)
}

fn more(cursor: &str) -> (u16, String) {
    (
        200,
        json!({"data":[{"id":" z "},null],"has_more":true,"last_id":cursor,
        "next":"https://example.invalid/untrusted"})
        .to_string(),
    )
}

#[tokio::test]
async fn cursor_uses_the_same_endpoint_and_preserves_raw_query_and_auth() {
    for (protocol, field) in [
        (Protocol::Anthropic, "after_id"),
        (Protocol::Chat, "after"),
        (Protocol::Responses, "after"),
    ] {
        let query = "tag=a%20b&tag=b%2Fc&flag";
        let last = json!({"data":[{"id":"a"},{"id":"z"}],"has_more":false,"last_id":"stop"});
        let (models, paths) = discover(
            protocol,
            &format!("?{query}&{field}=start"),
            vec![more("id/+&?"), more("second"), (200, last.to_string())],
        )
        .await;
        assert_eq!(models.unwrap(), ["a", "z"]);
        let base = format!("/proxy/v1/models?{query}&{field}=");
        assert_eq!(
            paths,
            ["start", "id%2F%2B%26%3F", "second"].map(|id| format!("{base}{id}"))
        );
    }
}

#[tokio::test]
async fn broken_pages_never_return_partial_models() {
    for body in [
        r#"{"data":[{"id":"x"}],"has_more":true}"#,
        r#"{"data":[{"id":"x"}],"has_more":true,"last_id":" "}"#,
        r#"{"data":[],"has_more":true,"last_id":"c"}"#,
        r#"{"data":[],"has_more":"false"}"#,
        "{",
    ] {
        let (result, _) =
            discover(Protocol::Anthropic, "", vec![more("a"), (200, body.into())]).await;
        assert_eq!(result.unwrap_err(), Error::Malformed);
    }
    let (result, _) = discover(Protocol::Chat, "", vec![more("a"), (403, String::new())]).await;
    assert_eq!(result.unwrap_err(), Error::Status(403));
}

#[tokio::test]
async fn repeated_and_endless_cursors_are_bounded() {
    let (result, _) = discover(
        Protocol::Anthropic,
        "?after_id=first",
        vec![more("a"), more("first")],
    )
    .await;
    assert_eq!(result.unwrap_err(), Error::Malformed);
    let pages = (0..100).map(|n| more(&n.to_string())).collect();
    let (result, _) = discover(Protocol::Responses, "", pages).await;
    assert_eq!(result.unwrap_err(), Error::TooLarge);
}
