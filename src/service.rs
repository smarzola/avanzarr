use std::pin::pin;

use futures_util::{Stream, StreamExt};
use reqwest::{Response, header::CONTENT_TYPE};
use serde_json::Value;
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::{Error, Result};

pub const MAX_RESPONSE_BODY_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResponseKind {
    Empty,
    Json,
    Text,
    Binary,
    EventStream,
}

#[must_use]
pub fn response_kind(response: &Response) -> ResponseKind {
    if response.status().as_u16() == 204 || response.content_length() == Some(0) {
        return ResponseKind::Empty;
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let kind = classify_content_type(content_type);
    if kind == ResponseKind::Empty {
        ResponseKind::Binary
    } else {
        kind
    }
}

#[must_use]
pub fn classify_content_type(content_type: &str) -> ResponseKind {
    let media_type = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if media_type == "text/event-stream" {
        ResponseKind::EventStream
    } else if media_type == "application/json" || media_type.ends_with("+json") {
        ResponseKind::Json
    } else if media_type.starts_with("text/") {
        ResponseKind::Text
    } else if media_type.is_empty() {
        ResponseKind::Empty
    } else {
        ResponseKind::Binary
    }
}

pub async fn write_response<W>(response: Response, writer: &mut W) -> Result<ResponseKind>
where
    W: AsyncWrite + Unpin,
{
    if !response.status().is_success() {
        return Err(Error::Api(response.status().as_u16()));
    }
    let kind = response_kind(&response);
    if kind == ResponseKind::Empty {
        return Ok(kind);
    }
    if kind == ResponseKind::EventStream {
        let stream = response
            .bytes_stream()
            .map(|result| result.map_err(Error::Request));
        write_stream(stream, writer).await?;
        return Ok(kind);
    }
    let bytes = read_bounded(response, MAX_RESPONSE_BODY_BYTES).await?;
    if bytes.is_empty() {
        return Ok(ResponseKind::Empty);
    }
    let rendered = render_buffered(kind, &bytes)?;
    writer.write_all(&rendered).await.map_err(Error::Io)?;
    writer.flush().await.map_err(Error::Io)?;
    Ok(kind)
}

async fn read_bounded(response: Response, limit: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(Error::InvalidResponse(
            "response body exceeds the size limit".into(),
        ));
    }
    let stream = response
        .bytes_stream()
        .map(|result| result.map_err(Error::Request));
    collect_stream(stream, limit).await
}

async fn collect_stream<S>(stream: S, limit: usize) -> Result<Vec<u8>>
where
    S: Stream<Item = Result<bytes::Bytes>>,
{
    let mut stream = pin!(stream);
    let mut body = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(Error::InvalidResponse(
                "response body exceeds the size limit".into(),
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn write_stream<S, W>(stream: S, writer: &mut W) -> Result<()>
where
    S: Stream<Item = Result<bytes::Bytes>>,
    W: AsyncWrite + Unpin,
{
    let mut stream = pin!(stream);
    while let Some(chunk) = stream.next().await {
        writer.write_all(&chunk?).await.map_err(Error::Io)?;
        writer.flush().await.map_err(Error::Io)?;
    }
    Ok(())
}

fn render_buffered(kind: ResponseKind, bytes: &[u8]) -> Result<Vec<u8>> {
    match kind {
        ResponseKind::Empty => Ok(Vec::new()),
        ResponseKind::Json => {
            let value: Value = serde_json::from_slice(bytes)
                .map_err(|_| Error::InvalidResponse("JSON response is malformed".into()))?;
            let mut rendered = serde_json::to_vec_pretty(&value).map_err(|_| {
                Error::InvalidResponse("JSON response could not be rendered".into())
            })?;
            rendered.push(b'\n');
            Ok(rendered)
        }
        ResponseKind::Text | ResponseKind::Binary | ResponseKind::EventStream => Ok(bytes.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[test]
    fn classifies_all_supported_response_types() {
        assert_eq!(
            classify_content_type("application/json"),
            ResponseKind::Json
        );
        assert_eq!(
            classify_content_type("application/problem+json; charset=utf-8"),
            ResponseKind::Json
        );
        assert_eq!(classify_content_type("text/plain"), ResponseKind::Text);
        assert_eq!(
            classify_content_type("application/pdf"),
            ResponseKind::Binary
        );
        assert_eq!(
            classify_content_type("text/event-stream"),
            ResponseKind::EventStream
        );
        assert_eq!(classify_content_type(""), ResponseKind::Empty);
    }

    #[test]
    fn fixture_bodies_render_without_type_confusion() {
        let json = include_bytes!("../tests/fixtures/response.json");
        let rendered = render_buffered(ResponseKind::Json, json).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&rendered).unwrap()["ok"],
            true
        );
        assert_eq!(
            render_buffered(
                ResponseKind::Text,
                include_bytes!("../tests/fixtures/response.txt")
            )
            .unwrap(),
            include_bytes!("../tests/fixtures/response.txt")
        );
        assert_eq!(
            render_buffered(
                ResponseKind::Binary,
                include_bytes!("../tests/fixtures/response.bin")
            )
            .unwrap(),
            include_bytes!("../tests/fixtures/response.bin")
        );
        assert_eq!(
            render_buffered(
                ResponseKind::EventStream,
                include_bytes!("../tests/fixtures/response.sse")
            )
            .unwrap(),
            include_bytes!("../tests/fixtures/response.sse")
        );
        assert!(
            render_buffered(ResponseKind::Empty, b"")
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn bounded_collection_stops_after_the_limit() {
        let chunks = stream::iter([Ok(bytes::Bytes::from_static(b"1234"))]);
        assert_eq!(collect_stream(chunks, 4).await.unwrap(), b"1234");

        let chunks = stream::iter([
            Ok(bytes::Bytes::from_static(b"1234")),
            Ok(bytes::Bytes::from_static(b"5")),
        ]);
        assert!(collect_stream(chunks, 3).await.is_err());
    }

    #[tokio::test]
    async fn event_stream_fixture_is_forwarded_byte_for_byte() {
        let fixture = include_bytes!("../tests/fixtures/response.sse");
        let chunks = stream::iter(
            fixture
                .chunks(7)
                .map(|chunk| Ok::<_, Error>(bytes::Bytes::copy_from_slice(chunk))),
        );
        let mut output = Vec::new();
        write_stream(chunks, &mut output).await.unwrap();
        assert_eq!(output, fixture);
    }

    #[tokio::test]
    async fn chunked_json_success_with_no_bytes_is_empty() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n0\r\n\r\n",
                )
                .await
                .unwrap();
        });
        let response = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://{address}/empty"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.content_length(), None);
        let mut output = Vec::new();
        assert_eq!(
            write_response(response, &mut output).await.unwrap(),
            ResponseKind::Empty
        );
        assert!(output.is_empty());
        server.await.unwrap();
    }
}
