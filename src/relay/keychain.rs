//! One active account per local data root. A missing or locked keychain must never fall back to a file.
use super::{client::Session, keys::Secret};
use ed25519_dalek::SigningKey;
use std::{collections::BTreeMap, path::Path};
use zeroize::Zeroizing;

pub(super) const MISSING: &str = "no relay session in the OS keychain; run mallee relay login";
const UNAVAILABLE: &str = "cannot read the OS keychain";
const FAILED: &str = "cannot update the relay session in the OS keychain";

#[cfg(target_os = "macos")]
mod os {
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };
    const SERVICE: &str = "org.mallee.relay";
    pub(super) fn load(key: &str) -> Result<Option<Vec<u8>>, String> {
        match get_generic_password(SERVICE, key) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.code() == -25300 => Ok(None), // errSecItemNotFound
            Err(_) => Err(super::UNAVAILABLE.into()),
        }
    }
    pub(super) fn save(key: &str, data: &[u8], _: bool) -> Result<(), String> {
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
        KeyRing::from_special_id(KeyRingIdentifier::User, true)
            .map_err(|_| "Linux user keyring unavailable".into())
    }
    pub(super) fn load(key: &str) -> Result<Option<Vec<u8>>, String> {
        match ring()?.search(key).and_then(|k| k.read_to_vec()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(KeyError::KeyDoesNotExist | KeyError::KeyExpired | KeyError::KeyRevoked) => {
                Ok(None)
            }
            Err(_) => Err(super::UNAVAILABLE.into()),
        }
    }
    pub(super) fn save(key: &str, data: &[u8], expires: bool) -> Result<(), String> {
        let ring = ring()?;
        if !expires && let Ok(saved) = ring.search(key) {
            return saved.update(&data).map_err(|_| super::FAILED.into());
        }
        let slot = ring.add_key(key, data).map_err(|_| super::FAILED)?;
        let perms = KeyPermissionsBuilder::builder()
            .user(Permission::ALL)
            .build();
        if slot.set_perms(perms).is_err()
            || expires
                && slot
                    .set_timeout(super::super::auth::LIFETIME as usize)
                    .is_err()
        {
            let _ = slot.invalidate();
            return Err(super::FAILED.into());
        }
        Ok(())
    }
    pub(super) fn clear(key: &str) -> Result<(), String> {
        match ring()?.search(key).and_then(|k| k.invalidate()) {
            Ok(())
            | Err(KeyError::KeyDoesNotExist | KeyError::KeyExpired | KeyError::KeyRevoked) => {
                Ok(())
            }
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
    pub(super) fn save(_: &str, _: &[u8], _: bool) -> Result<(), String> {
        Err(ERROR.into())
    }
    pub(super) fn clear(_: &str) -> Result<(), String> {
        Err(ERROR.into())
    }
}

fn slot(root: &Path) -> Result<String, String> {
    let path = root.canonicalize().map_err(|e| e.to_string())?;
    Ok(format!(
        "mallee-relay-{}",
        crate::notes::hash(path.as_os_str().as_encoded_bytes())
    ))
}

fn stored(key: &str) -> Result<Option<Session>, String> {
    os::load(key)?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE.into()))
        .transpose()
}

// Keep device keys discoverable after the separate 24-hour session entry expires.
type Devices = BTreeMap<String, [u8; 32]>;

fn device_id(session: &Session) -> String {
    format!("{}:{}", session.origin, session.user.account)
}
fn devices(slot: &str) -> Result<Devices, String> {
    read_keys(&format!("{slot}-devices"))
}

fn read_keys(name: &str) -> Result<Devices, String> {
    let Some(bytes) = os::load(name)? else {
        return Ok(Devices::new());
    };
    serde_json::from_slice(&bytes).map_err(|_| {
        "invalid device keys. To erase all keys for this data root, run mallee relay logout --local --forget-all-devices"
            .into()
    })
}

fn put_devices(slot: &str, keys: &Devices) -> Result<(), String> {
    let name = format!("{slot}-devices");
    if keys.is_empty() {
        os::clear(&name)
    } else {
        os::save(&name, &serde_json::to_vec(keys).map_err(|_| FAILED)?, false)
    }
}

// Leave the v1 signing map byte-compatible with #53. A failed upgrade must never erase it.
fn wraps(slot: &str) -> Result<Devices, String> {
    read_keys(&format!("{slot}-wrap"))
}

fn put_wraps(slot: &str, keys: &Devices) -> Result<(), String> {
    let name = format!("{slot}-wrap");
    if keys.is_empty() {
        os::clear(&name)
    } else {
        os::save(&name, &serde_json::to_vec(keys).map_err(|_| FAILED)?, false)
    }
}

pub(super) fn wrapping(
    root: &Path,
    session: &Session,
    create: bool,
) -> Result<Option<Secret>, String> {
    let dir = super::directory(root, false).map_err(|e| e.to_string())?;
    dir.lock().map_err(|e| e.to_string())?;
    let slot = slot(root)?;
    if create && !session.active() {
        return Err(super::client::DENIED.into());
    }
    let mut keys = wraps(&slot)?;
    let id = session.device()?;
    if create && !keys.contains_key(&id) {
        if !stored(&slot)?.is_some_and(|s| s.token == session.token && s.active())
            || device(root, session)?
                .as_ref()
                .map(super::device::public)
                .as_ref()
                != Some(&id)
        {
            return Err("device changed before enrollment".into());
        }
        keys.insert(id.clone(), super::auth::random()?);
        put_wraps(&slot, &keys)?;
        if wraps(&slot)?.get(&id) != keys.get(&id) {
            return Err(FAILED.into());
        }
    }
    Ok(keys.remove(&id).map(Zeroizing::new))
}

pub(super) fn signing(
    root: &Path,
    origin: &str,
    account: &str,
) -> Result<Option<SigningKey>, String> {
    Ok(devices(&slot(root)?)?
        .get(&format!("{origin}:{account}"))
        .map(SigningKey::from_bytes))
}

pub(super) fn device(root: &Path, session: &Session) -> Result<Option<SigningKey>, String> {
    signing(root, &session.origin, &session.user.account)
}

pub(super) fn load(root: &Path) -> Result<Session, String> {
    let _dir = super::directory(root, false).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            MISSING.into()
        } else {
            e.to_string()
        }
    })?;
    stored(&slot(root)?)?.ok_or_else(|| MISSING.into())
}

pub(super) fn load_with_device(root: &Path) -> Result<Session, String> {
    let mut session = load(root)?;
    session.key = device(root, &session)?;
    if session.key.is_none() {
        return Err("missing device key. Sign out and log in again".into());
    }
    session.wrap = wrapping(root, &session, false)?;
    session.root = Some(root.to_owned());
    Ok(session)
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
    let slot = available(root)?;
    let key = session.key.as_ref().ok_or(FAILED)?;
    let mut keys = devices(&slot)?;
    let id = device_id(session);
    let bytes = serde_json::to_vec(session).map_err(|_| FAILED)?;
    let existing = keys.get(&id);
    if existing.is_some_and(|old| old != key.as_bytes()) || existing.is_none() && !session.new_key {
        return Err("local device key changed during login".into());
    }
    if existing.is_some() {
        return os::save(&slot, &bytes, true);
    }
    keys.insert(id.clone(), key.to_bytes());
    put_devices(&slot, &keys)?;
    if let Err(e) = os::save(&slot, &bytes, true) {
        keys.remove(&id);
        put_devices(&slot, &keys)
            .map_err(|_| "session save failed and device key cleanup could not be confirmed")?;
        return Err(e);
    }
    Ok(())
}

pub(super) enum Forget {
    Session,
    Device,
    AllDevices,
}

// A delayed logout response must not remove a newer login.
pub(super) fn forget(root: &Path, session: Option<&Session>, what: Forget) -> Result<(), String> {
    let dir = super::directory(root, true).map_err(|e| e.to_string())?;
    dir.lock().map_err(|e| e.to_string())?;
    let key = slot(root)?;
    let prior = if session.is_some() || matches!(what, Forget::Device) {
        stored(&key)?
    } else {
        None
    };
    if let Some(session) = session
        && !prior.as_ref().is_some_and(|old| old.token == session.token)
    {
        return Ok(());
    }
    // Losing access to the device list must not retain a revoked credential.
    os::clear(&key)?;
    match what {
        Forget::Session => {}
        Forget::AllDevices => {
            os::clear(&format!("{key}-wrap"))?;
            os::clear(&format!("{key}-devices"))?;
        }
        Forget::Device => {
            let mut keys = devices(&key)?;
            let mut wrapping = wraps(&key)?;
            if let Some(prior) = prior {
                if let Some(seed) = keys.remove(&device_id(&prior)) {
                    wrapping.remove(&super::device::public(&SigningKey::from_bytes(&seed)));
                }
            } else if keys.len() <= 1 && wrapping.is_empty() {
                keys.clear();
            } else {
                return Err(
                    "Unidentified or enrolled device keys. Sign in to select one or use logout --local --forget-all-devices".into()
                );
            }
            put_devices(&key, &keys)?;
            put_wraps(&key, &wrapping)?;
        }
    }
    Ok(())
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
#[test]
#[ignore = "requires an unlocked native keychain, uses a disposable temporary data root"]
fn revocation_clears_the_session_even_if_the_device_list_is_corrupt() {
    let root = tempfile::tempdir().unwrap();
    let slot = slot(root.path()).unwrap();
    let keys = format!("{slot}-devices");
    let bytes = br#"{"origin":"local","user":{"account":"a","name":"ada","expires":1},"token":"disposable"}"#;
    let session = serde_json::from_slice(bytes).unwrap();
    os::save(&slot, bytes, true).unwrap();
    os::save(&keys, b"corrupt", false).unwrap();
    let wrap = format!("{slot}-wrap");
    os::save(&wrap, b"corrupt", false).unwrap();
    let restore = wraps(&slot).unwrap_err();
    let result = forget(root.path(), Some(&session), Forget::Device);
    let missing = os::load(&slot).unwrap().is_none();
    forget(root.path(), None, Forget::AllDevices).unwrap();
    assert!(restore.contains("--forget-all-devices") && os::load(&wrap).unwrap().is_none());
    assert!(result.is_err() && missing && os::load(&keys).unwrap().is_none());
}
