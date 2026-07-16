//! Solana wallet handling.
//!
//! Loads a standard Solana keypair file (a JSON array of 64 bytes, as produced
//! by `solana-keygen`) and exposes the public address. The **secret key never
//! leaves this process** and is never written to the app config or journal.
//!
//! Transaction signing for live swaps is intentionally isolated here so that
//! enabling real on-chain execution is a single, well-defined step (see
//! [`Wallet::sign_message`]).

use crate::{Error, Result};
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
        Ok(Self { secret })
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

    /// Sign an arbitrary message (the serialized Solana transaction message).
    ///
    /// Live execution wires this into [`super::executor`]. It is deliberately a
    /// single seam: an ed25519 signer over `msg` using `self.secret[0..32]` as
    /// the seed. Until an audited signer is wired in, this returns an error so
    /// the app can never *silently* believe it sent real funds.
    pub fn sign_message(&self, _msg: &[u8]) -> Result<[u8; 64]> {
        Err(Error::Wallet(
            "live signing is not enabled yet — see wallet.rs::sign_message".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    // A deterministic 64-byte array where [32..64] is a known "pubkey".
    fn write_keypair() -> tempfile::NamedTempFile {
        let mut bytes = vec![0u8; 64];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = i as u8;
        }
        let mut f = tempfile::NamedTempFile::new().unwrap();
        write!(f, "{}", serde_json::to_string(&bytes).unwrap()).unwrap();
        f
    }

    #[test]
    fn loads_and_derives_address() {
        let f = write_keypair();
        let w = Wallet::load(f.path()).unwrap();
        // Address is base58 of bytes 32..64.
        let expected: Vec<u8> = (32u8..64u8).collect();
        assert_eq!(w.address(), bs58::encode(&expected).into_string());
        assert_eq!(w.pubkey_bytes()[0], 32);
    }

    #[test]
    fn rejects_wrong_length() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        write!(f, "[1,2,3]").unwrap();
        assert!(Wallet::load(f.path()).is_err());
    }
}
