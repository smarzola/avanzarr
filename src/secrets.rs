use std::{collections::BTreeMap, fmt, sync::Mutex};

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{Error, Result};

const SERVICE: &str = "dev.avanzarr.cli";

pub trait SecretStore: Send + Sync {
    fn get(&self, profile: &str, kind: SecretKind) -> Result<Option<SecretString>>;
    fn set(&self, profile: &str, kind: SecretKind, secret: &SecretString) -> Result<()>;
    fn delete(&self, profile: &str, kind: SecretKind) -> Result<()>;
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SecretKind {
    Credentials,
    Session,
}

impl SecretKind {
    const fn suffix(self) -> &'static str {
        match self {
            Self::Credentials => "credentials",
            Self::Session => "session",
        }
    }
}

#[derive(Debug, Default)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(profile: &str, kind: SecretKind) -> Result<keyring::Entry> {
        validate_profile(profile)?;
        keyring::Entry::new(SERVICE, &format!("{profile}:{}", kind.suffix()))
            .map_err(Error::CredentialStore)
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, profile: &str, kind: SecretKind) -> Result<Option<SecretString>> {
        match Self::entry(profile, kind)?.get_password() {
            Ok(value) => Ok(Some(SecretString::from(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(Error::CredentialStore(error)),
        }
    }

    fn set(&self, profile: &str, kind: SecretKind, secret: &SecretString) -> Result<()> {
        Self::entry(profile, kind)?
            .set_password(secret.expose_secret())
            .map_err(Error::CredentialStore)
    }

    fn delete(&self, profile: &str, kind: SecretKind) -> Result<()> {
        match Self::entry(profile, kind)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(Error::CredentialStore(error)),
        }
    }
}

#[derive(Clone)]
pub struct Credentials {
    pub username: SecretString,
    pub password: SecretString,
    pub totp_secret: SecretString,
}

impl Credentials {
    pub fn new(username: &str, password: &str, totp_secret: &str) -> Result<Self> {
        if username.trim().is_empty() || password.is_empty() || totp_secret.trim().is_empty() {
            return Err(Error::InvalidCredentials);
        }
        let normalized_totp = totp_secret
            .chars()
            .filter(|character| !character.is_ascii_whitespace())
            .flat_map(char::to_uppercase)
            .collect::<String>();
        totp_rs::Secret::Encoded(normalized_totp.clone())
            .to_bytes()
            .map_err(|_| Error::InvalidCredentials)?;
        Ok(Self {
            username: SecretString::from(username.to_owned()),
            password: SecretString::from(password.to_owned()),
            totp_secret: SecretString::from(normalized_totp),
        })
    }

    pub fn encode(&self) -> Result<SecretString> {
        let envelope = CredentialEnvelopeRef {
            version: 1,
            username: self.username.expose_secret(),
            password: self.password.expose_secret(),
            totp_secret: self.totp_secret.expose_secret(),
        };
        serde_json::to_string(&envelope)
            .map(SecretString::from)
            .map_err(Error::SecretEncoding)
    }

    pub fn decode(value: &SecretString) -> Result<Self> {
        let envelope: CredentialEnvelope =
            serde_json::from_str(value.expose_secret()).map_err(|_| Error::InvalidCredentials)?;
        if envelope.version != 1 {
            return Err(Error::InvalidCredentials);
        }
        Self::new(
            &envelope.username,
            &envelope.password,
            &envelope.totp_secret,
        )
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Credentials")
            .field("username", &"[REDACTED]")
            .field("password", &"[REDACTED]")
            .field("totp_secret", &"[REDACTED]")
            .finish()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CredentialEnvelopeRef<'a> {
    version: u8,
    username: &'a str,
    password: &'a str,
    totp_secret: &'a str,
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(rename_all = "camelCase")]
struct CredentialEnvelope {
    version: u8,
    username: String,
    password: String,
    totp_secret: String,
}

pub fn validate_profile(profile: &str) -> Result<()> {
    if profile.is_empty()
        || profile.len() > 64
        || !profile
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(Error::InvalidInput(
            "profile names may contain 1-64 ASCII letters, digits, '-' or '_'".into(),
        ));
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct MemorySecretStore {
    values: Mutex<BTreeMap<(String, SecretKind), SecretString>>,
}

impl SecretStore for MemorySecretStore {
    fn get(&self, profile: &str, kind: SecretKind) -> Result<Option<SecretString>> {
        validate_profile(profile)?;
        let values = self.values.lock().map_err(|_| Error::StoreLock)?;
        Ok(values.get(&(profile.to_owned(), kind)).cloned())
    }

    fn set(&self, profile: &str, kind: SecretKind, secret: &SecretString) -> Result<()> {
        validate_profile(profile)?;
        self.values
            .lock()
            .map_err(|_| Error::StoreLock)?
            .insert((profile.to_owned(), kind), secret.clone());
        Ok(())
    }

    fn delete(&self, profile: &str, kind: SecretKind) -> Result<()> {
        validate_profile(profile)?;
        self.values
            .lock()
            .map_err(|_| Error::StoreLock)?
            .remove(&(profile.to_owned(), kind));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_round_trip_without_debug_disclosure() {
        let credentials = Credentials::new(
            "customer",
            "correct horse battery staple",
            "JBSWY3DPEHPK3PXP",
        )
        .unwrap();
        let encoded = credentials.encode().unwrap();
        let decoded = Credentials::decode(&encoded).unwrap();
        assert_eq!(decoded.username.expose_secret(), "customer");
        let debug = format!("{decoded:?}");
        assert!(!debug.contains("customer"));
        assert!(!debug.contains("correct horse"));
        assert!(!debug.contains("JBSW"));
    }

    #[test]
    fn profile_names_cannot_shape_keyring_keys() {
        assert!(validate_profile("personal-1").is_ok());
        assert!(validate_profile("").is_err());
        assert!(validate_profile("personal:session").is_err());
        assert!(validate_profile("../personal").is_err());
    }
}
