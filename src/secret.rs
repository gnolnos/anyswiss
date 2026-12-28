//! Bot keys are locked to this Windows account before they are written to disk.
//! On other systems the settings file is readable by its owner only.

use base64::{Engine, engine::general_purpose::STANDARD};

const LOCKED: &str = "dpapi:";

#[cfg(windows)]
fn dpapi(data: &[u8], lock: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: `input` points at `data` for the whole call; on success Windows fills `out` with a
    // buffer of `cbData` bytes that we copy and then free.
    unsafe {
        let ok = if lock {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Some(bytes)
    }
}

#[cfg(not(windows))]
fn dpapi(_: &[u8], _: bool) -> Option<Vec<u8>> {
    None
}

pub fn lock(plain: &str) -> Option<String> {
    if plain.is_empty() {
        return Some(String::new());
    }
    if cfg!(windows) {
        return dpapi(plain.as_bytes(), true).map(|b| format!("{LOCKED}{}", STANDARD.encode(b)));
    }
    Some(plain.to_owned())
}

pub fn unlock(stored: &str) -> String {
    match stored.strip_prefix(LOCKED) {
        Some(b64) => STANDARD
            .decode(b64)
            .ok()
            .and_then(|b| dpapi(&b, false))
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default(),
        None => stored.to_owned(),
    }
}

pub mod field {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &str, s: S) -> Result<S::Ok, S::Error> {
        let locked = super::lock(v).ok_or_else(|| serde::ser::Error::custom("could not lock a key"))?;
        s.serialize_str(&locked)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        Ok(super::unlock(&String::deserialize(d)?))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn round_trip() {
        let locked = super::lock("123:abc").unwrap();
        if cfg!(windows) {
            assert!(!locked.contains("123:abc"));
        }
        assert_eq!(super::unlock(&locked), "123:abc");
        assert_eq!(super::unlock(&super::lock("").unwrap()), "");
    }
}
