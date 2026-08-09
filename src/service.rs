use std::pin::pin;

use futures_util::{Stream, StreamExt};
use reqwest::{Response, header::CONTENT_TYPE};
use serde_json::Value;
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::{Error, Result};

pub const MAX_RESPONSE_BODY_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_EVENT_BYTES: usize = 1024 * 1024;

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

pub async fn read_structured_response(response: Response) -> Result<Value> {
    if !response.status().is_success() {
        return Err(Error::Api(response.status().as_u16()));
    }
    let kind = response_kind(&response);
    if kind == ResponseKind::Empty {
        return Ok(Value::Null);
    }
    if matches!(kind, ResponseKind::Binary | ResponseKind::EventStream) {
        return Err(Error::InvalidResponse(
            "expected a structured response".into(),
        ));
    }
    let bytes = read_bounded(response, MAX_RESPONSE_BODY_BYTES).await?;
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    match kind {
        ResponseKind::Json => serde_json::from_slice(&bytes)
            .map_err(|_| Error::InvalidResponse("JSON response is malformed".into())),
        ResponseKind::Text => String::from_utf8(bytes)
            .map(Value::String)
            .map_err(|_| Error::InvalidResponse("text response is not UTF-8".into())),
        ResponseKind::Empty | ResponseKind::Binary | ResponseKind::EventStream => {
            unreachable!("response kind was checked above")
        }
    }
}

pub async fn write_event_stream<W>(
    response: Response,
    writer: &mut W,
    json: bool,
    kind: &str,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    if !response.status().is_success() {
        return Err(Error::Api(response.status().as_u16()));
    }
    if response_kind(&response) != ResponseKind::EventStream {
        return Err(Error::InvalidResponse(
            "expected a server-sent event stream".into(),
        ));
    }
    let mut stream = pin!(response.bytes_stream());
    let mut pending = Vec::<u8>::new();
    let mut event = ServerSentEvent::default();
    while let Some(chunk) = stream.next().await {
        pending.extend_from_slice(&chunk.map_err(Error::Request)?);
        while let Some(index) = pending.iter().position(|byte| *byte == b'\n') {
            let mut line = pending.drain(..=index).collect::<Vec<_>>();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            process_event_line(&line, &mut event, writer, json, kind).await?;
        }
        if pending.len() > MAX_EVENT_BYTES {
            return Err(Error::InvalidResponse(
                "server-sent event exceeds the size limit".into(),
            ));
        }
    }
    if !pending.is_empty() {
        process_event_line(&pending, &mut event, writer, json, kind).await?;
    }
    emit_event(&mut event, writer, json, kind).await?;
    Ok(())
}

#[derive(Default)]
struct ServerSentEvent {
    id: Option<String>,
    event: Option<String>,
    data: Vec<String>,
    bytes: usize,
}

async fn process_event_line<W>(
    line: &[u8],
    event: &mut ServerSentEvent,
    writer: &mut W,
    json: bool,
    kind: &str,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    if line.is_empty() {
        return emit_event(event, writer, json, kind).await;
    }
    event.bytes = event
        .bytes
        .checked_add(line.len() + 1)
        .ok_or_else(|| Error::InvalidResponse("server-sent event is too large".into()))?;
    if event.bytes > MAX_EVENT_BYTES {
        return Err(Error::InvalidResponse(
            "server-sent event exceeds the size limit".into(),
        ));
    }
    let line = std::str::from_utf8(line)
        .map_err(|_| Error::InvalidResponse("server-sent event is not UTF-8".into()))?;
    if line.starts_with(':') {
        return Ok(());
    }
    let (field, value) = line.split_once(':').map_or((line, ""), |(field, value)| {
        (field, value.strip_prefix(' ').unwrap_or(value))
    });
    match field {
        "id" => event.id = Some(value.to_owned()),
        "event" => event.event = Some(value.to_owned()),
        "data" => event.data.push(value.to_owned()),
        _ => {}
    }
    Ok(())
}

async fn emit_event<W>(
    event: &mut ServerSentEvent,
    writer: &mut W,
    json: bool,
    kind: &str,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    if event.id.is_none() && event.event.is_none() && event.data.is_empty() {
        return Ok(());
    }
    let data = event.data.join("\n");
    if json {
        let data = serde_json::from_str::<Value>(&data).unwrap_or(Value::String(data));
        let source = serde_json::json!({
            "id": event.id,
            "event": event.event,
            "data": data,
        });
        let mut line = serde_json::to_vec(&crate::presentation::envelope(kind, true, &source))
            .map_err(|error| Error::Io(std::io::Error::other(error)))?;
        line.push(b'\n');
        writer.write_all(&line).await.map_err(Error::Io)?;
    } else {
        let mut line = String::new();
        if let Some(name) = event.event.as_deref() {
            line.push('[');
            line.push_str(&crate::presentation::sanitize_terminal(name));
            line.push_str("] ");
        }
        if let Some(id) = event.id.as_deref() {
            line.push('#');
            line.push_str(&crate::presentation::sanitize_terminal(id));
            line.push(' ');
        }
        line.push_str(&crate::presentation::sanitize_terminal(&data));
        line.push('\n');
        writer.write_all(line.as_bytes()).await.map_err(Error::Io)?;
    }
    writer.flush().await.map_err(Error::Io)?;
    *event = ServerSentEvent::default();
    Ok(())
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

    #[tokio::test]
    async fn structured_reader_handles_json_text_and_empty_responses() {
        let response = fixture_response("application/json", b"{\"ok\":true}").await;
        assert_eq!(
            read_structured_response(response).await.unwrap()["ok"],
            true
        );

        let response = fixture_response("text/plain", b"done").await;
        assert_eq!(read_structured_response(response).await.unwrap(), "done");

        let response = fixture_response("application/json", b"").await;
        assert_eq!(
            read_structured_response(response).await.unwrap(),
            Value::Null
        );
    }

    #[tokio::test]
    async fn event_stream_can_render_human_lines_and_json_envelopes() {
        let mut event = ServerSentEvent {
            id: Some("7".into()),
            event: Some("order".into()),
            data: vec!["{\"state\":\"filled\"}".into()],
            bytes: 0,
        };
        let mut human = Vec::new();
        emit_event(&mut event, &mut human, false, "order-event")
            .await
            .unwrap();
        assert_eq!(human, b"[order] #7 {\"state\":\"filled\"}\n");

        let mut event = ServerSentEvent {
            id: Some("7".into()),
            event: Some("order".into()),
            data: vec!["{\"state\":\"filled\"}".into()],
            bytes: 0,
        };
        let mut ndjson = Vec::new();
        emit_event(&mut event, &mut ndjson, true, "order-event")
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&ndjson).unwrap();
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["kind"], "order-event");
        assert_eq!(value["source"]["data"]["state"], "filled");
    }

    #[tokio::test]
    async fn multiline_event_limit_counts_all_data_lines() {
        let mut event = ServerSentEvent::default();
        let mut output = tokio::io::sink();
        let line = vec![b'a'; MAX_EVENT_BYTES / 2];
        process_event_line(&line, &mut event, &mut output, false, "event")
            .await
            .unwrap();
        assert!(
            process_event_line(&line, &mut event, &mut output, false, "event")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn human_event_output_sanitizes_id_event_and_data() {
        let mut event = ServerSentEvent {
            id: Some("7\u{1b}".into()),
            event: Some("order\u{7}".into()),
            data: vec!["text\u{1b}".into()],
            bytes: 0,
        };
        let mut output = Vec::new();
        emit_event(&mut event, &mut output, false, "event")
            .await
            .unwrap();
        assert!(!output.contains(&0x1b));
        assert!(!output.contains(&0x07));
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "[order\\u{7}] #7\\u{1b} text\\u{1b}\n"
        );
    }

    async fn fixture_response(content_type: &str, body: &'static [u8]) -> Response {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let content_type = content_type.to_owned();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
        });
        reqwest::get(format!("http://{address}/")).await.unwrap()
    }
}
