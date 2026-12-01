//! Byte-level Solana transaction signing.
//!
//! Jupiter's `/swap` endpoint returns a fully-built, **unsigned** transaction
//! (legacy or v0) as base64. We don't pull in the heavy `solana-sdk`; instead
//! we parse just enough of the wire format to:
//!
//! 1. locate the signature slots and the message,
//! 2. **verify our wallet is the fee payer** (account index 0) — so we can
//!    never be tricked into signing a transaction that spends from elsewhere,
//! 3. ed25519-sign the message and place the signature in slot 0.
//!
//! Wire format (both legacy and v0):
//! `[compact-u16 sig count][64-byte sig]... [message]`
//! Message header: an optional version byte (`0x80|v` for versioned), then a
//! 3-byte header, then a compact-u16 count of static account keys followed by
//! the 32-byte keys. Account 0 is the fee payer / first required signer.

use super::wallet::Wallet;
use crate::{Error, Result};
use base64::{engine::general_purpose::STANDARD, Engine};

/// Decode a compact-u16 (shortvec) at the start of `bytes`.
/// Returns `(value, bytes_consumed)`.
fn decode_shortvec(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut value = 0usize;
    let mut size = 0usize;
    for &b in bytes {
        value |= ((b & 0x7f) as usize) << (size * 7);
        size += 1;
        if b & 0x80 == 0 {
            return Some((value, size));
        }
        if size >= 3 {
            return None; // compact-u16 is at most 3 bytes
        }
    }
    None
}

/// The first static account key (fee payer) of a serialized message.
fn first_account_key(msg: &[u8]) -> Option<[u8; 32]> {
    if msg.is_empty() {
        return None;
    }
    // Skip the version byte on versioned messages.
    let mut off = if msg[0] & 0x80 != 0 { 1 } else { 0 };
    // 3-byte message header.
    off += 3;
    if off > msg.len() {
        return None;
    }
    // compact-u16 number of static account keys, then the keys.
    let (count, n) = decode_shortvec(&msg[off..])?;
    off += n;
    if count == 0 || msg.len() < off + 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&msg[off..off + 32]);
    Some(key)
}

/// Sign a base64 transaction with `wallet` (the fee payer) and return the
/// signed transaction as base64, ready for `sendTransaction`.
pub fn sign_transaction(tx_b64: &str, wallet: &Wallet) -> Result<String> {
    let mut bytes = STANDARD
        .decode(tx_b64.trim())
        .map_err(|e| Error::Dex(format!("Swap-Transaktion nicht dekodierbar: {e}")))?;

    let (num_sigs, hdr) =
        decode_shortvec(&bytes).ok_or_else(|| Error::Dex("Ungültige Transaktion (Signatur-Header).".into()))?;
    if num_sigs == 0 {
        return Err(Error::Dex("Transaktion erwartet keine Signatur.".into()));
    }
    let msg_start = hdr + num_sigs * 64;
    if bytes.len() <= msg_start {
        return Err(Error::Dex("Transaktion unvollständig (keine Nachricht).".into()));
    }

    let message = &bytes[msg_start..];
    let fee_payer = first_account_key(message)
        .ok_or_else(|| Error::Dex("Fee-Payer der Transaktion nicht lesbar.".into()))?;
    if fee_payer != wallet.pubkey_bytes() {
        return Err(Error::Dex(
            "Sicherheitsstopp: Deine Wallet ist nicht der Fee-Payer dieser Transaktion.".into(),
        ));
    }

    let signature = wallet.sign_message(message)?;
    // Signature slot 0 lives immediately after the compact-u16 count.
    bytes[hdr..hdr + 64].copy_from_slice(&signature);
    Ok(STANDARD.encode(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dex::wallet::{test_keypair, Wallet};
    use ed25519_dalek::{Verifier, VerifyingKey};

    /// Build a minimal unsigned v0 transaction with `fee_payer` as account 0.
    fn synthetic_tx(fee_payer: [u8; 32]) -> Vec<u8> {
        let mut msg = Vec::new();
        msg.push(0x80); // v0 version byte
        msg.extend_from_slice(&[1, 0, 0]); // header: 1 required sig
        msg.push(0x01); // 1 static account key
        msg.extend_from_slice(&fee_payer); // account 0
        msg.extend_from_slice(&[9u8; 32]); // recent blockhash
        msg.push(0x00); // 0 instructions
        msg.push(0x00); // 0 address-table lookups

        let mut tx = Vec::new();
        tx.push(0x01); // 1 signature slot
        tx.extend_from_slice(&[0u8; 64]); // empty signature
        tx.extend_from_slice(&msg);
        tx
    }

    #[test]
    fn shortvec_roundtrip() {
        assert_eq!(decode_shortvec(&[0x01]), Some((1, 1)));
        assert_eq!(decode_shortvec(&[0x7f]), Some((127, 1)));
        assert_eq!(decode_shortvec(&[0x80, 0x01]), Some((128, 2)));
    }

    #[test]
    fn signs_and_verifies_when_fee_payer_matches() {
        let kp = test_keypair([5u8; 32]);
        let wallet = Wallet::from_secret(kp);
        let mut pubkey = [0u8; 32];
        pubkey.copy_from_slice(&kp[32..64]);

        let tx = synthetic_tx(pubkey);
        let signed_b64 = sign_transaction(&STANDARD.encode(&tx), &wallet).unwrap();
        let signed = STANDARD.decode(signed_b64).unwrap();

        // Signature occupies bytes 1..65; message begins at 65.
        let sig: [u8; 64] = signed[1..65].try_into().unwrap();
        let message = &signed[65..];
        assert_eq!(message, &tx[65..], "message must be unchanged");

        let vk = VerifyingKey::from_bytes(&pubkey).unwrap();
        assert!(vk
            .verify(message, &ed25519_dalek::Signature::from_bytes(&sig))
            .is_ok());
    }

    #[test]
    fn rejects_when_wallet_is_not_fee_payer() {
        let wallet = Wallet::from_secret(test_keypair([5u8; 32]));
        // Fee payer is some *other* account.
        let tx = synthetic_tx([0xAB; 32]);
        assert!(sign_transaction(&STANDARD.encode(&tx), &wallet).is_err());
    }

    #[test]
    fn first_account_key_handles_legacy_and_v0() {
        // v0
        let mut v0 = vec![0x80, 1, 0, 0, 0x01];
        v0.extend_from_slice(&[0x11; 32]);
        assert_eq!(first_account_key(&v0), Some([0x11; 32]));
        // legacy (no version byte)
        let mut legacy = vec![1, 0, 0, 0x01];
        legacy.extend_from_slice(&[0x22; 32]);
        assert_eq!(first_account_key(&legacy), Some([0x22; 32]));
    }
}
