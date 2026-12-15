//! Key management of the federation (E05-04): one Ed25519 key pair per instance, rotation, secure storage.
//!
//! The private key is stored in the table `federation_keys`, but only encrypted with AES-256-GCM. The key that
//! encrypts it (`FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY`) is a secret of the deployment and never in the database,
//! so a database dump or backup is of no use to an attacker. A retired key loses its private part at once.
//! The public keys go into the actor document (`publicKey`, `retiredKeys`).

use std::time::Duration;

use fedifinance_common::config::{Secret, parse_key_encryption_key};
use fedifinance_federation::keys::{Multikey, SigningKey, key_id, multibase};
use fedifinance_infra::{
    InfraError, PgPool,
    federation_keys::{FederationKeys, NewKey, StoredKey},
};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// How long a rotated key stays in the actor document unless asked otherwise: longer than the longest time that
/// partners may cache the actor (24 hours) plus the retries of queued deliveries.
pub const DEFAULT_GRACE: Duration = Duration::from_secs(7 * 24 * 3600);
/// The longest grace period.
pub const MAX_GRACE: Duration = Duration::from_secs(30 * 24 * 3600);

/// Version byte of the sealed private key, so that the format can change later.
const SEALED_VERSION: u8 = 1;
/// Binds a sealed key to its purpose; the public key is appended, so a blob cannot be moved to another key.
const AAD_PREFIX: &[u8] = b"fedifinance/federation-key/v1/";

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error(transparent)]
    Store(#[from] InfraError),
    #[error("FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY is not a valid key")]
    InvalidEncryptionKey,
    #[error(
        "the private signing key cannot be decrypted (wrong FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY?)"
    )]
    Unsealable,
    #[error("signing key: {0}")]
    Key(#[from] fedifinance_federation::Error),
    #[error("the system random generator failed")]
    Random,
    #[error("the private signing key cannot be encrypted")]
    Seal,
    #[error("the stored public key is not an Ed25519 key")]
    Corrupt,
    #[error("timestamp: {0}")]
    Time(#[from] time::error::Format),
}

/// The key the instance signs with.
#[derive(Debug)]
pub struct ActiveKey {
    /// Key id for the signature (`keyid`): the actor URL with the fragment `#key-<n>`.
    pub key_id: String,
    pub key: SigningKey,
}

/// A public key as the operator sees it.
#[derive(Debug, Clone)]
pub struct KeyInfo {
    pub key_id: String,
    pub public_key_multibase: String,
    pub created_at: OffsetDateTime,
    pub retired_at: Option<OffsetDateTime>,
    pub published_until: Option<OffsetDateTime>,
}

/// The result of a rotation.
#[derive(Debug, Clone)]
pub struct Rotated {
    pub retired: Option<KeyInfo>,
    pub active: KeyInfo,
}

/// The keys of the actor document: the active key and the retired ones that are still published.
#[derive(Debug, Clone)]
pub struct PublishedKeys {
    pub current: Multikey,
    pub retired: Vec<Multikey>,
}

pub struct Keys {
    store: FederationKeys,
    encryption: LessSafeKey,
    actor_url: String,
}

impl Keys {
    pub fn new(pool: PgPool, encryption_key: &Secret, actor_url: String) -> Result<Self, KeyError> {
        let bytes = parse_key_encryption_key(encryption_key.expose())
            .ok_or(KeyError::InvalidEncryptionKey)?;
        let encryption =
            UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| KeyError::InvalidEncryptionKey)?;
        Ok(Self {
            store: FederationKeys::new(pool),
            encryption: LessSafeKey::new(encryption),
            actor_url,
        })
    }

    /// Makes sure the instance has a key (creates the first one at the first start) and returns the signing key.
    pub async fn active(&self) -> Result<ActiveKey, KeyError> {
        let stored = match self.store.active().await? {
            Some(stored) => stored,
            None => self.store.create_if_absent(&self.generate()?).await?,
        };
        let sealed = stored
            .sealed_private_key
            .as_deref()
            .ok_or(KeyError::Unsealable)?;
        let pkcs8 = self.open(sealed, &stored.public_key)?;
        let key = SigningKey::from_pkcs8(&pkcs8)?;
        if key.public_key().as_slice() != stored.public_key.as_slice() {
            return Err(KeyError::Unsealable);
        }
        Ok(ActiveKey {
            key_id: key_id(&self.actor_url, stored.id),
            key,
        })
    }

    /// Replaces the signing key by a new one. The old key stays in the actor document for `grace`
    /// (`Duration::ZERO`: removed at once, for a compromised key).
    pub async fn rotate(&self, grace: Duration) -> Result<Rotated, KeyError> {
        let grace = grace.min(MAX_GRACE);
        let rotation = self.store.rotate(&self.generate()?, grace).await?;
        Ok(Rotated {
            retired: rotation
                .retired
                .as_ref()
                .map(|key| self.info(key))
                .transpose()?,
            active: self.info(&rotation.active)?,
        })
    }

    /// The keys for the actor document. Creates the first key if the instance has none yet.
    pub async fn published(&self) -> Result<PublishedKeys, KeyError> {
        self.active().await?;
        let mut current = None;
        let mut retired = Vec::new();
        for stored in self.store.published().await? {
            let mut key = self.multikey(&stored)?;
            if stored.is_active() {
                current = Some(key);
            } else {
                key.revoked = stored.retired_at.map(rfc3339).transpose()?;
                retired.push(key);
            }
        }
        // `active()` made sure that one exists; a rotation in between replaces it, never removes it.
        let current = current.ok_or(KeyError::Unsealable)?;
        Ok(PublishedKeys { current, retired })
    }

    /// Every key the instance ever had, the newest first.
    pub async fn history(&self) -> Result<Vec<KeyInfo>, KeyError> {
        self.active().await?;
        let keys = self.store.history().await?;
        keys.iter().map(|key| self.info(key)).collect()
    }

    fn info(&self, stored: &StoredKey) -> Result<KeyInfo, KeyError> {
        Ok(KeyInfo {
            key_id: key_id(&self.actor_url, stored.id),
            public_key_multibase: multibase(&public_key(stored)?),
            created_at: stored.created_at,
            retired_at: stored.retired_at,
            published_until: stored.publish_until,
        })
    }

    fn multikey(&self, stored: &StoredKey) -> Result<Multikey, KeyError> {
        Ok(Multikey::ed25519(
            &key_id(&self.actor_url, stored.id),
            &self.actor_url,
            &public_key(stored)?,
        ))
    }

    /// A new key pair, ready to be stored: the private key sealed.
    fn generate(&self) -> Result<NewKey, KeyError> {
        let (key, pkcs8) = SigningKey::generate()?;
        let public = key.public_key();
        Ok(NewKey {
            public_key: public.to_vec(),
            sealed_private_key: self.seal(&pkcs8, &public)?,
        })
    }

    /// `version | nonce | ciphertext + tag`
    fn seal(&self, plain: &[u8], public_key: &[u8]) -> Result<Vec<u8>, KeyError> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| KeyError::Random)?;
        let mut data = plain.to_vec();
        self.encryption
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad(public_key)),
                &mut data,
            )
            .map_err(|_| KeyError::Seal)?;
        let mut sealed = vec![SEALED_VERSION];
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&data);
        Ok(sealed)
    }

    fn open(&self, sealed: &[u8], public_key: &[u8]) -> Result<Vec<u8>, KeyError> {
        let (version, rest) = sealed.split_first().ok_or(KeyError::Unsealable)?;
        if *version != SEALED_VERSION || rest.len() < NONCE_LEN {
            return Err(KeyError::Unsealable);
        }
        let (nonce, data) = rest.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| KeyError::Unsealable)?;
        let mut data = data.to_vec();
        let plain = self
            .encryption
            .open_in_place(nonce, Aad::from(aad(public_key)), &mut data)
            .map_err(|_| KeyError::Unsealable)?;
        Ok(plain.to_vec())
    }
}

fn aad(public_key: &[u8]) -> Vec<u8> {
    [AAD_PREFIX, public_key].concat()
}

fn public_key(stored: &StoredKey) -> Result<[u8; 32], KeyError> {
    stored
        .public_key
        .as_slice()
        .try_into()
        .map_err(|_| KeyError::Corrupt)
}

fn rfc3339(time: OffsetDateTime) -> Result<String, KeyError> {
    Ok(time.format(&Rfc3339)?)
}
