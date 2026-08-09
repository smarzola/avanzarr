use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    sync::Arc,
    time::{Duration, Instant},
};

use reqwest::{
    Method as ReqwestMethod, Request, Response,
    header::{ACCEPT, CONTENT_TYPE, HeaderName, HeaderValue, ORIGIN, REFERER, USER_AGENT},
    redirect::{Action, Attempt, Policy},
};
use reqwest_cookie_store::CookieStoreMutex;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{sync::Mutex, time::sleep};
use url::Url;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{
    Error, Result,
    operation::{Access, Method, Operation, ParameterLocation},
};

pub const AVANZA_ORIGIN: &str = "https://www.avanza.se";
pub const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;
const USER_AGENT_VALUE: &str = concat!("avanzarr/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Default, Debug)]
pub struct OperationInput {
    pub parameters: BTreeMap<String, Vec<String>>,
    pub body: Option<Value>,
}

struct PreparedOperation {
    url: Url,
    headers: Vec<(HeaderName, HeaderValue)>,
    body: Option<Vec<u8>>,
}

#[derive(Clone)]
pub struct StoredSession {
    pub cookies: SecretString,
    pub security_token: Option<SecretString>,
    pub authentication_session: Option<SecretString>,
    pub push_subscription_id: Option<SecretString>,
    pub customer_id: Option<SecretString>,
}

impl std::fmt::Debug for StoredSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredSession")
            .field("cookies", &"[REDACTED]")
            .field(
                "security_token",
                &self.security_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "authentication_session",
                &self.authentication_session.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "push_subscription_id",
                &self.push_subscription_id.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "customer_id",
                &self.customer_id.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

impl StoredSession {
    pub fn encode(&self) -> Result<SecretString> {
        let envelope = SessionEnvelopeRef {
            version: 1,
            cookies: self.cookies.expose_secret(),
            security_token: self
                .security_token
                .as_ref()
                .map(ExposeSecret::expose_secret),
            authentication_session: self
                .authentication_session
                .as_ref()
                .map(ExposeSecret::expose_secret),
            push_subscription_id: self
                .push_subscription_id
                .as_ref()
                .map(ExposeSecret::expose_secret),
            customer_id: self.customer_id.as_ref().map(ExposeSecret::expose_secret),
        };
        serde_json::to_string(&envelope)
            .map(SecretString::from)
            .map_err(Error::SessionEncoding)
    }

    pub fn decode(value: &SecretString) -> Result<Self> {
        let mut envelope: SessionEnvelope =
            serde_json::from_str(value.expose_secret()).map_err(|_| Error::SessionInvalid)?;
        if envelope.version != 1 {
            return Err(Error::SessionInvalid);
        }
        Ok(Self {
            cookies: SecretString::from(std::mem::take(&mut envelope.cookies)),
            security_token: envelope.security_token.take().map(SecretString::from),
            authentication_session: envelope
                .authentication_session
                .take()
                .map(SecretString::from),
            push_subscription_id: envelope.push_subscription_id.take().map(SecretString::from),
            customer_id: envelope.customer_id.take().map(SecretString::from),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionEnvelopeRef<'a> {
    version: u8,
    cookies: &'a str,
    security_token: Option<&'a str>,
    authentication_session: Option<&'a str>,
    push_subscription_id: Option<&'a str>,
    customer_id: Option<&'a str>,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(rename_all = "camelCase")]
struct SessionEnvelope {
    version: u8,
    cookies: String,
    security_token: Option<String>,
    authentication_session: Option<String>,
    push_subscription_id: Option<String>,
    customer_id: Option<String>,
}

#[derive(Debug)]
struct RateLimiter {
    next_request: Mutex<Instant>,
    interval: Duration,
}

impl RateLimiter {
    fn new(interval: Duration) -> Self {
        Self {
            next_request: Mutex::new(Instant::now()),
            interval,
        }
    }

    async fn wait(&self) {
        let mut next_request = self.next_request.lock().await;
        let now = Instant::now();
        if *next_request > now {
            sleep(*next_request - now).await;
        }
        *next_request = Instant::now() + self.interval;
    }
}

pub struct HttpSession {
    origin: Url,
    client: reqwest::Client,
    cookies: Arc<CookieStoreMutex>,
    security_token: Option<SecretString>,
    authentication_session: Option<SecretString>,
    push_subscription_id: Option<SecretString>,
    customer_id: Option<SecretString>,
    rate_limiter: RateLimiter,
}

impl std::fmt::Debug for HttpSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HttpSession")
            .field("origin", &self.origin)
            .field("client", &"[REDACTED]")
            .field("cookies", &"[REDACTED]")
            .field(
                "security_token",
                &self.security_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "authentication_session",
                &self.authentication_session.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "push_subscription_id",
                &self.push_subscription_id.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "customer_id",
                &self.customer_id.as_ref().map(|_| "[REDACTED]"),
            )
            .finish_non_exhaustive()
    }
}

impl HttpSession {
    pub fn empty() -> Result<Self> {
        Self::new(
            Url::parse(AVANZA_ORIGIN).expect("constant Avanza origin is valid"),
            None,
        )
    }

    pub fn from_stored(stored: &StoredSession) -> Result<Self> {
        Self::new(
            Url::parse(AVANZA_ORIGIN).expect("constant Avanza origin is valid"),
            Some(stored),
        )
    }

    fn new(origin: Url, stored: Option<&StoredSession>) -> Result<Self> {
        let cookie_store = stored.map_or_else(
            || Ok(CookieStoreMutex::default()),
            |stored| {
                serde_json::from_str::<CookieStoreMutex>(stored.cookies.expose_secret())
                    .map_err(|_| Error::SessionInvalid)
            },
        )?;
        let cookies = Arc::new(cookie_store);
        let redirect_origin = origin.clone();
        let client = reqwest::Client::builder()
            .cookie_provider(Arc::clone(&cookies))
            .connect_timeout(Duration::from_secs(10))
            .redirect(Policy::custom(move |attempt| {
                same_origin_redirect(attempt, &redirect_origin)
            }))
            .no_proxy()
            .build()
            .map_err(Error::Request)?;
        Ok(Self {
            origin,
            client,
            cookies,
            security_token: stored.and_then(|value| value.security_token.clone()),
            authentication_session: stored.and_then(|value| value.authentication_session.clone()),
            push_subscription_id: stored.and_then(|value| value.push_subscription_id.clone()),
            customer_id: stored.and_then(|value| value.customer_id.clone()),
            rate_limiter: RateLimiter::new(Duration::from_millis(100)),
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(origin: Url) -> Result<Self> {
        Self::new(origin, None)
    }

    pub fn set_session_metadata(
        &mut self,
        security_token: Option<SecretString>,
        authentication_session: Option<SecretString>,
        push_subscription_id: Option<SecretString>,
        customer_id: Option<SecretString>,
    ) {
        self.security_token = security_token;
        self.authentication_session = authentication_session;
        self.push_subscription_id = push_subscription_id;
        self.customer_id = customer_id;
    }

    pub(crate) fn merge_session_metadata(
        &mut self,
        security_token: Option<SecretString>,
        push_subscription_id: Option<SecretString>,
        customer_id: Option<SecretString>,
    ) {
        if security_token.is_some() {
            self.security_token = security_token;
        }
        if push_subscription_id.is_some() {
            self.push_subscription_id = push_subscription_id;
        }
        if customer_id.is_some() {
            self.customer_id = customer_id;
        }
    }

    pub(crate) fn cookie_value(&self, name: &str) -> Result<Option<SecretString>> {
        let store = self.cookies.lock().map_err(|_| Error::StoreLock)?;
        Ok(store
            .get_request_values(&self.origin)
            .find(|(cookie_name, _)| *cookie_name == name)
            .map(|(_, value)| SecretString::from(value.to_owned())))
    }

    pub fn stored(&self) -> Result<StoredSession> {
        let cookies = serde_json::to_string(self.cookies.as_ref())
            .map(SecretString::from)
            .map_err(Error::SessionEncoding)?;
        Ok(StoredSession {
            cookies,
            security_token: self.security_token.clone(),
            authentication_session: self.authentication_session.clone(),
            push_subscription_id: self.push_subscription_id.clone(),
            customer_id: self.customer_id.clone(),
        })
    }

    pub fn build_request(&self, operation: &Operation, input: &OperationInput) -> Result<Request> {
        let prepared = self.prepare_operation(operation, input)?;
        if operation.access == Access::Authenticated && self.security_token.is_none() {
            return Err(Error::SessionInvalid);
        }

        let accept = if operation.streaming {
            "text/event-stream"
        } else {
            "application/json, text/plain, */*"
        };
        let mut request = self
            .client
            .request(reqwest_method(operation.method), prepared.url)
            .header(ACCEPT, accept)
            .header(USER_AGENT, USER_AGENT_VALUE)
            .header(ORIGIN, self.origin.as_str())
            .header(REFERER, self.origin.as_str());
        for (name, value) in prepared.headers {
            request = request.header(name, value);
        }
        if let Some(token) = &self.security_token {
            request = request.header("X-SecurityToken", token.expose_secret());
        }
        if let Some(authentication_session) = &self.authentication_session {
            request = request.header(
                "X-AuthenticationSession",
                authentication_session.expose_secret(),
            );
        }
        if let Some(body) = prepared.body {
            request = request.header(CONTENT_TYPE, "application/json").body(body);
        }
        if !operation.streaming {
            request = request.timeout(Duration::from_secs(30));
        }
        request.build().map_err(Error::Request)
    }

    /// Validate fixed operation input without requiring an authenticated session.
    pub fn validate_input(&self, operation: &Operation, input: &OperationInput) -> Result<()> {
        self.prepare_operation(operation, input).map(|_| ())
    }

    fn prepare_operation(
        &self,
        operation: &Operation,
        input: &OperationInput,
    ) -> Result<PreparedOperation> {
        if operation.mutation && !cfg!(feature = "write") {
            return Err(Error::OperationUnavailable(operation.id.into()));
        }
        if operation.access == Access::Authentication {
            return Err(Error::OperationUnavailable(operation.id.into()));
        }
        let (url, headers) = self.operation_url(operation, input)?;
        if operation.requires_body() && input.body.is_none() {
            return Err(Error::InvalidInput(format!(
                "operation {:?} requires a JSON body",
                operation.id
            )));
        }
        if !operation.allows_body() && input.body.is_some() {
            return Err(Error::InvalidInput(format!(
                "operation {:?} does not declare a JSON body",
                operation.id
            )));
        }
        let body = input.body.as_ref().map(serialize_body).transpose()?;
        Ok(PreparedOperation { url, headers, body })
    }

    pub async fn execute(&self, operation: &Operation, input: &OperationInput) -> Result<Response> {
        let request = self.build_request(operation, input)?;
        self.rate_limiter.wait().await;
        self.client.execute(request).await.map_err(Error::Request)
    }

    pub(crate) async fn auth_json(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Response> {
        let url = self.relative_url(path)?;
        let body = body.map(serialize_body).transpose()?;
        let mut request = self
            .client
            .request(reqwest_method(method), url)
            .header(ACCEPT, "application/json, text/plain, */*")
            .header(USER_AGENT, USER_AGENT_VALUE)
            .header(ORIGIN, self.origin.as_str())
            .header(REFERER, self.origin.as_str())
            .timeout(Duration::from_secs(30));
        if let Some(body) = body {
            request = request.header(CONTENT_TYPE, "application/json").body(body);
        }
        self.rate_limiter.wait().await;
        request.send().await.map_err(Error::Request)
    }

    pub(crate) async fn auth_relative_get(&self, path: &str) -> Result<Response> {
        self.auth_json(Method::Get, path, None).await
    }

    fn operation_url(
        &self,
        operation: &Operation,
        input: &OperationInput,
    ) -> Result<(Url, Vec<(HeaderName, HeaderValue)>)> {
        let declared = operation
            .parameters
            .iter()
            .map(|parameter| parameter.name)
            .collect::<BTreeSet<_>>();
        if let Some(unknown) = input
            .parameters
            .keys()
            .find(|name| !declared.contains(name.as_str()))
        {
            return Err(Error::InvalidInput(format!(
                "operation {:?} has no parameter {unknown:?}",
                operation.id
            )));
        }

        let mut path_parameters = BTreeMap::new();
        let mut query = Vec::new();
        let mut headers = Vec::new();
        for parameter in operation.parameters {
            let supplied = input.parameters.get(parameter.name);
            let values = if let Some(constant) = parameter.constant {
                vec![constant.to_owned()]
            } else {
                supplied.cloned().unwrap_or_default()
            };
            if parameter.required && values.is_empty() {
                return Err(Error::InvalidInput(format!(
                    "operation {:?} requires parameter {:?}",
                    operation.id, parameter.name
                )));
            }
            if !parameter.repeated && values.len() > 1 {
                return Err(Error::InvalidInput(format!(
                    "parameter {:?} may be supplied once",
                    parameter.name
                )));
            }
            match parameter.location {
                ParameterLocation::Path => {
                    if let Some(value) = values.first() {
                        if value.is_empty()
                            || matches!(value.as_str(), "." | "..")
                            || value.contains('\\')
                        {
                            return Err(Error::InvalidInput(format!(
                                "path parameter {:?} contains URL path syntax",
                                parameter.name
                            )));
                        }
                        path_parameters.insert(parameter.name, value.clone());
                    }
                }
                ParameterLocation::Query => {
                    query.extend(values.into_iter().map(|value| (parameter.name, value)));
                }
                ParameterLocation::Header => {
                    for value in values {
                        let name = HeaderName::try_from(parameter.name).map_err(|_| {
                            Error::InvalidInput(format!(
                                "invalid declared header {:?}",
                                parameter.name
                            ))
                        })?;
                        let value = HeaderValue::try_from(value).map_err(|_| {
                            Error::InvalidInput(format!(
                                "invalid value for header {:?}",
                                parameter.name
                            ))
                        })?;
                        headers.push((name, value));
                    }
                }
            }
        }
        let mut url = self.operation_path_url(operation, &path_parameters)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        Ok((url, headers))
    }

    fn operation_path_url(
        &self,
        operation: &Operation,
        values: &BTreeMap<&str, String>,
    ) -> Result<Url> {
        let mut url = self.origin.clone();
        url.set_path("/");
        let mut segments = url
            .path_segments_mut()
            .map_err(|()| Error::InvalidInput("origin cannot contain path segments".into()))?;
        segments.clear();
        for segment in operation.path.trim_start_matches('/').split('/') {
            if let Some(name) = segment
                .strip_prefix('{')
                .and_then(|value| value.strip_suffix('}'))
            {
                let value = values.get(name).ok_or_else(|| {
                    Error::InvalidInput(format!(
                        "operation {:?} has an unresolved path parameter",
                        operation.id
                    ))
                })?;
                segments.push(value);
            } else if segment.contains(['{', '}']) {
                return Err(Error::InvalidInput(format!(
                    "operation {:?} has an invalid path template",
                    operation.id
                )));
            } else {
                segments.push(segment);
            }
        }
        drop(segments);
        Ok(url)
    }

    fn relative_url(&self, path: &str) -> Result<Url> {
        if !path.starts_with('/') || path.starts_with("//") {
            return Err(Error::InvalidInput(
                "path must be same-origin and relative".into(),
            ));
        }
        let url = self
            .origin
            .join(path)
            .map_err(|_| Error::InvalidInput("invalid relative path".into()))?;
        if !same_origin(&url, &self.origin) {
            return Err(Error::InvalidInput("cross-origin URL rejected".into()));
        }
        Ok(url)
    }
}

fn reqwest_method(method: Method) -> ReqwestMethod {
    match method {
        Method::Get => ReqwestMethod::GET,
        Method::Post => ReqwestMethod::POST,
        Method::Put => ReqwestMethod::PUT,
        Method::Delete => ReqwestMethod::DELETE,
        Method::Patch => ReqwestMethod::PATCH,
    }
}

fn same_origin_redirect(attempt: Attempt<'_>, origin: &Url) -> Action {
    if attempt.previous().len() >= 10 {
        return attempt.error("too many redirects");
    }
    if same_origin(attempt.url(), origin) {
        attempt.follow()
    } else {
        attempt.stop()
    }
}

fn same_origin(left: &Url, right: &Url) -> bool {
    left.scheme() == right.scheme()
        && left.host_str() == right.host_str()
        && left.port_or_known_default() == right.port_or_known_default()
}

fn serialize_body(value: &Value) -> Result<Vec<u8>> {
    let mut writer = BoundedWriter::new(MAX_REQUEST_BODY_BYTES);
    if serde_json::to_writer(&mut writer, value).is_err() {
        return Err(Error::InvalidInput(format!(
            "JSON request body exceeds {MAX_REQUEST_BODY_BYTES} bytes"
        )));
    }
    Ok(writer.bytes)
}

struct BoundedWriter {
    bytes: Vec<u8>,
    limit: usize,
}

impl BoundedWriter {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
        }
    }
}

impl Write for BoundedWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.bytes.len().saturating_add(buffer.len()) > self.limit {
            return Err(std::io::Error::other("body limit exceeded"));
        }
        self.bytes.extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operation::find_operation;

    fn authenticated_session() -> HttpSession {
        let mut session =
            HttpSession::for_test(Url::parse("https://www.avanza.se").unwrap()).unwrap();
        session.set_session_metadata(
            Some(SecretString::from("csrf-secret".to_owned())),
            None,
            None,
            None,
        );
        session
    }

    #[test]
    fn builds_only_declared_and_encoded_paths() {
        let session = HttpSession::for_test(Url::parse("https://www.avanza.se").unwrap()).unwrap();
        let operation = find_operation("getStock").unwrap();
        let input = OperationInput {
            parameters: BTreeMap::from([("orderbookId".into(), vec!["a/b^c".into()])]),
            body: None,
        };
        let request = session.build_request(operation, &input).unwrap();
        assert_eq!(
            request.url().as_str(),
            "https://www.avanza.se/_api/market-guide/stock/a%2Fb^c"
        );
    }

    #[test]
    fn path_values_cannot_change_the_fixed_route() {
        let session = HttpSession::for_test(Url::parse("https://www.avanza.se").unwrap()).unwrap();
        let operation = find_operation("getStock").unwrap();
        for value in ["/", "%2e%2e", "a.b", "a/b"] {
            let input = OperationInput {
                parameters: BTreeMap::from([("orderbookId".into(), vec![value.into()])]),
                body: None,
            };
            let request = session.build_request(operation, &input).unwrap();
            assert_eq!(
                request.url().path_segments().unwrap().count(),
                4,
                "path value {value:?} changed the fixed route"
            );
            assert!(
                request
                    .url()
                    .path()
                    .starts_with("/_api/market-guide/stock/")
            );
        }
        for value in ["", ".", "..", r"a\b", r"..\x/y"] {
            let input = OperationInput {
                parameters: BTreeMap::from([("orderbookId".into(), vec![value.into()])]),
                body: None,
            };
            assert!(session.build_request(operation, &input).is_err());
        }
    }

    #[test]
    fn request_body_limit_is_exact() {
        let exact = Value::String("x".repeat(MAX_REQUEST_BODY_BYTES - 2));
        assert_eq!(
            serialize_body(&exact).unwrap().len(),
            MAX_REQUEST_BODY_BYTES
        );
        let oversized = Value::String("x".repeat(MAX_REQUEST_BODY_BYTES - 1));
        assert!(serialize_body(&oversized).is_err());
    }

    #[tokio::test]
    async fn authentication_request_bodies_use_the_same_limit() {
        let session = HttpSession::for_test(Url::parse("http://127.0.0.1:1").unwrap()).unwrap();
        let oversized = Value::String("x".repeat(MAX_REQUEST_BODY_BYTES - 1));
        let result = session.auth_json(Method::Post, "/", Some(&oversized)).await;
        assert!(matches!(result, Err(Error::InvalidInput(_))));
    }

    #[test]
    fn required_and_undeclared_bodies_fail_closed() {
        let session = HttpSession::for_test(Url::parse("https://www.avanza.se").unwrap()).unwrap();
        let search = find_operation("searchInstruments").unwrap();
        assert!(
            session
                .build_request(search, &OperationInput::default())
                .is_err()
        );

        let stock = find_operation("getStock").unwrap();
        let input = OperationInput {
            parameters: BTreeMap::from([("orderbookId".into(), vec!["1".into()])]),
            body: Some(serde_json::json!({})),
        };
        assert!(session.build_request(stock, &input).is_err());
    }

    #[cfg(feature = "write")]
    #[test]
    fn non_get_operation_without_declared_body_rejects_one() {
        let session = authenticated_session();
        let operation = find_operation("deletePriceAlert").unwrap();
        let input = OperationInput {
            parameters: BTreeMap::from([
                ("orderbookId".into(), vec!["1".into()]),
                ("alertId".into(), vec!["2".into()]),
            ]),
            body: Some(serde_json::json!({})),
        };
        assert!(session.build_request(operation, &input).is_err());

        let empty_identifier = OperationInput {
            parameters: BTreeMap::from([
                ("orderbookId".into(), vec![String::new()]),
                ("alertId".into(), vec!["2".into()]),
            ]),
            body: None,
        };
        assert!(session.build_request(operation, &empty_identifier).is_err());
    }

    #[test]
    fn authenticated_requests_receive_security_headers() {
        let session = authenticated_session();
        let operation = find_operation("getAccountOverview").unwrap();
        let request = session
            .build_request(operation, &OperationInput::default())
            .unwrap();
        assert_eq!(request.headers()["X-SecurityToken"], "csrf-secret");
    }

    #[test]
    fn streaming_requests_negotiate_sse_and_preserve_stream_headers() {
        let session = authenticated_session();
        for (operation_id, mut parameters) in [
            (
                "streamOrderDepth",
                BTreeMap::from([("orderbookId".into(), vec!["12345".into()])]),
            ),
            ("streamOrders", BTreeMap::new()),
            ("streamStopLossOrders", BTreeMap::new()),
        ] {
            parameters.insert("Last-Event-ID".into(), vec!["event-42".into()]);
            let operation = find_operation(operation_id).unwrap();
            let request = session
                .build_request(
                    operation,
                    &OperationInput {
                        parameters,
                        body: None,
                    },
                )
                .unwrap();

            assert_eq!(request.headers()[ACCEPT], "text/event-stream");
            assert_eq!(request.headers()["aza-do-not-touch-session"], "true");
            assert_eq!(request.headers()["Last-Event-ID"], "event-42");
            assert!(request.timeout().is_none());
        }
    }

    #[test]
    fn rejects_unknown_and_missing_parameters() {
        let session = HttpSession::for_test(Url::parse("https://www.avanza.se").unwrap()).unwrap();
        let operation = find_operation("getStock").unwrap();
        assert!(
            session
                .build_request(operation, &OperationInput::default())
                .is_err()
        );
        let input = OperationInput {
            parameters: BTreeMap::from([("url".into(), vec!["https://example.com".into()])]),
            body: None,
        };
        assert!(session.build_request(operation, &input).is_err());
    }

    #[test]
    fn stored_session_redacts_debug_and_round_trips() {
        let session = authenticated_session();
        session
            .cookies
            .lock()
            .unwrap()
            .parse(
                "session-cookie=sensitive; Secure; Path=/; Max-Age=3600",
                &session.origin,
            )
            .unwrap();
        let stored = session.stored().unwrap();
        let encoded = stored.encode().unwrap();
        let decoded = StoredSession::decode(&encoded).unwrap();
        assert!(!format!("{decoded:?}").contains("csrf-secret"));
        assert_eq!(
            decoded.security_token.as_ref().unwrap().expose_secret(),
            "csrf-secret"
        );
        let restored = HttpSession::from_stored(&decoded).unwrap();
        assert_eq!(
            restored
                .cookie_value("session-cookie")
                .unwrap()
                .unwrap()
                .expose_secret(),
            "sensitive"
        );
    }
}
