//! Ed25519 Cryptographic Signer for Proof-Carrying Headers (PCH).

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};

/// Cryptographic Signer for PCH / Evidence verification records.
pub struct PchSigner {
    signing_key: SigningKey,
}

impl PchSigner {
    /// Create a new signer from a 32-byte secret seed.
    pub fn new(secret_key_bytes: &[u8; 32]) -> Self {
        let signing_key = SigningKey::from_bytes(secret_key_bytes);
        Self { signing_key }
    }

    /// Sign an arbitrary message slice, returning the 64-byte Ed25519 signature.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing_key.sign(message).to_bytes()
    }

    /// Return the corresponding 32-byte public key.
    pub fn public_key(&self) -> [u8; 32] {
        let verifying_key: VerifyingKey = self.signing_key.verifying_key();
        verifying_key.to_bytes()
    }
}
