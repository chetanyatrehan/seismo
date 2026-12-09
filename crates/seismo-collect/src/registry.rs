//! Small safe wrappers for reading and writing the registry.

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE,
    REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW,
    RegDeleteKeyW, RegDeleteTreeW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// Why a registry change failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegError {
    /// The key is not there.
    NotFound,
    /// The user may not change it; it needs admin rights.
    AccessDenied,
    Other(String),
}

impl From<WIN32_ERROR> for RegError {
    fn from(e: WIN32_ERROR) -> Self {
        match e {
            ERROR_FILE_NOT_FOUND => RegError::NotFound,
            ERROR_ACCESS_DENIED => RegError::AccessDenied,
            e => RegError::Other(windows::core::Error::from(e.to_hresult()).message()),
        }
    }
}

/// A value read from the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// `REG_SZ`, or `REG_EXPAND_SZ` with `expand` set.
    Text {
        text: String,
        expand: bool,
    },
    Dword(u32),
    Binary(Vec<u8>),
    Other,
}

/// An open key that closes itself.
pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key came from RegOpenKeyExW or RegCreateKeyExW and is closed only here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    pub fn open(root: HKEY, path: &str) -> Result<Key, RegError> {
        open_with(root, path, KEY_READ)
    }

    pub fn open_for_writing(root: HKEY, path: &str) -> Result<Key, RegError> {
        open_with(root, path, KEY_READ | KEY_SET_VALUE)
    }

    /// Opens a key for writing, creating it (and its parents) if needed.
    pub fn create(root: HKEY, path: &str) -> Result<Key, RegError> {
        let path = HSTRING::from(path);
        let mut key = HKEY::default();
        // SAFETY: the path lives until the call returns; `key` is a live local that receives
        // the new handle, owned by the returned `Key`.
        let status = unsafe {
            RegCreateKeyExW(
                root,
                PCWSTR(path.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
        };
        if status.is_err() {
            return Err(status.into());
        }
        Ok(Key(key))
    }

    /// Every value of the key: names and data.
    pub fn values(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        let mut name = vec![0u16; 512];
        let mut data = vec![0u8; 4096];
        let mut index = 0u32;
        // The bound guards against a key that keeps changing while it is read.
        while index < 10_000 {
            let mut name_len = name.len() as u32;
            let mut data_len = data.len() as u32;
            let mut kind = 0u32;
            // SAFETY: `name` and `data` are live buffers whose sizes are passed in
            // `name_len` (characters) and `data_len` (bytes); the type goes to a local.
            let status = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut kind),
                    Some(data.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            if status == ERROR_MORE_DATA {
                // A long name or value: make room and read this index again.
                if name.len() < 32_768 {
                    name.resize(32_768, 0);
                }
                if data.len() < (data_len as usize).max(1 << 16) {
                    data.resize((data_len as usize).max(1 << 16), 0);
                    continue;
                }
                index += 1;
                continue;
            }
            if status.is_err() {
                break;
            }
            let n = String::from_utf16_lossy(&name[..(name_len as usize).min(name.len())]);
            let d = &data[..(data_len as usize).min(data.len())];
            out.push((n, decode(REG_VALUE_TYPE(kind), d)));
            index += 1;
        }
        out
    }

    /// The names of the key's subkeys.
    pub fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut name = vec![0u16; 512];
        for index in 0..100_000u32 {
            let mut len = name.len() as u32;
            // SAFETY: `name` is a live buffer of `len` characters.
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status.is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(
                &name[..(len as usize).min(name.len())],
            ));
        }
        out
    }

    /// One value, or `None` if it is missing.
    pub fn value(&self, name: &str) -> Option<Value> {
        self.values()
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v)
    }

    pub fn set_binary(&self, name: &str, data: &[u8]) -> Result<(), RegError> {
        self.set(name, REG_BINARY, data)
    }

    pub fn set_dword(&self, name: &str, value: u32) -> Result<(), RegError> {
        self.set(name, REG_DWORD, &value.to_le_bytes())
    }

    pub fn set_text(&self, name: &str, text: &str) -> Result<(), RegError> {
        let bytes: Vec<u8> = text
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        self.set(name, REG_SZ, &bytes)
    }

    fn set(&self, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Result<(), RegError> {
        let name = HSTRING::from(name);
        // SAFETY: the key is open for writing; the name and data live until the call returns.
        let status =
            unsafe { RegSetValueExW(self.0, PCWSTR(name.as_ptr()), None, kind, Some(data)) };
        if status.is_err() {
            return Err(status.into());
        }
        Ok(())
    }
}

fn open_with(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Result<Key, RegError> {
    let path = HSTRING::from(path);
    let mut key = HKEY::default();
    // SAFETY: the path lives until the call returns; `key` receives the handle, owned by the
    // returned `Key`.
    let status = unsafe { RegOpenKeyExW(root, PCWSTR(path.as_ptr()), None, access, &mut key) };
    if status.is_err() {
        return Err(status.into());
    }
    Ok(Key(key))
}

/// Deletes a key with everything below it. Errors are ignored: it is for clean-up.
pub fn delete_tree(root: HKEY, path: &str) {
    // An empty path would mean the root itself, all of HKEY_CURRENT_USER for example.
    if path.trim_matches('\\').trim().is_empty() {
        return;
    }
    let path = HSTRING::from(path);
    // SAFETY: the path lives until the call returns.
    let _ = unsafe { RegDeleteTreeW(root, PCWSTR(path.as_ptr())) };
    // SAFETY: as above; the key itself, now empty.
    let _ = unsafe { RegDeleteKeyW(root, PCWSTR(path.as_ptr())) };
}

/// Deletes one value. A missing value is not an error.
pub fn delete_value(root: HKEY, path: &str, name: &str) -> Result<(), RegError> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    // SAFETY: both strings live until the call returns.
    let status = unsafe { RegDeleteKeyValueW(root, PCWSTR(path.as_ptr()), PCWSTR(name.as_ptr())) };
    match status {
        s if s.is_ok() || s == ERROR_FILE_NOT_FOUND => Ok(()),
        s => Err(s.into()),
    }
}

fn decode(kind: REG_VALUE_TYPE, data: &[u8]) -> Value {
    let text = || {
        let units: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&u| u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    };
    match kind {
        REG_SZ => Value::Text {
            text: text(),
            expand: false,
        },
        REG_EXPAND_SZ => Value::Text {
            text: text(),
            expand: true,
        },
        REG_DWORD if data.len() >= 4 => {
            Value::Dword(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
        }
        REG_BINARY => Value::Binary(data.to_vec()),
        _ => Value::Other,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;

    /// A key of the test's own under HKCU, deleted with everything in it when dropped.
    pub struct TestKey(pub String);

    impl TestKey {
        pub fn new(name: &str) -> Self {
            Self(format!(
                r"Software\SeismoTest-{name}-{}",
                std::process::id()
            ))
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            delete_tree(HKEY_CURRENT_USER, &self.0);
        }
    }

    #[test]
    fn writes_and_reads_values_and_subkeys() {
        let t = TestKey::new("registry");
        let k = Key::create(HKEY_CURRENT_USER, &format!(r"{}\Child", t.0)).unwrap();
        k.set_text("Text", "héllo").unwrap();
        k.set_dword("Number", 7).unwrap();
        k.set_binary("Bytes", &[3, 0, 0, 0]).unwrap();
        let long = "x".repeat(10_000);
        k.set_text("Long", &long).unwrap();
        drop(k);
        let k = Key::open(HKEY_CURRENT_USER, &format!(r"{}\Child", t.0)).unwrap();
        assert_eq!(
            k.value("Text"),
            Some(Value::Text {
                text: "héllo".into(),
                expand: false
            })
        );
        assert_eq!(k.value("number"), Some(Value::Dword(7)));
        assert_eq!(k.value("Bytes"), Some(Value::Binary(vec![3, 0, 0, 0])));
        assert_eq!(
            k.value("Long"),
            Some(Value::Text {
                text: long,
                expand: false
            })
        );
        assert_eq!(k.values().len(), 4);
        let parent = Key::open(HKEY_CURRENT_USER, &t.0).unwrap();
        assert_eq!(parent.subkeys(), vec!["Child".to_string()]);
        delete_value(HKEY_CURRENT_USER, &format!(r"{}\Child", t.0), "Text").unwrap();
        delete_value(HKEY_CURRENT_USER, &format!(r"{}\Child", t.0), "Text").unwrap();
        assert_eq!(k.value("Text"), None);
        assert_eq!(
            Key::open(HKEY_CURRENT_USER, &format!(r"{}\Nope", t.0)).err(),
            Some(RegError::NotFound)
        );
    }
}
