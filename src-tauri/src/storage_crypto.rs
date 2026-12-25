//! Шифрование данных на диске: ChaCha20-Poly1305 со случайным 256-битным ключом.
//!
//! Windows: ключ защищён DPAPI и привязан к учётной записи пользователя.
//! Linux/macOS: ключ лежит в файле с правами 0600, то есть защищает копии файлов данных,
//! но не от того, кто уже читает домашнюю папку пользователя.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use parking_lot::Mutex;
use std::fs;
use std::path::Path;

const PREFIX: &str = "SLN1:";
const NONCE_LEN: usize = 12;
static KEY: Mutex<Option<[u8; 32]>> = Mutex::new(None);

pub fn encode_for_disk(data: &str, encrypt: bool) -> Result<String, String> {
    if !encrypt {
        return Ok(data.to_string());
    }
    seal(&load_or_create_key()?, data)
}

/// Читает открытый JSON, новый шифр и старый формат (base64 без шифрования).
pub fn decode_from_disk(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if let Some(body) = trimmed.strip_prefix(PREFIX) {
        return open(&load_or_create_key()?, body);
    }
    if trimmed.starts_with('{') {
        return Ok(raw.to_string());
    }
    let bytes = B64.decode(trimmed).map_err(|_| "Неизвестный формат файла")?;
    String::from_utf8(bytes).map_err(|_| "Неизвестный формат файла".into())
}

fn seal(key: &[u8; 32], data: &str) -> Result<String, String> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);
    let sealed = cipher
        .encrypt(&nonce, data.as_bytes())
        .map_err(|_| "Ошибка шифрования")?;
    let mut out = nonce.to_vec();
    out.extend(sealed);
    Ok(format!("{PREFIX}{}", B64.encode(out)))
}

fn open(key: &[u8; 32], body: &str) -> Result<String, String> {
    let bytes = B64.decode(body).map_err(|_| "Файл повреждён")?;
    if bytes.len() < NONCE_LEN {
        return Err("Файл повреждён".into());
    }
    let (nonce, sealed) = bytes.split_at(NONCE_LEN);
    let plain = ChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(Nonce::from_slice(nonce), sealed)
        .map_err(|_| "Не удалось расшифровать: файл изменён или ключ другой")?;
    String::from_utf8(plain).map_err(|_| "Файл повреждён".into())
}

fn load_or_create_key() -> Result<[u8; 32], String> {
    let mut cached = KEY.lock();
    if let Some(k) = *cached {
        return Ok(k);
    }
    let path = crate::app_paths::app_data_dir().join("storage.key");
    let key = if path.exists() {
        let raw = fs::read(&path).map_err(|e| format!("Ключ шифрования недоступен: {e}"))?;
        unprotect(&raw)?
            .try_into()
            .map_err(|_| "Ключ шифрования повреждён".to_string())?
    } else {
        let key: [u8; 32] = ChaCha20Poly1305::generate_key(&mut OsRng).into();
        write_key_file(&path, &protect(&key)?)?;
        key
    };
    *cached = Some(key);
    Ok(key)
}

#[cfg(unix)]
fn write_key_file(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut f| f.write_all(data).and_then(|_| f.sync_all()))
        .map_err(|e| format!("Не удалось сохранить ключ: {e}"))
}

#[cfg(not(unix))]
fn write_key_file(path: &Path, data: &[u8]) -> Result<(), String> {
    crate::app_paths::write_atomic(path, data)
}

#[cfg(not(windows))]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

#[cfg(not(windows))]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

#[cfg(windows)]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(data, true)
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(data, false)
}

#[cfg(windows)]
fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: input указывает на живой срез, output заполняет система и освобождает LocalFree.
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        };
        if ok == 0 {
            return Err(format!("Windows DPAPI: {}", std::io::Error::last_os_error()));
        }
        let out = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as _);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_hides_plaintext_and_uses_fresh_nonce() {
        let key = [7u8; 32];
        let a = seal(&key, "секрет").unwrap();
        let b = seal(&key, "секрет").unwrap();
        assert_ne!(a, b);
        let raw = B64.decode(a.strip_prefix(PREFIX).unwrap()).unwrap();
        assert!(!raw.windows("секрет".len()).any(|w| w == "секрет".as_bytes()));
        assert_eq!(open(&key, a.strip_prefix(PREFIX).unwrap()).unwrap(), "секрет");
    }

    #[test]
    fn rejects_wrong_key_and_tampering() {
        let sealed = seal(&[1u8; 32], "data").unwrap();
        let body = sealed.strip_prefix(PREFIX).unwrap();
        assert!(open(&[2u8; 32], body).is_err());
        let mut raw = B64.decode(body).unwrap();
        *raw.last_mut().unwrap() ^= 1;
        assert!(open(&[1u8; 32], &B64.encode(raw)).is_err());
    }

    #[test]
    fn reads_legacy_base64_and_plain_json() {
        assert_eq!(decode_from_disk("{\"a\":1}").unwrap(), "{\"a\":1}");
        assert_eq!(decode_from_disk(&B64.encode("{\"a\":1}")).unwrap(), "{\"a\":1}");
        assert!(decode_from_disk("не json").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let p = protect(b"key").unwrap();
        assert_ne!(p, b"key");
        assert_eq!(unprotect(&p).unwrap(), b"key");
    }
}
