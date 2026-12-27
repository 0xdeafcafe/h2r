//! Keys, read from the macOS Keychain or Windows Credential Manager when a
//! request is sent. A key is
//! held in a [`Secret`] that prints as `[key]`, is never cached to disk
//! and never goes into an error, a log or a provenance record.

use std::collections::BTreeMap;
use std::sync::Mutex;

pub use crate::voice::key::Secret;

use super::AiError;

/// The OpenAI key's Keychain service.
pub const OPENAI: &str = "openai";
/// The Fish Audio key's Keychain service.
pub const FISH: &str = "fishaudio";

/// Where keys come from.
pub trait KeyStore: Send + Sync {
    /// Whether a key is there (never its value).
    fn present(&self, service: &str) -> bool;
    fn get(&self, service: &str) -> Result<Secret, AiError>;
}

/// What a missing key says.
pub fn missing(service: &str) -> AiError {
    AiError::Unauthenticated(if cfg!(windows) {
        format!("no key in Windows Credential Manager ({service}): add one with `cmdkey /generic:{service} /user:me /pass`")
    } else {
        format!(
            "no key in the Keychain (service {service}): add one with `security add-generic-password -s {service} -a \"$USER\" -w`"
        )
    })
}

/// The system's store of secrets (`host_shell::vault`).
pub struct Keychain;

impl KeyStore for Keychain {
    fn present(&self, service: &str) -> bool {
        host_shell::vault::has(service).unwrap_or(false)
    }

    fn get(&self, service: &str) -> Result<Secret, AiError> {
        match host_shell::vault::find(service) {
            Ok(Some(value)) if value.bytes().all(|b| b.is_ascii_graphic()) => Ok(Secret::new(value)),
            _ => Err(missing(service)),
        }
    }
}

/// Keys held in memory, for tests.
#[derive(Default)]
pub struct MemKeys(Mutex<BTreeMap<String, String>>);

impl MemKeys {
    pub fn with(service: &str, value: &str) -> MemKeys {
        let k = MemKeys::default();
        k.set(service, value);
        k
    }

    pub fn set(&self, service: &str, value: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(service.to_owned(), value.to_owned());
    }
}

impl KeyStore for MemKeys {
    fn present(&self, service: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(service)
    }

    fn get(&self, service: &str) -> Result<Secret, AiError> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(service)
            .map(|v| Secret::new(v.as_str()))
            .ok_or_else(|| missing(service))
    }
}
