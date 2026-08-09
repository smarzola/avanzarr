use std::{sync::Arc, time::SystemTime};

use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::{Response, header::HeaderMap};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use totp_rs::{Algorithm, Secret, TOTP};

use crate::{
    Error, Result,
    operation::Method,
    secrets::{Credentials, SecretKind, SecretStore, validate_profile},
    transport::{HttpSession, StoredSession},
};

const MAX_AUTH_BODY_BYTES: usize = 1024 * 1024;
const SECURITY_TOKEN_HEADER: &str = "x-securitytoken";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionStatus {
    pub logged_in: bool,
    pub greeting_name: Option<String>,
}

#[derive(Clone)]
pub struct LoginMetadata {
    pub authentication_session: Option<SecretString>,
    pub push_subscription_id: Option<SecretString>,
    pub customer_id: Option<SecretString>,
    pub security_token: Option<SecretString>,
}

impl std::fmt::Debug for LoginMetadata {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LoginMetadata")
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
            .field(
                "security_token",
                &self.security_token.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Clone)]
pub struct BankIdStart {
    pub transaction_id: SecretString,
    pub expires: String,
    pub qr_token: SecretString,
}

impl std::fmt::Debug for BankIdStart {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BankIdStart")
            .field("transaction_id", &"[REDACTED]")
            .field("expires", &self.expires)
            .field("qr_token", &"[REDACTED]")
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BankIdState {
    Outstanding,
    Complete,
    Failed,
    Unknown(String),
}

#[derive(Clone)]
pub struct BankIdLogin {
    pub customer_id: SecretString,
    pub username: SecretString,
    pub accounts: Vec<BankIdAccount>,
    pub login_path: SecretString,
}

impl std::fmt::Debug for BankIdLogin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BankIdLogin")
            .field("customer_id", &"[REDACTED]")
            .field("username", &"[REDACTED]")
            .field("accounts", &self.accounts)
            .field("login_path", &"[REDACTED]")
            .finish()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BankIdAccount {
    #[serde(default)]
    pub account_name: String,
    #[serde(default)]
    pub account_type: String,
}

#[derive(Clone)]
pub struct BankIdCollect {
    pub state: BankIdState,
    pub hint_code: Option<String>,
    pub hint: Option<String>,
    pub rfa: Option<String>,
    pub logins: Vec<BankIdLogin>,
}

impl std::fmt::Debug for BankIdCollect {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BankIdCollect")
            .field("state", &self.state)
            .field("hint_code", &self.hint_code)
            .field("hint", &self.hint)
            .field("rfa", &self.rfa)
            .field("logins", &self.logins)
            .finish()
    }
}

pub enum TotpStart {
    Challenge,
    Complete(LoginMetadata),
}

#[async_trait]
pub trait AuthenticationApi: Send {
    async fn start_totp(&mut self, credentials: &Credentials) -> Result<TotpStart>;
    async fn complete_totp(&mut self, code: &SecretString) -> Result<LoginMetadata>;
    async fn session_status(&mut self) -> Result<SessionStatus>;
}

pub trait TotpCodeGenerator: Send + Sync {
    fn generate(&self, secret: &SecretString) -> Result<SecretString>;
}

#[async_trait]
trait ManagedSession: AuthenticationApi + Sized {
    fn empty_session() -> Result<Self>;
    fn restore_session(stored: &StoredSession) -> Result<Self>;
    fn capture_session(&self) -> Result<StoredSession>;
    fn apply_login_metadata(&mut self, metadata: LoginMetadata);
}

#[derive(Debug, Default)]
pub struct SystemTotp;

impl TotpCodeGenerator for SystemTotp {
    fn generate(&self, secret: &SecretString) -> Result<SecretString> {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| Error::Totp)?
            .as_secs();
        generate_totp_at(secret, timestamp)
    }
}

pub fn generate_totp_at(secret: &SecretString, timestamp: u64) -> Result<SecretString> {
    let bytes = Secret::Encoded(secret.expose_secret().to_owned())
        .to_bytes()
        .map_err(|_| Error::Totp)?;
    let totp = TOTP::new(Algorithm::SHA1, 6, 1, 30, bytes).map_err(|_| Error::Totp)?;
    Ok(SecretString::from(totp.generate(timestamp)))
}

pub async fn establish_totp_session<A, G>(
    api: &mut A,
    credentials: &Credentials,
    generator: &G,
) -> Result<LoginMetadata>
where
    A: AuthenticationApi,
    G: TotpCodeGenerator,
{
    let metadata = match api.start_totp(credentials).await? {
        TotpStart::Challenge => {
            let code = generator.generate(&credentials.totp_secret)?;
            api.complete_totp(&code).await?
        }
        TotpStart::Complete(metadata) => metadata,
    };
    if !api.session_status().await?.logged_in {
        return Err(Error::Authentication);
    }
    Ok(metadata)
}

pub struct AuthManager {
    profile: String,
    store: Arc<dyn SecretStore>,
}

impl std::fmt::Debug for AuthManager {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthManager")
            .field("profile", &self.profile)
            .field("store", &"[credential store]")
            .finish()
    }
}

impl AuthManager {
    pub fn new(profile: String, store: Arc<dyn SecretStore>) -> Result<Self> {
        validate_profile(&profile)?;
        Ok(Self { profile, store })
    }

    pub fn store_credentials(&self, credentials: &Credentials) -> Result<()> {
        self.store.delete(&self.profile, SecretKind::Session)?;
        self.store.set(
            &self.profile,
            SecretKind::Credentials,
            &credentials.encode()?,
        )
    }

    pub fn credentials_configured(&self) -> Result<bool> {
        self.store
            .get(&self.profile, SecretKind::Credentials)
            .map(|value| value.is_some())
    }

    pub fn session_configured(&self) -> Result<bool> {
        self.store
            .get(&self.profile, SecretKind::Session)
            .map(|value| value.is_some())
    }

    pub fn remove(&self) -> Result<()> {
        self.remove_session()?;
        self.store.delete(&self.profile, SecretKind::Credentials)
    }

    pub fn remove_session(&self) -> Result<()> {
        self.store.delete(&self.profile, SecretKind::Session)
    }

    pub fn persist_session(&self, session: &HttpSession) -> Result<()> {
        let value = session.stored()?.encode()?;
        self.store.set(&self.profile, SecretKind::Session, &value)
    }

    pub fn replace_with_bankid_session(&self, session: &HttpSession) -> Result<()> {
        let value = session.stored()?.encode()?;
        self.store.delete(&self.profile, SecretKind::Credentials)?;
        self.store.delete(&self.profile, SecretKind::Session)?;
        self.store.set(&self.profile, SecretKind::Session, &value)
    }

    pub fn persist_verified_session(
        &self,
        session: &HttpSession,
        status: &SessionStatus,
    ) -> Result<()> {
        if !status.logged_in {
            self.remove_session()?;
            return Err(Error::Authentication);
        }
        self.persist_session(session)
    }

    pub fn load_session(&self) -> Result<Option<HttpSession>> {
        let Some(value) = self.store.get(&self.profile, SecretKind::Session)? else {
            return Ok(None);
        };
        StoredSession::decode(&value)
            .and_then(|stored| HttpSession::from_stored(&stored))
            .map(Some)
    }

    pub async fn valid_session(&self) -> Result<Option<HttpSession>> {
        self.valid_session_as::<HttpSession>().await
    }

    pub async fn totp_session(&self) -> Result<HttpSession> {
        self.totp_session_as::<HttpSession, SystemTotp>(&SystemTotp)
            .await
    }

    async fn valid_session_as<S: ManagedSession>(&self) -> Result<Option<S>> {
        let Some(value) = self.store.get(&self.profile, SecretKind::Session)? else {
            return Ok(None);
        };
        let stored = match StoredSession::decode(&value) {
            Ok(stored) => stored,
            Err(Error::SessionInvalid) => {
                self.store.delete(&self.profile, SecretKind::Session)?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let mut session = match S::restore_session(&stored) {
            Ok(session) => session,
            Err(Error::SessionInvalid) => {
                self.store.delete(&self.profile, SecretKind::Session)?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        match session.session_status().await {
            Ok(status) if status.logged_in => Ok(Some(session)),
            Ok(_) | Err(Error::Api(401 | 403) | Error::SessionInvalid) => {
                self.store.delete(&self.profile, SecretKind::Session)?;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    async fn totp_session_as<S, G>(&self, generator: &G) -> Result<S>
    where
        S: ManagedSession,
        G: TotpCodeGenerator,
    {
        if let Some(session) = self.valid_session_as::<S>().await? {
            return Ok(session);
        }
        let encoded = self
            .store
            .get(&self.profile, SecretKind::Credentials)?
            .ok_or_else(|| Error::CredentialsMissing(self.profile.clone()))?;
        let credentials = Credentials::decode(&encoded)?;
        let mut session = S::empty_session()?;
        let metadata = establish_totp_session(&mut session, &credentials, generator).await?;
        session.apply_login_metadata(metadata);
        let value = session.capture_session()?.encode()?;
        self.store.set(&self.profile, SecretKind::Session, &value)?;
        Ok(session)
    }

    pub fn bankid_session(&self) -> Result<HttpSession> {
        HttpSession::empty()
    }
}

#[async_trait]
impl ManagedSession for HttpSession {
    fn empty_session() -> Result<Self> {
        Self::empty()
    }

    fn restore_session(stored: &StoredSession) -> Result<Self> {
        Self::from_stored(stored)
    }

    fn capture_session(&self) -> Result<StoredSession> {
        self.stored()
    }

    fn apply_login_metadata(&mut self, metadata: LoginMetadata) {
        apply_metadata(self, metadata);
    }
}

fn apply_metadata(session: &mut HttpSession, metadata: LoginMetadata) {
    session.set_session_metadata(
        metadata.security_token,
        metadata.authentication_session,
        metadata.push_subscription_id,
        metadata.customer_id,
    );
}

#[async_trait]
impl AuthenticationApi for HttpSession {
    async fn start_totp(&mut self, credentials: &Credentials) -> Result<TotpStart> {
        let body = json!({
            "username": credentials.username.expose_secret(),
            "password": credentials.password.expose_secret(),
            "maxInactiveMinutes": 1440
        });
        let response = self
            .auth_json(
                Method::Post,
                "/_api/authentication/sessions/usercredentials",
                Some(&body),
            )
            .await?;
        let (headers, value): (HeaderMap, Value) = checked_json(response).await?;
        if value.get("twoFactorLogin").is_some() {
            return Ok(TotpStart::Challenge);
        }
        let login = value
            .get("successfulLogin")
            .cloned()
            .ok_or_else(|| Error::InvalidResponse("missing login result".into()))?;
        let wire: LoginMetadataWire = serde_json::from_value(login)
            .map_err(|_| Error::InvalidResponse("invalid login metadata".into()))?;
        let metadata = self.login_metadata(&headers, wire)?;
        apply_metadata(self, metadata.clone());
        Ok(TotpStart::Complete(metadata))
    }

    async fn complete_totp(&mut self, code: &SecretString) -> Result<LoginMetadata> {
        let body = json!({"method": "TOTP", "totpCode": code.expose_secret()});
        let response = self
            .auth_json(
                Method::Post,
                "/_api/authentication/sessions/totp",
                Some(&body),
            )
            .await?;
        let (headers, wire): (HeaderMap, LoginMetadataWire) = checked_json(response).await?;
        let metadata = self.login_metadata(&headers, wire)?;
        apply_metadata(self, metadata.clone());
        Ok(metadata)
    }

    async fn session_status(&mut self) -> Result<SessionStatus> {
        let response = self
            .auth_json(
                Method::Get,
                "/_api/authentication/session/info/session",
                None,
            )
            .await?;
        let (_, wire): (HeaderMap, SessionInfoWire) = checked_json(response).await?;
        if wire.user.logged_in {
            let token = wire.user.security_token.map(SecretString::from);
            self.merge_session_metadata(
                token,
                wire.user.push_subscription_id.map(SecretString::from),
                wire.user.id.map(SecretString::from),
            );
        }
        Ok(SessionStatus {
            logged_in: wire.user.logged_in,
            greeting_name: wire.user.greeting_name,
        })
    }
}

impl HttpSession {
    fn login_metadata(
        &self,
        headers: &HeaderMap,
        wire: LoginMetadataWire,
    ) -> Result<LoginMetadata> {
        let security_token = headers
            .get(SECURITY_TOKEN_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(|value| SecretString::from(value.to_owned()))
            .or(self.cookie_value("AZACSRF")?);
        if security_token.is_none() {
            return Err(Error::InvalidResponse("missing security token".into()));
        }
        Ok(LoginMetadata {
            authentication_session: wire.authentication_session.map(SecretString::from),
            push_subscription_id: wire.push_subscription_id.map(SecretString::from),
            customer_id: wire.customer_id.map(SecretString::from),
            security_token,
        })
    }

    pub async fn bankid_start(&mut self) -> Result<BankIdStart> {
        let response = self.auth_relative_get("/").await?;
        ensure_success(&response)?;
        let body = json!({"method": "QR_START", "returnScheme": "NULL"});
        let response = self
            .auth_json(
                Method::Post,
                "/_api/authentication/v2/sessions/bankid",
                Some(&body),
            )
            .await?;
        let (_, wire): (HeaderMap, BankIdStartWire) = checked_json(response).await?;
        Ok(wire.into())
    }

    pub async fn bankid_restart(&mut self) -> Result<BankIdStart> {
        let response = self
            .auth_json(
                Method::Post,
                "/_api/authentication/v2/sessions/bankid/restart",
                Some(&json!({})),
            )
            .await?;
        let (_, wire): (HeaderMap, BankIdStartWire) = checked_json(response).await?;
        Ok(wire.into())
    }

    pub async fn bankid_collect(&mut self) -> Result<BankIdCollect> {
        let response = self
            .auth_json(
                Method::Post,
                "/_api/authentication/v2/sessions/bankid/collect",
                Some(&json!({})),
            )
            .await?;
        let (_, wire): (HeaderMap, BankIdCollectWire) = checked_json(response).await?;
        Ok(wire.into())
    }

    pub async fn bankid_finalize(&mut self, login_path: &SecretString) -> Result<SessionStatus> {
        let response = self.auth_relative_get(login_path.expose_secret()).await?;
        ensure_success(&response)?;
        let response = self.auth_relative_get("/handla/order.html").await?;
        ensure_success(&response)?;
        let status = self.session_status().await?;
        if !status.logged_in {
            return Err(Error::Authentication);
        }
        Ok(status)
    }

    pub async fn bankid_select_login(
        &mut self,
        collected: &BankIdCollect,
        index: usize,
    ) -> Result<SessionStatus> {
        if collected.state != BankIdState::Complete {
            return Err(Error::InvalidInput(
                "BankID login selection requires a completed collection".into(),
            ));
        }
        let login = collected.logins.get(index).ok_or_else(|| {
            Error::InvalidInput(format!("BankID login index {index} is out of range"))
        })?;
        self.bankid_finalize(&login.login_path).await
    }
}

async fn checked_json<T: DeserializeOwned>(response: Response) -> Result<(HeaderMap, T)> {
    ensure_success(&response)?;
    let headers = response.headers().clone();
    let body = read_bounded(response, MAX_AUTH_BODY_BYTES).await?;
    let value = serde_json::from_slice(&body)
        .map_err(|_| Error::InvalidResponse("response is not valid JSON".into()))?;
    Ok((headers, value))
}

fn ensure_success(response: &Response) -> Result<()> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(Error::Api(response.status().as_u16()))
    }
}

async fn read_bounded(response: Response, limit: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(Error::InvalidResponse("response body exceeds limit".into()));
    }
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(Error::Request)?;
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(Error::InvalidResponse("response body exceeds limit".into()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginMetadataWire {
    #[serde(default)]
    authentication_session: Option<String>,
    #[serde(default)]
    push_subscription_id: Option<String>,
    #[serde(default)]
    customer_id: Option<String>,
}

#[derive(Deserialize)]
struct SessionInfoWire {
    user: SessionUserWire,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionUserWire {
    logged_in: bool,
    #[serde(default)]
    greeting_name: Option<String>,
    #[serde(default)]
    push_subscription_id: Option<String>,
    #[serde(default)]
    security_token: Option<String>,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BankIdStartWire {
    transaction_id: String,
    expires: String,
    qr_token: String,
}

impl From<BankIdStartWire> for BankIdStart {
    fn from(value: BankIdStartWire) -> Self {
        Self {
            transaction_id: SecretString::from(value.transaction_id),
            expires: value.expires,
            qr_token: SecretString::from(value.qr_token),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BankIdCollectWire {
    state: String,
    #[serde(default)]
    hint_code: Option<String>,
    #[serde(default)]
    hint: Option<String>,
    #[serde(default)]
    rfa: Option<String>,
    #[serde(default)]
    logins: Vec<BankIdLoginWire>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BankIdLoginWire {
    customer_id: String,
    username: String,
    #[serde(default)]
    accounts: Vec<BankIdAccount>,
    login_path: String,
}

impl From<BankIdCollectWire> for BankIdCollect {
    fn from(value: BankIdCollectWire) -> Self {
        let state = match value.state.as_str() {
            "OUTSTANDING_TRANSACTION" => BankIdState::Outstanding,
            "COMPLETE" => BankIdState::Complete,
            "FAILED" => BankIdState::Failed,
            _ => BankIdState::Unknown(value.state),
        };
        let logins = value
            .logins
            .into_iter()
            .map(|login| BankIdLogin {
                customer_id: SecretString::from(login.customer_id),
                username: SecretString::from(login.username),
                accounts: login.accounts,
                login_path: SecretString::from(login.login_path),
            })
            .collect();
        Self {
            state,
            hint_code: value.hint_code,
            hint: value.hint,
            rfa: value.rfa,
            logins,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::{MemorySecretStore, SecretStore};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        task::JoinHandle,
    };

    #[derive(Debug)]
    struct FixedCode;

    impl TotpCodeGenerator for FixedCode {
        fn generate(&self, _: &SecretString) -> Result<SecretString> {
            Ok(SecretString::from("123456".to_owned()))
        }
    }

    #[derive(Debug)]
    struct FailingCode;

    impl TotpCodeGenerator for FailingCode {
        fn generate(&self, _: &SecretString) -> Result<SecretString> {
            Err(Error::Totp)
        }
    }

    struct FakeApi {
        direct: bool,
        logged_in: bool,
        events: Vec<&'static str>,
    }

    #[async_trait]
    impl AuthenticationApi for FakeApi {
        async fn start_totp(&mut self, _: &Credentials) -> Result<TotpStart> {
            self.events.push("start");
            if self.direct {
                Ok(TotpStart::Complete(metadata()))
            } else {
                Ok(TotpStart::Challenge)
            }
        }

        async fn complete_totp(&mut self, code: &SecretString) -> Result<LoginMetadata> {
            assert_eq!(code.expose_secret(), "123456");
            self.events.push("complete");
            Ok(metadata())
        }

        async fn session_status(&mut self) -> Result<SessionStatus> {
            self.events.push("verify");
            Ok(SessionStatus {
                logged_in: self.logged_in,
                greeting_name: None,
            })
        }
    }

    struct FakeManagedSession {
        logged_in: bool,
        cookie: String,
        security_token: Option<SecretString>,
    }

    #[async_trait]
    impl AuthenticationApi for FakeManagedSession {
        async fn start_totp(&mut self, _: &Credentials) -> Result<TotpStart> {
            Ok(TotpStart::Challenge)
        }

        async fn complete_totp(&mut self, code: &SecretString) -> Result<LoginMetadata> {
            if code.expose_secret() != "123456" {
                return Err(Error::Authentication);
            }
            self.logged_in = true;
            self.cookie = "fresh-cookie".into();
            Ok(metadata())
        }

        async fn session_status(&mut self) -> Result<SessionStatus> {
            Ok(SessionStatus {
                logged_in: self.logged_in,
                greeting_name: None,
            })
        }
    }

    #[async_trait]
    impl ManagedSession for FakeManagedSession {
        fn empty_session() -> Result<Self> {
            Ok(Self {
                logged_in: false,
                cookie: "empty-cookie".into(),
                security_token: None,
            })
        }

        fn restore_session(stored: &StoredSession) -> Result<Self> {
            let cookie = stored.cookies.expose_secret().to_owned();
            Ok(Self {
                logged_in: cookie == "valid-cookie" || cookie == "fresh-cookie",
                cookie,
                security_token: stored.security_token.clone(),
            })
        }

        fn capture_session(&self) -> Result<StoredSession> {
            Ok(StoredSession {
                cookies: SecretString::from(self.cookie.clone()),
                security_token: self.security_token.clone(),
                authentication_session: None,
                push_subscription_id: None,
                customer_id: None,
            })
        }

        fn apply_login_metadata(&mut self, metadata: LoginMetadata) {
            self.security_token = metadata.security_token;
        }
    }

    fn credentials() -> Credentials {
        Credentials::new("user", "password", "JBSWY3DPEHPK3PXP").unwrap()
    }

    fn metadata() -> LoginMetadata {
        LoginMetadata {
            authentication_session: Some(SecretString::from("auth".to_owned())),
            push_subscription_id: Some(SecretString::from("push".to_owned())),
            customer_id: Some(SecretString::from("customer".to_owned())),
            security_token: Some(SecretString::from("csrf".to_owned())),
        }
    }

    fn store_fake_session(store: &dyn SecretStore, cookie: &str) {
        let stored = StoredSession {
            cookies: SecretString::from(cookie.to_owned()),
            security_token: Some(SecretString::from("stored-token".to_owned())),
            authentication_session: None,
            push_subscription_id: None,
            customer_id: None,
        };
        store
            .set("personal", SecretKind::Session, &stored.encode().unwrap())
            .unwrap();
    }

    async fn auth_server(responses: Vec<&'static str>) -> (url::Url, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let mut requests = Vec::new();
            for body in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                let mut buffer = [0_u8; 4096];
                loop {
                    let read = stream.read(&mut buffer).await.unwrap();
                    if read == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&buffer[..read]);
                    let Some(header_end) = bytes.windows(4).position(|part| part == b"\r\n\r\n")
                    else {
                        continue;
                    };
                    let headers = String::from_utf8_lossy(&bytes[..header_end]);
                    let content_length = headers
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length: ")
                                .or_else(|| line.strip_prefix("Content-Length: "))
                        })
                        .and_then(|value| value.parse::<usize>().ok())
                        .unwrap_or(0);
                    if bytes.len() >= header_end + 4 + content_length {
                        break;
                    }
                }
                let request = String::from_utf8_lossy(&bytes);
                requests.push(request.lines().next().unwrap().to_owned());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nSet-Cookie: test-session=secret; Path=/\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
            }
            requests
        });
        (url::Url::parse(&format!("http://{address}")).unwrap(), task)
    }

    #[tokio::test]
    async fn totp_challenge_is_completed_then_verified() {
        let mut api = FakeApi {
            direct: false,
            logged_in: true,
            events: Vec::new(),
        };
        establish_totp_session(&mut api, &credentials(), &FixedCode)
            .await
            .unwrap();
        assert_eq!(api.events, ["start", "complete", "verify"]);
    }

    #[tokio::test]
    async fn direct_login_skips_totp_and_still_verifies() {
        let mut api = FakeApi {
            direct: true,
            logged_in: true,
            events: Vec::new(),
        };
        establish_totp_session(&mut api, &credentials(), &FixedCode)
            .await
            .unwrap();
        assert_eq!(api.events, ["start", "verify"]);
    }

    #[tokio::test]
    async fn oversized_totp_credentials_fail_before_network() {
        let username = "u".repeat(crate::transport::MAX_REQUEST_BODY_BYTES);
        let credentials = Credentials::new(&username, "password", "JBSWY3DPEHPK3PXP").unwrap();
        let mut session =
            HttpSession::for_test(url::Url::parse("http://127.0.0.1:1").unwrap()).unwrap();

        let result = session.start_totp(&credentials).await;

        assert!(matches!(result, Err(Error::InvalidInput(_))));
    }

    #[tokio::test]
    async fn logged_out_verification_fails_closed() {
        let mut api = FakeApi {
            direct: false,
            logged_in: false,
            events: Vec::new(),
        };
        assert!(
            establish_totp_session(&mut api, &credentials(), &FixedCode)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn manager_reuses_a_valid_stored_session() {
        let store = Arc::new(MemorySecretStore::default());
        store_fake_session(store.as_ref(), "valid-cookie");
        let manager = AuthManager::new("personal".into(), store).unwrap();
        let session = manager
            .valid_session_as::<FakeManagedSession>()
            .await
            .unwrap()
            .unwrap();
        assert_eq!(session.cookie, "valid-cookie");
    }

    #[tokio::test]
    async fn manager_reauthenticates_and_persists_a_complete_session() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = AuthManager::new("personal".into(), store.clone()).unwrap();
        manager.store_credentials(&credentials()).unwrap();
        store_fake_session(store.as_ref(), "stale-cookie");

        let session = manager
            .totp_session_as::<FakeManagedSession, FixedCode>(&FixedCode)
            .await
            .unwrap();
        assert!(session.logged_in);
        assert_eq!(session.cookie, "fresh-cookie");

        let encoded = store.get("personal", SecretKind::Session).unwrap().unwrap();
        let stored = StoredSession::decode(&encoded).unwrap();
        assert_eq!(stored.cookies.expose_secret(), "fresh-cookie");
        assert_eq!(stored.security_token.unwrap().expose_secret(), "csrf");
    }

    #[test]
    fn replacing_credentials_invalidates_the_previous_session_first() {
        let store = Arc::new(MemorySecretStore::default());
        store_fake_session(store.as_ref(), "valid-cookie");
        let manager = AuthManager::new("personal".into(), store.clone()).unwrap();
        manager.store_credentials(&credentials()).unwrap();
        assert!(
            store
                .get("personal", SecretKind::Session)
                .unwrap()
                .is_none()
        );
        assert!(manager.credentials_configured().unwrap());
    }

    #[test]
    fn logged_out_final_verification_discards_the_session() {
        let store = Arc::new(MemorySecretStore::default());
        store_fake_session(store.as_ref(), "valid-cookie");
        let manager = AuthManager::new("personal".into(), store.clone()).unwrap();
        let session = HttpSession::empty().unwrap();
        let status = SessionStatus {
            logged_in: false,
            greeting_name: None,
        };
        assert!(matches!(
            manager.persist_verified_session(&session, &status),
            Err(Error::Authentication)
        ));
        assert!(
            store
                .get("personal", SecretKind::Session)
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn manager_replaces_a_corrupt_stored_session() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = AuthManager::new("personal".into(), store.clone()).unwrap();
        manager.store_credentials(&credentials()).unwrap();
        store
            .set(
                "personal",
                SecretKind::Session,
                &SecretString::from("not-json".to_owned()),
            )
            .unwrap();

        let session = manager
            .totp_session_as::<FakeManagedSession, FixedCode>(&FixedCode)
            .await
            .unwrap();
        assert_eq!(session.cookie, "fresh-cookie");
        let encoded = store.get("personal", SecretKind::Session).unwrap().unwrap();
        assert_eq!(
            StoredSession::decode(&encoded)
                .unwrap()
                .cookies
                .expose_secret(),
            "fresh-cookie"
        );
    }

    #[tokio::test]
    async fn manager_rejects_missing_and_corrupt_credentials() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = AuthManager::new("personal".into(), store.clone()).unwrap();
        assert!(matches!(
            manager
                .totp_session_as::<FakeManagedSession, FixedCode>(&FixedCode)
                .await,
            Err(Error::CredentialsMissing(_))
        ));

        store
            .set(
                "personal",
                SecretKind::Credentials,
                &SecretString::from("not-json".to_owned()),
            )
            .unwrap();
        assert!(matches!(
            manager
                .totp_session_as::<FakeManagedSession, FixedCode>(&FixedCode)
                .await,
            Err(Error::InvalidCredentials)
        ));
    }

    #[tokio::test]
    async fn totp_failure_does_not_persist_a_partial_session() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = AuthManager::new("personal".into(), store.clone()).unwrap();
        manager.store_credentials(&credentials()).unwrap();
        assert!(matches!(
            manager
                .totp_session_as::<FakeManagedSession, FailingCode>(&FailingCode)
                .await,
            Err(Error::Totp)
        ));
        assert!(
            store
                .get("personal", SecretKind::Session)
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn bankid_requests_cover_restart_poll_selection_and_verification() {
        let (origin, server) = auth_server(vec![
            "{}",
            r#"{"transactionId":"tx-1","expires":"soon","qrToken":"qr-1"}"#,
            r#"{"transactionId":"tx-2","expires":"later","qrToken":"qr-2"}"#,
            r#"{"state":"OUTSTANDING_TRANSACTION","hintCode":"pending"}"#,
            r#"{"state":"COMPLETE","logins":[{"customerId":"c","username":"u","loginPath":"/select-login","accounts":[]}]}"#,
            "{}",
            "{}",
            r#"{"user":{"loggedIn":true,"greetingName":"Ada","securityToken":"csrf","pushSubscriptionId":"push","id":"customer"}}"#,
        ])
        .await;
        let mut session = HttpSession::for_test(origin).unwrap();

        let started = session.bankid_start().await.unwrap();
        assert_eq!(started.expires, "soon");
        let restarted = session.bankid_restart().await.unwrap();
        assert_eq!(restarted.expires, "later");
        let outstanding = session.bankid_collect().await.unwrap();
        assert_eq!(outstanding.state, BankIdState::Outstanding);
        assert!(session.bankid_select_login(&outstanding, 0).await.is_err());
        let complete = session.bankid_collect().await.unwrap();
        assert_eq!(complete.state, BankIdState::Complete);
        assert!(session.bankid_select_login(&complete, 1).await.is_err());
        let status = session.bankid_select_login(&complete, 0).await.unwrap();
        assert!(status.logged_in);
        assert_eq!(status.greeting_name.as_deref(), Some("Ada"));
        assert_eq!(
            session
                .cookie_value("test-session")
                .unwrap()
                .unwrap()
                .expose_secret(),
            "secret"
        );

        assert_eq!(
            server.await.unwrap(),
            [
                "GET / HTTP/1.1",
                "POST /_api/authentication/v2/sessions/bankid HTTP/1.1",
                "POST /_api/authentication/v2/sessions/bankid/restart HTTP/1.1",
                "POST /_api/authentication/v2/sessions/bankid/collect HTTP/1.1",
                "POST /_api/authentication/v2/sessions/bankid/collect HTTP/1.1",
                "GET /select-login HTTP/1.1",
                "GET /handla/order.html HTTP/1.1",
                "GET /_api/authentication/session/info/session HTTP/1.1",
            ]
        );
    }

    #[test]
    fn rfc_totp_vector_matches_six_digit_form() {
        let secret = SecretString::from("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".to_owned());
        assert_eq!(
            generate_totp_at(&secret, 59).unwrap().expose_secret(),
            "287082"
        );
    }

    #[test]
    fn auth_manager_stores_and_removes_both_secret_classes() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = AuthManager::new("personal".into(), store.clone()).unwrap();
        manager.store_credentials(&credentials()).unwrap();
        store
            .set(
                "personal",
                SecretKind::Session,
                &SecretString::from("stored-session".to_owned()),
            )
            .unwrap();
        assert!(manager.credentials_configured().unwrap());
        assert!(manager.session_configured().unwrap());
        manager.remove().unwrap();
        assert!(!manager.credentials_configured().unwrap());
        assert!(!manager.session_configured().unwrap());
    }

    #[test]
    fn bankid_session_replaces_totp_identity_material() {
        let store = Arc::new(MemorySecretStore::default());
        let manager = AuthManager::new("personal".into(), store.clone()).unwrap();
        manager.store_credentials(&credentials()).unwrap();
        store_fake_session(store.as_ref(), "old-cookie");

        let session =
            HttpSession::for_test(url::Url::parse("https://www.avanza.se").unwrap()).unwrap();
        manager.replace_with_bankid_session(&session).unwrap();

        assert!(
            store
                .get("personal", SecretKind::Credentials)
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .get("personal", SecretKind::Session)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn auth_models_redact_sensitive_values() {
        let start = BankIdStart {
            transaction_id: SecretString::from("transaction-secret".to_owned()),
            expires: "soon".into(),
            qr_token: SecretString::from("qr-secret".to_owned()),
        };
        let debug = format!("{start:?}");
        assert!(!debug.contains("transaction-secret"));
        assert!(!debug.contains("qr-secret"));
        let metadata_debug = format!("{:?}", metadata());
        assert!(!metadata_debug.contains("csrf"));
    }
}
