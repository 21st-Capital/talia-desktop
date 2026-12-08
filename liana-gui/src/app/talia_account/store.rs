//! Where the 21st Capital session is kept (decided 2026-11-30): the operating
//! system's own secure store, never a plain file. macOS: the login Keychain,
//! as a generic password. Windows: the Credential Manager, as a generic
//! credential. Elsewhere the session lives in memory for this run only, so
//! the client signs in again after a restart.

use super::client::{SessionStore, StoreError};

/// The Keychain service and the Credential Manager target: the app's bundle
/// identifier and what the item is.
pub const SERVICE: &str = "com.twentyfirstcapital.taliadesktop.account";
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
const ACCOUNT: &str = "session";

/// The store of this computer.
pub fn platform() -> Box<dyn SessionStore> {
    Box::new(Platform { service: SERVICE })
}

struct Platform {
    /// The memory store of other systems has one session, no name.
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
    service: &'static str,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    /// errSecItemNotFound: there is no such item.
    const NOT_FOUND: i32 = -25300;

    impl SessionStore for Platform {
        fn read(&self) -> Result<Option<String>, StoreError> {
            match get_generic_password(self.service, ACCOUNT) {
                Ok(bytes) => String::from_utf8(bytes)
                    .map(Some)
                    .map_err(|_| StoreError("not text".into())),
                Err(e) if e.code() == NOT_FOUND => Ok(None),
                Err(e) => Err(StoreError(e.to_string())),
            }
        }

        fn write(&self, value: &str) -> Result<(), StoreError> {
            set_generic_password(self.service, ACCOUNT, value.as_bytes())
                .map_err(|e| StoreError(e.to_string()))
        }

        fn delete(&self) -> Result<(), StoreError> {
            match delete_generic_password(self.service, ACCOUNT) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == NOT_FOUND => Ok(()),
                Err(e) => Err(StoreError(e.to_string())),
            }
        }
    }
}

/// Talia: a credential's blob as bytes (decided 2026-12-01). An empty
/// credential may have no blob at all, a null pointer, which
/// `slice::from_raw_parts` must never be given.
///
/// # Safety
///
/// When `len` is not 0 and `ptr` is not null, `ptr` points to `len`
/// readable bytes.
#[cfg(any(windows, test))]
unsafe fn blob_bytes(ptr: *const u8, len: usize) -> Vec<u8> {
    if len == 0 || ptr.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller's promise above.
    std::slice::from_raw_parts(ptr, len).to_vec()
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{GetLastError, ERROR_NOT_FOUND},
        Security::Credentials::{
            CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
            CRED_TYPE_GENERIC,
        },
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn target(service: &str) -> Vec<u16> {
        wide(&format!("{service}/{ACCOUNT}"))
    }

    impl SessionStore for Platform {
        fn read(&self) -> Result<Option<String>, StoreError> {
            let target = target(self.service);
            let mut found: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: the target is a NUL-terminated UTF-16 string that
            // outlives the call; `found` is freed with CredFree below.
            let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) };
            if ok == 0 {
                let code = unsafe { GetLastError() };
                if code == ERROR_NOT_FOUND {
                    return Ok(None);
                }
                return Err(StoreError(format!("CredReadW failed ({code})")));
            }
            // SAFETY: CredReadW succeeded, so `found` points to a credential
            // whose blob, when it has one, holds CredentialBlobSize bytes.
            let bytes = unsafe {
                let cred = &*found;
                blob_bytes(cred.CredentialBlob, cred.CredentialBlobSize as usize)
            };
            unsafe { CredFree(found as *const core::ffi::c_void) };
            String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| StoreError("not text".into()))
        }

        fn write(&self, value: &str) -> Result<(), StoreError> {
            let mut target = target(self.service);
            let mut user = wide(ACCOUNT);
            let mut blob = value.as_bytes().to_vec();
            let cred = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                UserName: user.as_mut_ptr(),
                ..Default::default()
            };
            // SAFETY: every pointer in `cred` points into a buffer that lives
            // until the call returns.
            let ok = unsafe { CredWriteW(&cred, 0) };
            if ok == 0 {
                let code = unsafe { GetLastError() };
                return Err(StoreError(format!("CredWriteW failed ({code})")));
            }
            Ok(())
        }

        fn delete(&self) -> Result<(), StoreError> {
            let target = target(self.service);
            // SAFETY: a NUL-terminated UTF-16 string that outlives the call.
            let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
            if ok == 0 {
                let code = unsafe { GetLastError() };
                if code != ERROR_NOT_FOUND {
                    return Err(StoreError(format!("CredDeleteW failed ({code})")));
                }
            }
            Ok(())
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    //! No secure store this app can rely on here: the session stays in
    //! memory for this run, and never reaches a file.
    use super::*;
    use std::sync::Mutex;

    static SESSION: Mutex<Option<String>> = Mutex::new(None);

    impl SessionStore for Platform {
        fn read(&self) -> Result<Option<String>, StoreError> {
            Ok(SESSION
                .lock()
                .map_err(|_| StoreError("poisoned".into()))?
                .clone())
        }

        fn write(&self, value: &str) -> Result<(), StoreError> {
            *SESSION.lock().map_err(|_| StoreError("poisoned".into()))? = Some(value.into());
            Ok(())
        }

        fn delete(&self) -> Result<(), StoreError> {
            *SESSION.lock().map_err(|_| StoreError("poisoned".into()))? = None;
            Ok(())
        }
    }
}

#[cfg(test)]
mod blob_tests {
    use super::blob_bytes;

    #[test]
    fn an_empty_credential_reads_as_nothing() {
        // SAFETY: a null pointer and a length of 0 are never read.
        assert!(unsafe { blob_bytes(std::ptr::null(), 0) }.is_empty());
        // A size with no blob: nothing, never a read through null.
        assert!(unsafe { blob_bytes(std::ptr::null(), 8) }.is_empty());
        let bytes = b"{\"made\":\"up\"}";
        // SAFETY: `bytes` holds `bytes.len()` bytes.
        assert_eq!(unsafe { blob_bytes(bytes.as_ptr(), bytes.len()) }, bytes);
        // SAFETY: a length of 0 is never read.
        assert!(unsafe { blob_bytes(bytes.as_ptr(), 0) }.is_empty());
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// Writes, reads and deletes a made-up session in this Mac's login
    /// Keychain under a test service of its own. Run by hand:
    /// `cargo test -p liana-gui --lib keychain -- --ignored`.
    #[test]
    #[ignore]
    fn keychain_round_trip() {
        let store = Platform {
            service: "com.twentyfirstcapital.taliadesktop.account.test",
        };
        store.delete().unwrap();
        assert_eq!(store.read().unwrap(), None);
        store.write("{\"made\":\"up\"}").unwrap();
        assert_eq!(store.read().unwrap().as_deref(), Some("{\"made\":\"up\"}"));
        store.write("{\"made\":\"up again\"}").unwrap();
        assert_eq!(
            store.read().unwrap().as_deref(),
            Some("{\"made\":\"up again\"}")
        );
        store.delete().unwrap();
        assert_eq!(store.read().unwrap(), None);
    }
}
