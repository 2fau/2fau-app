//! Rust side of `touch_id.swift`.

use crate::device::{BiometricKey, UnwrapError};

extern "C" {
    fn twofau_touch_id_available() -> bool;
    fn twofau_touch_id_create(out: *mut u8, capacity: usize, length: *mut usize) -> i32;
    fn twofau_touch_id_wrap(
        key: *const u8,
        key_length: usize,
        secret: *const u8,
        secret_length: usize,
        out: *mut u8,
        capacity: usize,
        length: *mut usize,
    ) -> i32;
    fn twofau_touch_id_unwrap(
        key: *const u8,
        key_length: usize,
        wrapped: *const u8,
        wrapped_length: usize,
        reason: *const u8,
        reason_length: usize,
        out: *mut u8,
        capacity: usize,
        length: *mut usize,
    ) -> i32;
}

/// Run a call that fills a buffer. Swift refuses to write past `capacity`.
fn filled(
    capacity: usize,
    call: impl FnOnce(*mut u8, usize, *mut usize) -> i32,
) -> Result<Vec<u8>, i32> {
    let mut out = vec![0u8; capacity];
    let mut length = 0;
    match call(out.as_mut_ptr(), capacity, &mut length) {
        0 => {
            out.truncate(length);
            Ok(out)
        }
        code => Err(code),
    }
}

pub struct TouchId;

impl BiometricKey for TouchId {
    fn available(&self) -> bool {
        unsafe { twofau_touch_id_available() }
    }

    fn create(&self) -> Result<Vec<u8>, String> {
        filled(4096, |out, capacity, length| unsafe {
            twofau_touch_id_create(out, capacity, length)
        })
        .map_err(|_| "Touch ID is not available.".to_string())
    }

    fn wrap(&self, key: &[u8], secret: &[u8]) -> Result<Vec<u8>, String> {
        // A public key, nonce and tag come on top of the secret.
        filled(secret.len() + 256, |out, capacity, length| unsafe {
            twofau_touch_id_wrap(
                key.as_ptr(),
                key.len(),
                secret.as_ptr(),
                secret.len(),
                out,
                capacity,
                length,
            )
        })
        .map_err(|_| "Touch ID could not protect the passphrase.".to_string())
    }

    fn unwrap(&self, key: &[u8], wrapped: &[u8], reason: &str) -> Result<Vec<u8>, UnwrapError> {
        filled(wrapped.len(), |out, capacity, length| unsafe {
            twofau_touch_id_unwrap(
                key.as_ptr(),
                key.len(),
                wrapped.as_ptr(),
                wrapped.len(),
                reason.as_ptr(),
                reason.len(),
                out,
                capacity,
                length,
            )
        })
        .map_err(|code| match code {
            1 => UnwrapError::Cancelled,
            3 => UnwrapError::Gone,
            _ => UnwrapError::Failed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CI machines have no Secure Enclave:
    /// `cargo test -p twofau-app -- --ignored enclave_key`
    #[test]
    #[ignore = "needs a Mac with Touch ID"]
    fn an_enclave_key_wraps_without_a_prompt() {
        assert!(TouchId.available());
        let key = TouchId.create().unwrap();
        let wrapped = TouchId.wrap(&key, b"a-secret").unwrap();
        assert!(!wrapped.windows(8).any(|w| w == b"a-secret"));
        assert!(TouchId.wrap(b"not a key", b"a-secret").is_err());
    }

    /// Needs a finger on the sensor:
    /// `cargo test -p twofau-app -- --ignored fingerprint`
    #[test]
    #[ignore = "waits for a fingerprint"]
    fn a_fingerprint_releases_the_wrapped_secret() {
        assert!(TouchId.available());
        let key = TouchId.create().unwrap();
        let wrapped = TouchId.wrap(&key, b"a-secret").unwrap();
        let secret = TouchId.unwrap(&key, &wrapped, "test quick unlock");
        assert_eq!(secret, Ok(b"a-secret".to_vec()));
    }
}
