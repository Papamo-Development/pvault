//! Hosted vault envelope: magic, big-endian revision, GCM nonce, ciphertext and tag.
pub const MAGIC: &[u8; 8] = b"PVBACK01";
pub const HEADER_LEN: usize = 16;
pub const NONCE_LEN: usize = 12;
pub const LIMIT: usize = 32 * 1024 * 1024;
pub fn revision(bytes: &[u8]) -> Option<i64> {
    if !(HEADER_LEN + NONCE_LEN + 16..=LIMIT).contains(&bytes.len()) || !bytes.starts_with(MAGIC) {
        return None;
    }
    let value = i64::from_be_bytes(bytes[8..HEADER_LEN].try_into().ok()?);
    (value > 0).then_some(value)
}
