//! 115 `m115` request/response obfuscation.
//!
//! Translated from the public protocol implementation used by OpenList's
//! `115driver` dependency (`pkg/crypto/m115`): a 1024-bit public RSA
//! exponentiation, three XOR passes and standard Base64. This is protocol
//! interoperability code, not a confidentiality mechanism.

use crate::error::{StorageError, StorageResult};
use aes_gcm::aead::rand_core::RngCore;
use aes_gcm::aead::OsRng;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use num_bigint::BigUint;
use std::sync::OnceLock;

const RSA_HEX: &str = concat!(
    "8686980c0f5a24c4b9d43020cd2c22703ff3f450756529058b1cf88f09b86021",
    "36477198a6e2683149659bd122c33592fdb5ad47944ad1ea4d36c6b172aad633",
    "8c3bb6ac6227502d010993ac967d1aef00f0c8e038de2e4d3bc2ec368af2e9f1",
    "0a6f1eda4f7262f136420c07c331b871bf139f74f3010e3c4fe57df3afb71683"
);
const RSA_BLOCK: usize = 128;
const RSA_INPUT: usize = RSA_BLOCK - 11;
const RSA_EXPONENT: u32 = 0x10001;

const XOR_KEY_SEED: [u8; 144] = [
    0xf0, 0xe5, 0x69, 0xae, 0xbf, 0xdc, 0xbf, 0x8a, 0x1a, 0x45, 0xe8, 0xbe, 0x7d, 0xa6, 0x73, 0xb8,
    0xde, 0x8f, 0xe7, 0xc4, 0x45, 0xda, 0x86, 0xc4, 0x9b, 0x64, 0x8b, 0x14, 0x6a, 0xb4, 0xf1, 0xaa,
    0x38, 0x01, 0x35, 0x9e, 0x26, 0x69, 0x2c, 0x86, 0x00, 0x6b, 0x4f, 0xa5, 0x36, 0x34, 0x62, 0xa6,
    0x2a, 0x96, 0x68, 0x18, 0xf2, 0x4a, 0xfd, 0xbd, 0x6b, 0x97, 0x8f, 0x4d, 0x8f, 0x89, 0x13, 0xb7,
    0x6c, 0x8e, 0x93, 0xed, 0x0e, 0x0d, 0x48, 0x3e, 0xd7, 0x2f, 0x88, 0xd8, 0xfe, 0xfe, 0x7e, 0x86,
    0x50, 0x95, 0x4f, 0xd1, 0xeb, 0x83, 0x26, 0x34, 0xdb, 0x66, 0x7b, 0x9c, 0x7e, 0x9d, 0x7a, 0x81,
    0x32, 0xea, 0xb6, 0x33, 0xde, 0x3a, 0xa9, 0x59, 0x34, 0x66, 0x3b, 0xaa, 0xba, 0x81, 0x60, 0x48,
    0xb9, 0xd5, 0x81, 0x9c, 0xf8, 0x6c, 0x84, 0x77, 0xff, 0x54, 0x78, 0x26, 0x5f, 0xbe, 0xe8, 0x1e,
    0x36, 0x9f, 0x34, 0x80, 0x5c, 0x45, 0x2c, 0x9b, 0x76, 0xd5, 0x1b, 0x8f, 0xcc, 0xc3, 0xb8, 0xf5,
];

const XOR_CLIENT_KEY: [u8; 12] = [
    0x78, 0x06, 0xad, 0x4c, 0x33, 0x86, 0x5d, 0x18, 0x4c, 0x01, 0x3f, 0x46,
];

fn modulus() -> &'static BigUint {
    static MODULUS: OnceLock<BigUint> = OnceLock::new();
    MODULUS.get_or_init(|| {
        BigUint::parse_bytes(RSA_HEX.as_bytes(), 16).expect("static m115 modulus is valid hex")
    })
}

fn derive_xor_key(seed: &[u8], size: usize) -> Vec<u8> {
    let mut key = vec![0u8; size];
    for (i, slot) in key.iter_mut().enumerate() {
        let mut value = seed[i].wrapping_add(XOR_KEY_SEED[size * i]);
        value ^= XOR_KEY_SEED[size * (size - i - 1)];
        *slot = value;
    }
    key
}

fn xor_transform(data: &mut [u8], key: &[u8]) {
    let remainder = data.len() % 4;
    for i in 0..remainder {
        data[i] ^= key[i % key.len()];
    }
    for i in remainder..data.len() {
        data[i] ^= key[(i - remainder) % key.len()];
    }
}

fn rsa_public_block(block: &[u8]) -> Vec<u8> {
    let value = BigUint::from_bytes_be(block);
    let powered = value.modpow(&BigUint::from(RSA_EXPONENT), modulus());
    let bytes = powered.to_bytes_be();
    if bytes.len() >= RSA_BLOCK {
        return bytes;
    }
    let mut padded = vec![0u8; RSA_BLOCK - bytes.len()];
    padded.extend_from_slice(&bytes);
    padded
}

fn rsa_encrypt(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((input.len().div_ceil(RSA_INPUT).max(1)) * RSA_BLOCK);
    let mut random = [0u8; RSA_BLOCK - 3];
    for chunk in input.chunks(RSA_INPUT) {
        let padding = RSA_BLOCK - 3 - chunk.len();
        OsRng.fill_bytes(&mut random[..padding]);
        let mut block = vec![0u8; RSA_BLOCK];
        block[0] = 0;
        block[1] = 2;
        for (slot, byte) in block[2..2 + padding]
            .iter_mut()
            .zip(random[..padding].iter())
        {
            *slot = (byte % 0xff) + 1;
        }
        block[2 + padding] = 0;
        block[3 + padding..].copy_from_slice(chunk);
        out.extend_from_slice(&rsa_public_block(&block));
    }
    out
}

fn rsa_decode(input: &[u8]) -> StorageResult<Vec<u8>> {
    if !input.len().is_multiple_of(RSA_BLOCK) {
        return Err(StorageError::protocol(
            "pan115_m115_ciphertext_invalid",
            "115 encrypted payload did not contain complete RSA blocks",
        ));
    }
    let mut out = Vec::new();
    for chunk in input.as_chunks::<RSA_BLOCK>().0 {
        let block = rsa_public_block(chunk);
        let Some(separator) = (1..block.len()).find(|&index| block[index] == 0) else {
            return Err(StorageError::protocol(
                "pan115_m115_padding_invalid",
                "115 encrypted payload did not have a valid separator",
            ));
        };
        out.extend_from_slice(&block[separator + 1..]);
    }
    Ok(out)
}

/// Random 16-byte per-request key.
pub(crate) fn generate_key() -> [u8; 16] {
    let mut key = [0u8; 16];
    OsRng.fill_bytes(&mut key);
    key
}

/// Encode a request body exactly as the current 115 `downurl` endpoint expects.
pub(crate) fn encode(input: &[u8], key: &[u8; 16]) -> String {
    let mut body = Vec::with_capacity(16 + input.len());
    body.extend_from_slice(key);
    body.extend_from_slice(input);
    let stepped = derive_xor_key(key, 4);
    xor_transform(&mut body[16..], &stepped);
    body[16..].reverse();
    xor_transform(&mut body[16..], &XOR_CLIENT_KEY);
    STANDARD.encode(rsa_encrypt(&body))
}

/// Decode a response body. The caller must use the same per-request key.
pub(crate) fn decode(input: &str, key: &[u8; 16]) -> StorageResult<Vec<u8>> {
    let raw = STANDARD.decode(input.trim()).map_err(|_| {
        StorageError::protocol(
            "pan115_m115_base64_invalid",
            "115 encrypted payload was not valid Base64",
        )
    })?;
    let decoded = rsa_decode(&raw)?;
    if decoded.len() < 16 {
        return Err(StorageError::protocol(
            "pan115_m115_payload_short",
            "115 encrypted payload was shorter than its response key",
        ));
    }
    let response_key = &decoded[..16];
    let mut output = decoded[16..].to_vec();
    let response_step = derive_xor_key(response_key, 12);
    xor_transform(&mut output, &response_step);
    output.reverse();
    let request_step = derive_xor_key(key, 4);
    xor_transform(&mut output, &request_step);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modulus_matches_the_reference_key_size() {
        assert_eq!(modulus().bits(), 1024);
        assert_eq!(RSA_BLOCK, 128);
    }

    #[test]
    fn m115_encoder_handles_single_and_multi_block_payloads() {
        for length in [1usize, 15, 16, 117, 150, 500, 1000] {
            let input: Vec<u8> = (0..length).map(|i| (i * 37 + 11) as u8).collect();
            let key = generate_key();
            let encoded = encode(&input, &key);
            assert!(!encoded.contains("pickcode"));
            let raw = STANDARD.decode(encoded.as_bytes()).unwrap();
            assert_eq!(
                raw.len() % RSA_BLOCK,
                0,
                "complete RSA blocks for {length} bytes"
            );
            assert!(raw.len() >= RSA_BLOCK);
        }
    }

    #[test]
    fn m115_decoder_validates_base64_blocks_and_rsa_fixed_points() {
        // 0 and 1 are fixed points of RSA with the public exponent, so they
        // exercise block decoding/unpadding without access to 115's private
        // key. Real server-response interoperability remains a live-only check.
        let key = [3u8; 16];
        let zeros = STANDARD.encode([0u8; RSA_BLOCK]);
        let decoded = decode(&zeros, &key).unwrap();
        assert_eq!(decoded.len(), 110);
        assert_eq!(decoded, decode(&zeros, &key).unwrap());

        let mut one = [0u8; RSA_BLOCK];
        one[RSA_BLOCK - 1] = 1;
        let decoded = decode(&STANDARD.encode(one), &key).unwrap();
        assert_eq!(decoded.len(), 110);
        assert!(decode("not base64 !!!", &key).is_err());
        let short = STANDARD.encode([0u8; RSA_BLOCK - 1]);
        assert_eq!(
            decode(&short, &key).unwrap_err().code(),
            "pan115_m115_ciphertext_invalid"
        );
    }
}
