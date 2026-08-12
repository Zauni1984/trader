//! Solana wallet handling.
//!
//! Loads a standard Solana keypair file (a JSON array of 64 bytes, as produced
//! by `solana-keygen`) and exposes the public address. The **secret key never
//! leaves this process** and is never written to the app config or journal.
//!
//! Transaction signing for live swaps uses ed25519 over the serialized
//! transaction message (see [`Wallet::sign_message`]); the byte-level
//! transaction handling lives in [`super::tx`].

use crate::{Error, Result};
use ed25519_dalek::{Signer, SigningKey};
use std::path::Path;

/// A loaded Solana keypair.
pub struct Wallet {
    /// 64-byte secret key: bytes[0..32] = seed, bytes[32..64] = public key.
    secret: [u8; 64],
}

impl Wallet {
    /// Load from a `solana-keygen` style JSON file (array of 64 integers).
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        let bytes: Vec<u8> = serde_json::from_str(&text)
            .map_err(|e| Error::Wallet(format!("invalid keypair file: {e}")))?;
        if bytes.len() != 64 {
            return Err(Error::Wallet(format!(
                "expected 64-byte keypair, got {} bytes",
                bytes.len()
            )));
        }
        let mut secret = [0u8; 64];
        secret.copy_from_slice(&bytes);
        let w = Self { secret };
        // Fail fast on a corrupt/mismatched keypair file rather than at
        // signing time (a wrong pubkey would produce an unspendable signature).
        w.verify_consistency()?;
        Ok(w)
    }

    /// Construct directly from 64 secret bytes (seed ‖ pubkey).
    #[allow(dead_code)]
    pub(crate) fn from_secret(secret: [u8; 64]) -> Self {
        Self { secret }
    }

    /// Check that the stored public key really is the one derived from the seed.
    fn verify_consistency(&self) -> Result<()> {
        let seed: [u8; 32] = self.secret[0..32]
            .try_into()
            .map_err(|_| Error::Wallet("bad seed length".into()))?;
        let derived = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
        if derived != self.pubkey_bytes() {
            return Err(Error::Wallet(
                "Keypair-Datei inkonsistent: öffentlicher Schlüssel passt nicht zum Seed.".into(),
            ));
        }
        Ok(())
    }

    /// The base58-encoded public address (the wallet's public key).
    pub fn address(&self) -> String {
        bs58::encode(&self.secret[32..64]).into_string()
    }

    /// The raw 32-byte public key.
    pub fn pubkey_bytes(&self) -> [u8; 32] {
        let mut pk = [0u8; 32];
        pk.copy_from_slice(&self.secret[32..64]);
        pk
    }

    /// Sign an arbitrary message (the serialized Solana transaction message)
    /// with ed25519, using `self.secret[0..32]` as the seed. Returns the raw
    /// 64-byte signature.
    pub fn sign_message(&self, msg: &[u8]) -> Result<[u8; 64]> {
        let seed: [u8; 32] = self.secret[0..32]
            .try_into()
            .map_err(|_| Error::Wallet("bad seed length".into()))?;
        let sk = SigningKey::from_bytes(&seed);
        if sk.verifying_key().to_bytes() != self.pubkey_bytes() {
            return Err(Error::Wallet("keypair seed/pubkey mismatch".into()));
        }
        Ok(sk.sign(msg).to_bytes())
    }
}

/// Build a valid 64-byte Solana keypair (seed ‖ derived pubkey) from a seed.
#[cfg(test)]
pub(crate) fn test_keypair(seed: [u8; 32]) -> [u8; 64] {
    let sk = SigningKey::from_bytes(&seed);
    let mut kp = [0u8; 64];
    kp[0..32].copy_from_slice(&seed);
    kp[32..64].copy_from_slice(&sk.verifying_key().to_bytes());
    kp
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Verifier, VerifyingKey};
    use std::io::Write;

    fn write_keypair(kp: &[u8; 64]) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        write!(f, "{}", serde_json::to_string(&kp.to_vec()).unwrap()).unwrap();
        f
    }

    #[test]
    fn loads_and_derives_address() {
        let kp = test_keypair([7u8; 32]);
        let f = write_keypair(&kp);
        let w = Wallet::load(f.path()).unwrap();
        assert_eq!(w.pubkey_bytes(), kp[32..64]);
        assert_eq!(w.address(), bs58::encode(&kp[32..64]).into_string());
    }

    #[test]
    fn rejects_wrong_length() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        write!(f, "[1,2,3]").unwrap();
        assert!(Wallet::load(f.path()).is_err());
    }

    #[test]
    fn rejects_inconsistent_keypair() {
        // seed ‖ wrong pubkey
        let mut kp = test_keypair([3u8; 32]);
        kp[40] ^= 0xff;
        let f = write_keypair(&kp);
        assert!(Wallet::load(f.path()).is_err());
    }

    #[test]
    fn signature_verifies_against_pubkey() {
        let w = Wallet::from_secret(test_keypair([9u8; 32]));
        let msg = b"solana transaction message bytes";
        let sig = w.sign_message(msg).unwrap();
        let vk = VerifyingKey::from_bytes(&w.pubkey_bytes()).unwrap();
        assert!(vk.verify(msg, &ed25519_dalek::Signature::from_bytes(&sig)).is_ok());
        // A tampered message must NOT verify.
        assert!(vk
            .verify(b"different message", &ed25519_dalek::Signature::from_bytes(&sig))
            .is_err());
    }
}
