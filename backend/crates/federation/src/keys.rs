//! The signing keys of an instance (E05-04): Ed25519 key pairs (generation, signing, verification) and their public
//! form in the actor document, a `Multikey` with the key as multibase string (docs/federation.md, docs/vocabulary.md).
//!
//! Where the private keys are stored and how they are rotated is the business of the backend (`fedifinance-api`);
//! this module only knows the cryptography and the document format.

use ring::{
    rand::SystemRandom,
    signature::{self, Ed25519KeyPair, KeyPair as _},
};
use serde::{Deserialize, Serialize};

use crate::{Domain, Error, Scheme};

/// `type` of the key objects in the actor document.
pub const MULTIKEY: &str = "Multikey";
/// Length of an Ed25519 public key in bytes.
pub const PUBLIC_KEY_LEN: usize = 32;
/// Multicodec prefix of an Ed25519 public key (`0xed`, as unsigned varint `0xed 0x01`).
const ED25519_PUB: [u8; 2] = [0xed, 0x01];
const BASE58: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// An Ed25519 key pair of an instance.
pub struct SigningKey {
    pair: Ed25519KeyPair,
}

impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SigningKey")
            .field("public_key", &multibase(&self.public_key()))
            .finish_non_exhaustive()
    }
}

impl SigningKey {
    /// A new random key pair and its private key in PKCS#8 form (to be stored encrypted, never in plain text).
    pub fn generate() -> Result<(Self, Vec<u8>), Error> {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| Error::InvalidKey("the system random generator failed".to_owned()))?;
        let key = Self::from_pkcs8(pkcs8.as_ref())?;
        Ok((key, pkcs8.as_ref().to_vec()))
    }

    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, Error> {
        Ed25519KeyPair::from_pkcs8(pkcs8)
            .map(|pair| Self { pair })
            .map_err(|_| Error::InvalidKey("not an Ed25519 PKCS#8 private key".to_owned()))
    }

    pub fn public_key(&self) -> [u8; PUBLIC_KEY_LEN] {
        let mut key = [0; PUBLIC_KEY_LEN];
        key.copy_from_slice(self.pair.public_key().as_ref());
        key
    }

    /// The signature (64 bytes) of `message`.
    pub fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.pair.sign(message).as_ref().to_vec()
    }
}

/// Verifies an Ed25519 `signature` of `message` against a public key.
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), Error> {
    signature::UnparsedPublicKey::new(&signature::ED25519, public_key)
        .verify(message, signature)
        .map_err(|_| Error::InvalidKey("the signature does not match".to_owned()))
}

/// The key id of key number `serial` of the actor at `actor_url`: the actor URL with a fragment. A new number per
/// key tells the keys apart in the signature (`keyid`) and in the actor document, also while a rotated key is still
/// accepted.
pub fn key_id(actor_url: &str, serial: i64) -> String {
    format!("{actor_url}#key-{serial}")
}

/// The instance a key id (`keyid` of a signature) claims to belong to: its domain and the URL of its actor. Only
/// the exact form produced by [`key_id`] for an actor at `{origin}/actor` is accepted, so a key id cannot point
/// anywhere but to the actor of the domain it names.
pub fn owner_of(key_id: &str, scheme: Scheme) -> Result<(Domain, String), Error> {
    let invalid = || Error::InvalidKey(format!("`{key_id}` is not the id of an instance key"));
    let rest = key_id
        .strip_prefix(scheme.as_str())
        .and_then(|rest| rest.strip_prefix("://"))
        .ok_or_else(invalid)?;
    let (host, serial) = rest.split_once("/actor#key-").ok_or_else(invalid)?;
    if serial.is_empty() || !serial.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid());
    }
    let domain = Domain::parse(host)?;
    let actor_url = format!("{}/actor", domain.origin(scheme));
    // `Domain::parse` normalises (case, whitespace); the key id has to be the canonical form.
    if !key_id.starts_with(&actor_url) {
        return Err(invalid());
    }
    Ok((domain, actor_url))
}

/// A public key as published in the actor document (`publicKey` and `retiredKeys`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Multikey {
    /// Key id: the actor URL with a fragment, see [`key_id`].
    pub id: String,
    /// `Multikey`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The actor the key belongs to.
    pub controller: String,
    /// The Ed25519 public key as multibase string (`z` + base58btc of the multicodec-prefixed key).
    pub public_key_multibase: String,
    /// RFC 3339 timestamp from which the key is no longer used to sign. Only keys that were rotated out carry it:
    /// signatures made before are still valid, later ones are not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked: Option<String>,
}

impl Multikey {
    pub fn ed25519(id: &str, controller: &str, public_key: &[u8; PUBLIC_KEY_LEN]) -> Self {
        Self {
            id: id.to_owned(),
            kind: MULTIKEY.to_owned(),
            controller: controller.to_owned(),
            public_key_multibase: multibase(public_key),
            revoked: None,
        }
    }

    /// The public key bytes.
    pub fn public_key(&self) -> Result<[u8; PUBLIC_KEY_LEN], Error> {
        parse_multibase(&self.public_key_multibase)
    }

    /// Checks a key that was fetched in the actor document `actor_url`: type, controller, a key id in the fragment
    /// of the actor URL, and a well-formed Ed25519 key.
    pub fn validate(&self, actor_url: &str) -> Result<(), Error> {
        let invalid = |reason: &str| Err(Error::InvalidDocument(format!("key: {reason}")));
        if self.kind != MULTIKEY {
            return invalid("`type` must be `Multikey`");
        }
        if self.controller != actor_url {
            return invalid("`controller` must be the actor");
        }
        if self
            .id
            .strip_prefix(actor_url)
            .and_then(|rest| rest.strip_prefix('#'))
            .is_none_or(str::is_empty)
        {
            return invalid("`id` must be the actor URL with a fragment");
        }
        self.public_key()
            .map(|_| ())
            .map_err(|error| Error::InvalidDocument(format!("key: {error}")))
    }
}

/// The multibase form of an Ed25519 public key: `z6Mk…`.
pub fn multibase(public_key: &[u8; PUBLIC_KEY_LEN]) -> String {
    let mut bytes = ED25519_PUB.to_vec();
    bytes.extend_from_slice(public_key);
    format!("z{}", base58_encode(&bytes))
}

pub fn parse_multibase(value: &str) -> Result<[u8; PUBLIC_KEY_LEN], Error> {
    let invalid = |reason: &str| Err(Error::InvalidKey(reason.to_owned()));
    let Some(encoded) = value.strip_prefix('z') else {
        return invalid("a multibase key starts with `z` (base58btc)");
    };
    let Some(bytes) = base58_decode(encoded) else {
        return invalid("the key is not base58btc");
    };
    let Some(key) = bytes.strip_prefix(&ED25519_PUB) else {
        return invalid("the key is not an Ed25519 public key (multicodec 0xed)");
    };
    key.try_into()
        .or_else(|_| invalid("an Ed25519 public key has 32 bytes"))
}

fn base58_encode(input: &[u8]) -> String {
    let zeros = input.iter().take_while(|byte| **byte == 0).count();
    // Digits in base 58, least significant first.
    let mut digits: Vec<u8> = Vec::new();
    for &byte in input {
        let mut carry = u32::from(byte);
        for digit in &mut digits {
            carry += u32::from(*digit) << 8;
            *digit = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut encoded = "1".repeat(zeros);
    encoded.extend(
        digits
            .iter()
            .rev()
            .map(|d| char::from(BASE58[usize::from(*d)])),
    );
    encoded
}

fn base58_decode(input: &str) -> Option<Vec<u8>> {
    let zeros = input.bytes().take_while(|byte| *byte == b'1').count();
    // Bytes, least significant first.
    let mut bytes: Vec<u8> = Vec::new();
    for character in input.bytes() {
        let mut carry = BASE58.iter().position(|c| *c == character)? as u32;
        for byte in &mut bytes {
            carry += u32::from(*byte) * 58;
            *byte = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let mut decoded = vec![0; zeros];
    decoded.extend(bytes.iter().rev());
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_of_a_key_id_is_found_in_its_canonical_form_only() {
        let (domain, actor) = owner_of("https://f1.com/actor#key-12", Scheme::Https).unwrap();
        assert_eq!(
            (domain.as_str(), actor.as_str()),
            ("f1.com", "https://f1.com/actor")
        );
        let (domain, actor) =
            owner_of(&key_id("http://localhost:8080/actor", 3), Scheme::Http).unwrap();
        assert_eq!(
            (domain.as_str(), actor.as_str()),
            ("localhost:8080", "http://localhost:8080/actor")
        );
        for bad in [
            "http://f1.com/actor#key-1",
            "https://F1.com/actor#key-1",
            "https://f1.com/actor#key-",
            "https://f1.com/actor#key-1a",
            "https://f1.com/actor#key-1#x",
            "https://f1.com/other#key-1",
            "https://f1.com/actor",
            "https://f1.com@evil.example/actor#key-1",
            "https://f1.com/x/../actor#key-1",
            "https:///actor#key-1",
            "f1.com/actor#key-1",
            "",
        ] {
            assert!(owner_of(bad, Scheme::Https).is_err(), "{bad}");
        }
    }

    const ACTOR: &str = "https://acme.example/actor";
    /// The Ed25519 example key of the did:key specification.
    const EXAMPLE: &str = "z6MkhaXgBZDvotDkL5257faiztiGiC2QtKLGpbnnEGta2doK";

    #[test]
    fn base58_matches_the_known_vectors() {
        for (bytes, encoded) in [
            (&b""[..], ""),
            (&[0][..], "1"),
            (&[0, 0, 1][..], "112"),
            (&b"Hello World!"[..], "2NEpo7TZRRrLZSi2U"),
            (&[0xff; 4][..], "7YXq9G"),
        ] {
            assert_eq!(base58_encode(bytes), encoded);
            assert_eq!(base58_decode(encoded).unwrap(), bytes);
        }
        assert_eq!(base58_decode("0OIl"), None);
    }

    #[test]
    fn the_multibase_form_matches_the_specification() {
        let key = parse_multibase(EXAMPLE).unwrap();
        assert_eq!(multibase(&key), EXAMPLE);
    }

    #[test]
    fn malformed_multibase_keys_are_rejected() {
        let short = format!("z{}", base58_encode(&[0xed, 0x01, 1, 2, 3]));
        let wrong_codec = format!(
            "z{}",
            base58_encode(&[[0x12, 0x00].as_slice(), &[7; 32]].concat())
        );
        for value in ["", "z", "6Mk", "z0OIl", &short, &wrong_codec] {
            assert!(
                matches!(parse_multibase(value), Err(Error::InvalidKey(_))),
                "{value}"
            );
        }
    }

    #[test]
    fn a_generated_key_signs_and_is_verified_with_the_published_key() {
        let (key, pkcs8) = SigningKey::generate().unwrap();
        let reloaded = SigningKey::from_pkcs8(&pkcs8).unwrap();
        assert_eq!(reloaded.public_key(), key.public_key());

        let multikey = Multikey::ed25519(&key_id(ACTOR, 1), ACTOR, &key.public_key());
        assert_eq!(multikey.validate(ACTOR), Ok(()));
        let json = serde_json::to_value(&multikey).unwrap();
        assert_eq!(json["id"], "https://acme.example/actor#key-1");
        assert_eq!(json["type"], "Multikey");
        assert!(
            json["publicKeyMultibase"]
                .as_str()
                .unwrap()
                .starts_with("z6Mk")
        );
        assert!(json.get("revoked").is_none());

        let signature = reloaded.sign(b"message");
        let public = multikey.public_key().unwrap();
        assert_eq!(verify(&public, b"message", &signature), Ok(()));
        assert!(verify(&public, b"other", &signature).is_err());
        let (other, _) = SigningKey::generate().unwrap();
        assert!(verify(&other.public_key(), b"message", &signature).is_err());
    }

    #[test]
    fn generated_keys_differ_and_do_not_leak_in_debug_output() {
        let (a, pkcs8) = SigningKey::generate().unwrap();
        let (b, _) = SigningKey::generate().unwrap();
        assert_ne!(a.public_key(), b.public_key());
        let debug = format!("{a:?}");
        assert!(debug.contains(&multibase(&a.public_key())));
        assert!(!debug.contains(&format!("{:?}", &pkcs8[..8])));
        assert!(SigningKey::from_pkcs8(&[1, 2, 3]).is_err());
    }

    #[test]
    fn foreign_keys_are_rejected() {
        let good = Multikey::ed25519(&key_id(ACTOR, 2), ACTOR, &parse_multibase(EXAMPLE).unwrap());
        assert_eq!(good.validate(ACTOR), Ok(()));
        let cases = [
            Multikey {
                kind: "Key".to_owned(),
                ..good.clone()
            },
            Multikey {
                controller: "https://evil.example/actor".to_owned(),
                ..good.clone()
            },
            Multikey {
                id: "https://evil.example/actor#key-2".to_owned(),
                ..good.clone()
            },
            Multikey {
                id: format!("{ACTOR}#"),
                ..good.clone()
            },
            Multikey {
                id: ACTOR.to_owned(),
                ..good.clone()
            },
            Multikey {
                public_key_multibase: "zabc".to_owned(),
                ..good.clone()
            },
        ];
        for key in cases {
            assert!(
                matches!(key.validate(ACTOR), Err(Error::InvalidDocument(_))),
                "{key:?}"
            );
        }
    }
}
