//! Public credentials and envelopes. Only public keys, signed records and sealed bytes leave a device.
use super::device;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ed25519_dalek::{Signature, Signer, SigningKey};
use hpke::{
    Deserializable, Kem, OpModeR, OpModeS, Serializable, aead::ChaCha20Poly1305, kdf::HkdfSha256, kem::X25519HkdfSha256,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub(super) type Secret = Zeroizing<[u8; 32]>;
type Suite = X25519HkdfSha256;

// Each caller supplies a distinct versioned domain. Only fixed, typed fields, never JSON maps.
pub(super) fn bytes(domain: &str, data: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(&(domain, data)).expect("fixed relay record must serialize")
}

pub(super) fn digest(domain: &str, data: &impl Serialize) -> String {
    crate::hex(&Sha256::digest(bytes(domain, data)))
}

pub(super) fn sign(key: &SigningKey, domain: &str, data: &impl Serialize) -> String {
    B64.encode(key.sign(&bytes(domain, data)).to_bytes())
}

pub(super) fn verify(key: &str, domain: &str, data: &impl Serialize, signature: &str) -> bool {
    let Some(key) = device::public_key(key) else { return false };
    let Some(sig) = B64.decode(signature).ok().and_then(|s| Signature::from_slice(&s).ok()) else { return false };
    key.verify_strict(&bytes(domain, data), &sig).is_ok()
}

pub(super) fn valid_wrapping(key: &str) -> bool {
    B64.decode(key).is_ok_and(|data| {
        data.len() == 32
            && data != [0; 32]
            && data[31] < 0x80
            && !(data[31] == 0x7f && data[1..31] == [0xff; 30] && data[0] >= 0xed)
            && <Suite as Kem>::PublicKey::from_bytes(&data).is_ok()
    })
}

pub(super) fn public(seed: &Secret) -> String {
    B64.encode(Suite::derive_keypair(&seed[..]).1.to_bytes())
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Envelope {
    enc: String,
    data: String,
}

impl Envelope {
    pub fn seal(recipient: &str, context: &[u8], secret: &Secret) -> Option<Self> {
        let public = <Suite as Kem>::PublicKey::from_bytes(&B64.decode(recipient).ok()?).ok()?;
        let (enc, data) = hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, Suite>(
            &OpModeS::Base,
            &public,
            context,
            &secret[..],
            &[],
        )
        .ok()?;
        Some(Self { enc: B64.encode(enc.to_bytes()), data: B64.encode(data) })
    }

    pub fn open(&self, seed: &Secret, context: &[u8]) -> Option<Secret> {
        let private = Suite::derive_keypair(&seed[..]).0;
        let enc = <Suite as Kem>::EncappedKey::from_bytes(&B64.decode(&self.enc).ok()?).ok()?;
        let data = Zeroizing::new(
            hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, Suite>(
                &OpModeR::Base,
                &private,
                &enc,
                context,
                &B64.decode(&self.data).ok()?,
                &[],
            )
            .ok()?,
        );
        Some(Zeroizing::new(data.as_slice().try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_recipient_can_open_an_envelope_in_its_intended_context() {
        let a = Zeroizing::new([1; 32]);
        let b = Zeroizing::new([2; 32]);
        let secret = Zeroizing::new([9; 32]);
        let mut envelope = Envelope::seal(&public(&a), b"enrollment", &secret).unwrap();
        assert_eq!(envelope.open(&a, b"enrollment").unwrap(), secret);
        assert!(envelope.open(&a, b"membership").is_none());
        assert!(envelope.open(&b, b"enrollment").is_none());
        envelope.data.pop();
        assert!(envelope.open(&a, b"enrollment").is_none());
        let valid = public(&a);
        assert!(valid_wrapping(&valid));
        let mut high_bit: [u8; 32] = B64.decode(&valid).unwrap().try_into().unwrap();
        high_bit[31] |= 0x80;
        assert!(!valid_wrapping(&B64.encode(high_bit)));
        let mut non_canonical = [0xff; 32];
        non_canonical[31] = 0x7f;
        non_canonical[0] = 0xed;
        assert!(!valid_wrapping(&B64.encode(non_canonical)));
        assert!(!valid_wrapping(&B64.encode([0; 32])));
    }
}
