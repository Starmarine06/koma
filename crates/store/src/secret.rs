//! The tracker sign-in token, kept out of plain text on disk. On Windows the token is protected with DPAPI,
//! which only the signed-in Windows user can decrypt. On Linux it goes into the desktop keyring (Secret
//! Service); where there is none, it is stored in the same encoded form but is not encrypted.
use crate::{Result, Store};

/// Marks a stored token as the protected form. A value without it is a plaintext token from an older version.
const PREFIX: &str = "v1:";
const KEY: &str = "token";
/// The stored value when the token itself lives in the desktop keyring.
const IN_KEYRING: &str = "keyring";

/// Tests never touch the real keyring.
#[cfg(all(target_os = "linux", not(test)))]
mod ring {
    fn run<T: Send + 'static>(account: &str, f: impl FnOnce(keyring::Entry) -> keyring::Result<T> + Send + 'static) -> Option<T> {
        let account = account.to_owned();
        // on its own thread: the D-Bus client blocks, which an async runtime thread must not do
        std::thread::spawn(move || keyring::Entry::new("app.koma", &account).and_then(f).ok()).join().ok().flatten()
    }
    pub fn set(account: &str, token: &str) -> bool {
        let t = token.to_owned();
        run(account, move |e| e.set_password(&t)).is_some()
    }
    pub fn get(account: &str) -> Option<String> {
        run(account, |e| e.get_password())
    }
    pub fn delete(account: &str) {
        run(account, |e| e.delete_credential());
    }
}

#[cfg(not(all(target_os = "linux", not(test))))]
mod ring {
    pub fn set(_account: &str, _token: &str) -> bool {
        false
    }
    pub fn get(_account: &str) -> Option<String> {
        None
    }
    pub fn delete(_account: &str) {}
}

#[cfg(windows)]
fn seal(plain: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData};
    let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: `input` points at `plain`, which lives for the call; on success `out` owns a buffer freed below.
    let ok = unsafe {
        CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
    };
    if ok == 0 || out.pbData.is_null() {
        return None;
    }
    // SAFETY: the buffer is `out.cbData` bytes long and was allocated by DPAPI.
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { LocalFree(out.pbData as _) };
    Some(bytes)
}

#[cfg(windows)]
fn unseal(sealed: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData};
    let input = CRYPT_INTEGER_BLOB { cbData: sealed.len() as u32, pbData: sealed.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: as in `seal`.
    let ok = unsafe {
        CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
    };
    if ok == 0 || out.pbData.is_null() {
        return None;
    }
    // SAFETY: as in `seal`.
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { LocalFree(out.pbData as _) };
    Some(bytes)
}

#[cfg(not(windows))]
fn seal(plain: &[u8]) -> Option<Vec<u8>> {
    Some(plain.to_vec())
}

#[cfg(not(windows))]
fn unseal(sealed: &[u8]) -> Option<Vec<u8>> {
    Some(sealed.to_vec())
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// The stored form of a token.
pub fn encode(token: &str) -> Option<String> {
    seal(token.as_bytes()).map(|b| format!("{PREFIX}{}", to_hex(&b)))
}

/// The token behind a stored value, or `None` when it can't be read (for example, it was protected by another Windows user).
pub fn decode(stored: &str) -> Option<String> {
    let body = stored.strip_prefix(PREFIX)?;
    String::from_utf8(unseal(&from_hex(body)?)?).ok()
}

impl Store {
    /// The saved sign-in token. A plaintext token from an earlier version is protected in place on first read,
    /// and still returned, so an upgrade never signs anyone out.
    pub fn load_token(&self) -> Option<String> {
        let raw = self.get(KEY).ok().flatten()?;
        if raw == IN_KEYRING {
            return ring::get(&self.account);
        }
        let token = if raw.starts_with(PREFIX) { decode(&raw)? } else { raw.clone() };
        if ring::set(&self.account, &token) {
            let _ = self.set(KEY, IN_KEYRING);
        } else if !raw.starts_with(PREFIX)
            && let Some(sealed) = encode(&token)
        {
            let _ = self.set(KEY, &sealed);
        }
        Some(token)
    }

    /// Saves the token in protected form, or removes it when `token` is `None`.
    pub fn save_token(&self, token: Option<&str>) -> Result<()> {
        match token {
            Some(t) if ring::set(&self.account, t) => self.set(KEY, IN_KEYRING),
            Some(t) => match encode(t) {
                Some(sealed) => self.set(KEY, &sealed),
                None => Err(rusqlite::Error::InvalidQuery),
            },
            None => {
                ring::delete(&self.account);
                self.remove(KEY)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plaintext_token_is_kept_and_then_protected() {
        let s = Store::in_memory().unwrap();
        s.set(KEY, "plain-token").unwrap();
        assert_eq!(s.load_token().as_deref(), Some("plain-token"));
        let stored = s.get(KEY).unwrap().unwrap();
        assert!(stored.starts_with(PREFIX), "stored as {stored}");
        assert!(!stored.contains("plain-token"));
        assert_eq!(s.load_token().as_deref(), Some("plain-token"));
    }

    #[test]
    fn save_and_remove_round_trip() {
        let s = Store::in_memory().unwrap();
        s.save_token(Some("abc.def")).unwrap();
        assert_eq!(s.load_token().as_deref(), Some("abc.def"));
        s.save_token(None).unwrap();
        assert_eq!(s.load_token(), None);
    }

    #[test]
    fn an_unreadable_protected_value_is_none_not_a_panic() {
        assert_eq!(decode("v1:zz"), None);
        assert_eq!(decode("not-protected"), None);
        let s = Store::in_memory().unwrap();
        s.set(KEY, "v1:nothex").unwrap();
        assert_eq!(s.load_token(), None);
    }
}
