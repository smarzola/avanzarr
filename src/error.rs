use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("Avanza returned HTTP {0}")]
    Api(u16),
    #[error("authentication failed")]
    Authentication,
    #[error("BankID login requires a login selection")]
    BankIdSelectionRequired,
    #[error("credential store operation failed")]
    CredentialStore(#[source] keyring::Error),
    #[error("credentials are not configured for profile {0:?}")]
    CredentialsMissing(String),
    #[error("invalid credential data")]
    InvalidCredentials,
    #[error("invalid operation input: {0}")]
    InvalidInput(String),
    #[error("invalid server response: {0}")]
    InvalidResponse(String),
    #[error("Avanza rejected the requested change: {0}")]
    MutationRejected(String),
    #[error("I/O operation failed")]
    Io(#[source] std::io::Error),
    #[error("operation {0:?} is not available in this build")]
    OperationUnavailable(String),
    #[error("request failed")]
    Request(#[source] reqwest::Error),
    #[error("secret data could not be encoded")]
    SecretEncoding(#[source] serde_json::Error),
    #[error("the stored session is invalid")]
    SessionInvalid,
    #[error("session data could not be encoded")]
    SessionEncoding(#[source] serde_json::Error),
    #[error("the credential store lock is unavailable")]
    StoreLock,
    #[error("TOTP generation failed")]
    Totp,
}

pub type Result<T> = std::result::Result<T, Error>;
