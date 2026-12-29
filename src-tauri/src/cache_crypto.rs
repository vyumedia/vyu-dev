//! Encryption for thumbnails at rest.
//!
//! Thumbnails are pictures of the user's media, so the cache folder must not be
//! browsable. Files are sealed with AES-256-GCM (Windows CNG) under a random key
//! that DPAPI ties to the current Windows account. This stops someone browsing
//! or copying the folder; code running as the same signed-in user can still ask
//! Windows for the key.
use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    BCryptDecrypt, BCryptDestroyKey, BCryptEncrypt, BCryptGenRandom, BCryptGenerateSymmetricKey,
    CryptProtectData, CryptUnprotectData, BCRYPT_AES_GCM_ALG_HANDLE,
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE,
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use xxhash_rust::xxh3::xxh3_64_with_seed;

const KEY_LEN: usize = 32;
const SEED_LEN: usize = 8;
const SECRET_LEN: usize = KEY_LEN + SEED_LEN;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const MAGIC: &[u8; 4] = b"VYT1";
const HEADER_LEN: usize = MAGIC.len() + NONCE_LEN + TAG_LEN;

struct CacheSecret {
    key: [u8; KEY_LEN],
    /// Keeps cache file names from being matched against known file paths.
    name_seed: u64,
}

impl CacheSecret {
    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != SECRET_LEN {
            return None;
        }
        Some(Self {
            key: bytes[..KEY_LEN].try_into().ok()?,
            name_seed: u64::from_le_bytes(bytes[KEY_LEN..].try_into().ok()?),
        })
    }
}

static SECRET: OnceLock<CacheSecret> = OnceLock::new();

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    // The system RNG does not fail on supported Windows versions; a predictable
    // key would silently defeat the encryption, so never continue without it.
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .expect("Windows random number generator is unavailable");
    bytes
}

fn dpapi(input: &[u8], protect: bool) -> Option<Vec<u8>> {
    let data = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len()).ok()?,
        pbData: input.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(
                &data,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &data,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Some(bytes)
    }
}

fn load_or_create(key_path: &Path) -> CacheSecret {
    if let Some(secret) = fs::read(key_path)
        .ok()
        .and_then(|sealed| dpapi(&sealed, false))
        .and_then(|bytes| CacheSecret::from_bytes(&bytes))
    {
        return secret;
    }
    // Missing, damaged, or copied from another account. A new key changes every
    // cache name, so older entries become orphans that the startup sweep removes.
    let bytes = random_bytes::<SECRET_LEN>();
    let saved = dpapi(&bytes, true)
        .ok_or_else(|| "Windows could not protect the key".to_string())
        .and_then(|sealed| fs::write(key_path, sealed).map_err(|e| e.to_string()));
    if let Err(e) = saved {
        eprintln!("Thumbnail key was not saved; thumbnails will be rebuilt next launch: {e}");
    }
    CacheSecret::from_bytes(&bytes).expect("generated secret has the expected length")
}

/// Load the key before the first cache access.
pub fn init(key_path: &Path) {
    let _ = SECRET.get_or_init(|| load_or_create(key_path));
}

fn secret() -> &'static CacheSecret {
    SECRET.get_or_init(|| {
        CacheSecret::from_bytes(&random_bytes::<SECRET_LEN>())
            .expect("generated secret has the expected length")
    })
}

/// Stable cache name for a value, unguessable without this device's key.
pub fn keyed_name(value: &[u8]) -> String {
    format!("{:016x}", xxh3_64_with_seed(value, secret().name_seed))
}

struct AesKey(BCRYPT_KEY_HANDLE);

impl AesKey {
    fn new() -> Result<Self, String> {
        let mut handle = BCRYPT_KEY_HANDLE::default();
        unsafe {
            BCryptGenerateSymmetricKey(
                BCRYPT_AES_GCM_ALG_HANDLE,
                &mut handle,
                None,
                &secret().key,
                0,
            )
        }
        .ok()
        .map_err(|e| format!("Failed to prepare the cache key: {e}"))?;
        Ok(Self(handle))
    }
}

impl Drop for AesKey {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

thread_local! {
    /// Cached per-thread CNG AES-GCM key handle. Avoids calling
    /// `BCryptGenerateSymmetricKey` + `BCryptDestroyKey` on every thumbnail
    /// seal/unseal while keeping zero cross-thread lock contention.
    static THREAD_AES_KEY: RefCell<Option<AesKey>> = const { RefCell::new(None) };
}

fn with_thread_key<T>(f: impl FnOnce(BCRYPT_KEY_HANDLE) -> Result<T, String>) -> Result<T, String> {
    THREAD_AES_KEY.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_none() {
            *guard = Some(AesKey::new()?);
        }
        f(guard.as_ref().unwrap().0)
    })
}

fn cipher_info(nonce: &mut [u8], tag: &mut [u8]) -> BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
    BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
        dwInfoVersion: 1,
        pbNonce: nonce.as_mut_ptr(),
        cbNonce: nonce.len() as u32,
        pbTag: tag.as_mut_ptr(),
        cbTag: tag.len() as u32,
        ..Default::default()
    }
}

pub fn seal(plain: &[u8]) -> Result<Vec<u8>, String> {
    let mut nonce = random_bytes::<NONCE_LEN>();
    let mut tag = [0u8; TAG_LEN];
    let mut out = vec![0u8; HEADER_LEN + plain.len()];
    let info = cipher_info(&mut nonce, &mut tag);
    let mut written = 0u32;
    with_thread_key(|key| {
        unsafe {
            BCryptEncrypt(
                key,
                Some(plain),
                Some((&info as *const BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast()),
                None,
                Some(&mut out[HEADER_LEN..]),
                &mut written,
                BCRYPT_FLAGS(0),
            )
        }
        .ok()
        .map_err(|e| format!("Failed to encrypt a cache entry: {e}"))
    })?;

    out[..MAGIC.len()].copy_from_slice(MAGIC);
    out[MAGIC.len()..MAGIC.len() + NONCE_LEN].copy_from_slice(&nonce);
    out[MAGIC.len() + NONCE_LEN..HEADER_LEN].copy_from_slice(&tag);
    out.truncate(HEADER_LEN + written as usize);
    Ok(out)
}

/// `None` when the data was changed, truncated, or sealed with another key.
pub fn unseal(sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < HEADER_LEN || !sealed.starts_with(MAGIC) {
        return None;
    }
    let (header, body) = sealed.split_at(HEADER_LEN);
    let mut nonce: [u8; NONCE_LEN] = header[MAGIC.len()..MAGIC.len() + NONCE_LEN].try_into().ok()?;
    let mut tag: [u8; TAG_LEN] = header[MAGIC.len() + NONCE_LEN..].try_into().ok()?;
    let mut plain = vec![0u8; body.len()];
    let info = cipher_info(&mut nonce, &mut tag);
    let mut written = 0u32;
    with_thread_key(|key| {
        unsafe {
            BCryptDecrypt(
                key,
                Some(body),
                Some((&info as *const BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast()),
                None,
                Some(&mut plain),
                &mut written,
                BCRYPT_FLAGS(0),
            )
        }
        .ok()
        .map_err(|_| String::new())
    })
    .ok()?;
    plain.truncate(written as usize);
    Some(plain)
}

/// Seal and write through a temp file so readers never see a partial entry.
pub fn write_sealed(path: &Path, plain: &[u8]) -> Result<(), String> {
    let sealed = seal(plain)?;
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = fs::File::create(&temp)
        .and_then(|mut file| file.write_all(&sealed))
        .and_then(|()| fs::rename(&temp, path));
    if let Err(e) = result {
        let _ = fs::remove_file(&temp);
        return Err(format!("Failed to write a cache entry: {e}"));
    }
    Ok(())
}

pub enum ReadSealedOutcome {
    Ok(Vec<u8>),
    Missing,
    Corrupt,
}

pub fn read_sealed_outcome(path: &Path) -> ReadSealedOutcome {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(_) => return ReadSealedOutcome::Missing,
    };
    match unseal(&bytes) {
        Some(plain) if !plain.is_empty() => ReadSealedOutcome::Ok(plain),
        _ => ReadSealedOutcome::Corrupt,
    }
}

pub fn read_sealed(path: &Path) -> Option<Vec<u8>> {
    unseal(&fs::read(path).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_data_round_trips_and_hides_its_content() {
        let plain = b"\xff\xd8\xffC:\\Photos\\beach.jpg".to_vec();
        let sealed = seal(&plain).unwrap();
        assert!(!sealed.windows(6).any(|w| w == b"Photos"));
        assert_ne!(sealed, seal(&plain).unwrap(), "nonces must not repeat");
        assert_eq!(unseal(&sealed), Some(plain));
        assert_eq!(unseal(&seal(b"").unwrap()), Some(Vec::new()));
    }

    #[test]
    fn rejects_changed_truncated_and_plain_data() {
        let mut sealed = seal(b"thumbnail").unwrap();
        *sealed.last_mut().unwrap() ^= 1;
        assert!(unseal(&sealed).is_none());
        assert!(unseal(&sealed[..HEADER_LEN - 1]).is_none());
        assert!(unseal(&[0xff; 64]).is_none());
    }

    #[test]
    fn key_file_is_protected_reused_and_replaced_when_damaged() {
        let dir = std::env::temp_dir().join(format!("vyu-key-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("thumbnails.key");

        let first = load_or_create(&path);
        let stored = fs::read(&path).unwrap();
        assert!(!stored.windows(KEY_LEN).any(|w| w == first.key));
        assert_eq!(load_or_create(&path).key, first.key);

        fs::write(&path, b"damaged").unwrap();
        let second = load_or_create(&path);
        assert_ne!(second.key, first.key);
        assert_eq!(load_or_create(&path).key, second.key);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Run with `cargo test --release bench_unseal -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_unseal() {
        let sealed = seal(&vec![7u8; 60 * 1024]).unwrap();
        let start = std::time::Instant::now();
        for _ in 0..2000 {
            assert!(unseal(&sealed).is_some());
        }
        println!("60 KB thumbnail: {:?} each", start.elapsed() / 2000);
    }
}
