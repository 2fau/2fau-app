//! Secrets this device may keep beside the vault so it can open without typing:
//! the passphrase in the OS keyring, or the passphrase encrypted to a biometric
//! key. Both sit behind traits so tests never touch the developer's keychain.

use std::sync::{Arc, Mutex};

const KEYRING_SERVICE: &str = "dev.artkost.2fau";
const KEYRING_USER: &str = "vault-passphrase";

pub trait SecretStore: Send + Sync {
    fn get(&self) -> Option<String>;
    fn set(&self, secret: &str) -> Result<(), String>;
    /// Removing an absent secret succeeds.
    fn delete(&self) -> Result<(), String>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum UnwrapError {
    Cancelled,
    /// The check failed this time, but the key is still good.
    Failed,
    /// The key can never be used again, e.g. the enrolled fingerprints changed.
    Gone,
}

/// A device-bound key whose private half is released only by a biometric check.
pub trait BiometricKey: Send + Sync {
    fn available(&self) -> bool;
    /// An opaque handle to a new key, useless on any other device.
    fn create(&self) -> Result<Vec<u8>, String>;
    /// Encrypts to the public half, so it never prompts.
    fn wrap(&self, key: &[u8], secret: &[u8]) -> Result<Vec<u8>, String>;
    /// Prompts the user, showing `reason`, and blocks until they answer.
    fn unwrap(&self, key: &[u8], wrapped: &[u8], reason: &str) -> Result<Vec<u8>, UnwrapError>;
}

#[derive(Clone)]
pub struct Device {
    pub keyring: Arc<dyn SecretStore>,
    pub biometrics: Arc<dyn BiometricKey>,
}

impl Device {
    /// The real OS keyring and, on macOS, Touch ID.
    pub fn os() -> Device {
        Device {
            keyring: Arc::new(OsKeyring {
                service: KEYRING_SERVICE,
            }),
            #[cfg(target_os = "macos")]
            biometrics: Arc::new(crate::touch_id::TouchId),
            #[cfg(not(target_os = "macos"))]
            biometrics: Arc::new(NoBiometrics),
        }
    }

    /// Nothing outlives the process. For tests.
    pub fn in_memory() -> Device {
        Device {
            keyring: Arc::new(MemoryStore::default()),
            biometrics: Arc::new(NoBiometrics),
        }
    }
}

struct OsKeyring {
    service: &'static str,
}

impl OsKeyring {
    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(self.service, KEYRING_USER).map_err(|e| e.to_string())
    }
}

impl SecretStore for OsKeyring {
    fn get(&self) -> Option<String> {
        self.entry().ok()?.get_password().ok()
    }

    fn set(&self, secret: &str) -> Result<(), String> {
        self.entry()?
            .set_password(secret)
            .map_err(|e| e.to_string())
    }

    fn delete(&self) -> Result<(), String> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[derive(Default)]
struct MemoryStore(Mutex<Option<String>>);

impl SecretStore for MemoryStore {
    fn get(&self) -> Option<String> {
        self.0.lock().expect("secret mutex").clone()
    }

    fn set(&self, secret: &str) -> Result<(), String> {
        *self.0.lock().expect("secret mutex") = Some(secret.to_string());
        Ok(())
    }

    fn delete(&self) -> Result<(), String> {
        *self.0.lock().expect("secret mutex") = None;
        Ok(())
    }
}

struct NoBiometrics;

impl BiometricKey for NoBiometrics {
    fn available(&self) -> bool {
        false
    }

    fn create(&self) -> Result<Vec<u8>, String> {
        Err("Not supported on this device.".to_string())
    }

    fn wrap(&self, _key: &[u8], _secret: &[u8]) -> Result<Vec<u8>, String> {
        Err("Not supported on this device.".to_string())
    }

    fn unwrap(&self, _key: &[u8], _wrapped: &[u8], _reason: &str) -> Result<Vec<u8>, UnwrapError> {
        Err(UnwrapError::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a real, unlocked keyring, so it is run by hand:
    /// `cargo test -p twofau-app -- --ignored os_keyring`
    #[test]
    #[ignore = "writes to the OS keyring"]
    fn os_keyring_outlives_the_entry_that_wrote_it() {
        let store = OsKeyring {
            service: "dev.artkost.2fau.test",
        };
        store.set("a-secret").unwrap();
        let read_back = store.get();
        store.delete().unwrap();
        assert_eq!(read_back.as_deref(), Some("a-secret"));
        assert_eq!(store.get(), None);
        store.delete().unwrap();
    }
}
