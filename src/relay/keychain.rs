//! One active account per local data root. A missing or locked keychain must never fall back to a file.
use super::client::Session;
use std::path::Path;

const MISSING: &str = "no relay session in the OS keychain; run mallee relay login";
const UNAVAILABLE: &str = "cannot read the OS keychain";
const FAILED: &str = "cannot update the relay session in the OS keychain";

#[cfg(target_os = "macos")]
mod os {
    use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};
    const SERVICE: &str = "org.mallee.relay";
    pub(super) fn load(key: &str) -> Result<Option<Vec<u8>>, String> {
        match get_generic_password(SERVICE, key) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.code() == -25300 => Ok(None), // errSecItemNotFound
            Err(_) => Err(super::UNAVAILABLE.into()),
        }
    }
    pub(super) fn save(key: &str, data: &[u8]) -> Result<(), String> {
        set_generic_password(SERVICE, key, data).map_err(|_| super::FAILED.into())
    }
    pub(super) fn clear(key: &str) -> Result<(), String> {
        match delete_generic_password(SERVICE, key) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == -25300 => Ok(()),
            Err(_) => Err(super::FAILED.into()),
        }
    }
}

#[cfg(target_os = "linux")]
mod os {
    use linux_keyutils::{KeyError, KeyPermissionsBuilder, KeyRing, KeyRingIdentifier, Permission};
    fn ring() -> Result<KeyRing, String> {
        KeyRing::from_special_id(KeyRingIdentifier::User, true).map_err(|_| "Linux user keyring unavailable".into())
    }
    pub(super) fn load(key: &str) -> Result<Option<Vec<u8>>, String> {
        match ring()?.search(key).and_then(|k| k.read_to_vec()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(KeyError::KeyDoesNotExist | KeyError::KeyExpired | KeyError::KeyRevoked) => Ok(None),
            Err(_) => Err(super::UNAVAILABLE.into()),
        }
    }
    pub(super) fn save(key: &str, data: &[u8]) -> Result<(), String> {
        let slot = ring()?.add_key(key, data).map_err(|_| super::FAILED)?;
        let perms = KeyPermissionsBuilder::builder().user(Permission::ALL).build();
        if slot.set_perms(perms).and_then(|_| slot.set_timeout(super::super::auth::LIFETIME as usize)).is_err() {
            let _ = slot.invalidate();
            return Err(super::FAILED.into());
        }
        Ok(())
    }
    pub(super) fn clear(key: &str) -> Result<(), String> {
        match ring()?.search(key).and_then(|k| k.invalidate()) {
            Ok(()) | Err(KeyError::KeyDoesNotExist | KeyError::KeyExpired | KeyError::KeyRevoked) => Ok(()),
            Err(_) => Err(super::FAILED.into()),
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod os {
    const ERROR: &str = "relay login needs macOS Keychain or the Linux user keyring";
    pub(super) fn load(_: &str) -> Result<Option<Vec<u8>>, String> {
        Err(ERROR.into())
    }
    pub(super) fn save(_: &str, _: &[u8]) -> Result<(), String> {
        Err(ERROR.into())
    }
    pub(super) fn clear(_: &str) -> Result<(), String> {
        Err(ERROR.into())
    }
}

fn slot(root: &Path) -> Result<String, String> {
    let path = root.canonicalize().map_err(|e| e.to_string())?;
    Ok(format!("mallee-relay-{}", crate::notes::hash(path.as_os_str().as_encoded_bytes())))
}

fn stored(key: &str) -> Result<Option<Session>, String> {
    os::load(key)?.map(|bytes| serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE.into())).transpose()
}

pub(super) fn load(root: &Path) -> Result<Session, String> {
    let _dir = super::directory(root, false)
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { MISSING.into() } else { e.to_string() })?;
    stored(&slot(root)?)?.ok_or_else(|| MISSING.into())
}

pub(super) fn available(root: &Path) -> Result<String, String> {
    let _dir = super::directory(root, true).map_err(|e| e.to_string())?;
    let key = slot(root)?;
    if stored(&key)?.is_some_and(|old| old.active()) {
        return Err("already signed in. Run mallee relay logout first, or logout --local if the relay is gone".into());
    }
    Ok(key)
}

pub(super) fn save(root: &Path, session: &Session) -> Result<(), String> {
    let dir = super::directory(root, true).map_err(|e| e.to_string())?;
    dir.lock().map_err(|e| e.to_string())?;
    os::save(&available(root)?, &serde_json::to_vec(session).map_err(|_| FAILED)?)
}

// A delayed logout response must not remove a newer login.
pub(super) fn forget(root: &Path, session: Option<&Session>) -> Result<(), String> {
    let dir = super::directory(root, true).map_err(|e| e.to_string())?;
    dir.lock().map_err(|e| e.to_string())?;
    let key = slot(root)?;
    if session.is_none() || stored(&key)?.as_ref() == session {
        os::clear(&key)?;
    }
    Ok(())
}
