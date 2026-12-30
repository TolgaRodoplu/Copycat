//! This device's long-lived Ed25519 identity.
//!
//! The 4-digit group code is only a rendezvous. Trust is this keypair, pinned by
//! an already-trusted device during approval, so the private key is the one
//! secret worth protecting on disk.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use ed25519_dalek::{SecretKey, SigningKey, VerifyingKey};
use quinn::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

/// Stable, short, human-quotable device id: BLAKE3 of the public key, 8 bytes as hex.
pub type DeviceId = String;

pub struct Identity {
    signing: SigningKey,
}

impl Identity {
    /// Load the identity from `dir`, creating one on first run.
    pub fn load_or_create(dir: &Path) -> Result<Self> {
        let path = key_path(dir);
        match fs::read(&path) {
            Ok(bytes) => {
                let secret: SecretKey = bytes
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("{} is not a 32-byte key", path.display()))?;
                Ok(Self {
                    signing: SigningKey::from_bytes(&secret),
                })
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let id = Self::generate()?;
                id.save(dir)?;
                Ok(id)
            }
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Delete the identity in `dir`, so the next start creates a new one.
    pub fn delete(dir: &Path) -> Result<()> {
        let path = key_path(dir);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("deleting {}", path.display()))
            }
            _ => Ok(()),
        }
    }

    pub fn generate() -> Result<Self> {
        let mut secret: SecretKey = [0u8; 32];
        getrandom::fill(&mut secret).context("no OS entropy available")?;
        Ok(Self {
            signing: SigningKey::from_bytes(&secret),
        })
    }

    /// Write the key to `dir`, owner-readable only, replacing any existing file atomically.
    pub fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let path = key_path(dir);
        let tmp = path.with_extension("key.tmp");
        fs::write(&tmp, self.signing.as_bytes())
            .with_context(|| format!("writing {}", tmp.display()))?;
        restrict_to_owner(&tmp)?;
        fs::rename(&tmp, &path).with_context(|| format!("replacing {}", path.display()))?;
        Ok(())
    }

    pub fn verifying_key(&self) -> VerifyingKey {
        self.signing.verifying_key()
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.verifying_key().to_bytes()
    }

    pub fn device_id(&self) -> DeviceId {
        device_id_for(&self.public_key())
    }

    /// Exposed for the transport layer, which needs it to mint the QUIC certificate.
    pub fn signing_key(&self) -> &SigningKey {
        &self.signing
    }

    /// A self-signed certificate wrapping this identity, plus its private key.
    ///
    /// TLS insists on certificates; Copycat's trust model does not. This cert is
    /// a carrier for the Ed25519 public key and nothing more — no CA, no chain,
    /// no name validation. [`crate::transport`] compares the key inside it
    /// against a pinned copy, and the TLS handshake itself proves the peer holds
    /// the matching private key.
    pub fn quic_credentials(&self) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>)> {
        let pkcs8 = pkcs8_ed25519(self.signing.as_bytes());
        let key_pair = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(
            &PrivatePkcs8KeyDer::from(pkcs8.as_slice()),
            &rcgen::PKCS_ED25519,
        )
        .context("loading the Ed25519 key into rcgen")?;

        // The device id as CN is for human eyes in a packet capture; it is not
        // checked by anything. Giving it an SAN keeps rustls from complaining
        // about a nameless certificate.
        let mut params =
            rcgen::CertificateParams::new(vec![format!("{}.copycat", self.device_id())])
                .context("building certificate parameters")?;
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, self.device_id());

        let cert = params
            .self_signed(&key_pair)
            .context("self-signing the identity certificate")?;

        Ok((
            cert.der().clone(),
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8)),
        ))
    }
}

/// Wrap a raw 32-byte Ed25519 seed as PKCS#8 v1 DER (RFC 8410 §7).
///
/// Hand-assembled because the structure is fixed-length and constant for
/// Ed25519 — pulling in a DER encoder for 16 known bytes would be silly.
fn pkcs8_ed25519(seed: &SecretKey) -> Vec<u8> {
    let mut der = Vec::with_capacity(48);
    der.extend_from_slice(&[
        0x30, 0x2e, // SEQUENCE, 46 bytes follow
        0x02, 0x01, 0x00, // INTEGER 0 — PKCS#8 version
        0x30, 0x05, // SEQUENCE, 5 bytes — AlgorithmIdentifier
        0x06, 0x03, 0x2b, 0x65, 0x70, // OID 1.3.101.112, id-Ed25519
        0x04, 0x22, // OCTET STRING, 34 bytes — PrivateKey
        0x04, 0x20, // OCTET STRING, 32 bytes — CurvePrivateKey
    ]);
    der.extend_from_slice(seed);
    der
}

/// A peer's id, derivable by anyone who knows its public key.
pub fn device_id_for(public_key: &[u8; 32]) -> DeviceId {
    let hash = blake3::hash(public_key);
    hex_lower(&hash.as_bytes()[..8])
}

fn key_path(dir: &Path) -> PathBuf {
    dir.join("identity.key")
}

#[cfg(unix)]
fn restrict_to_owner(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .with_context(|| format!("chmod 600 {}", path.display()))
}

// Limitation: on Windows the key inherits the user-profile ACL, which keeps other
// non-admin users out but leaves it readable by anything running as this user.
// Upgrade path is DPAPI (CryptProtectData) or the `keyring` crate if the threat
// model ever includes local malware.
#[cfg(not(unix))]
fn restrict_to_owner(_path: &Path) -> Result<()> {
    Ok(())
}

/// Parse a 64-character hex string into a public key.
///
/// Strict on length: a short or odd-length string is a malformed key, never
/// something to pad out and hope about.
pub fn parse_hex_key(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *slot = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

pub fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
