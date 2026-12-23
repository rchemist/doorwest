//! GLM 키 보관: macOS 키체인(서비스 `io.rchemist.doorwest.glm`, 계정 = 별칭)에만 둔다.
//! Windows는 자격 증명 관리자의 일반 자격 증명(대상 `<서비스>/<별칭의 16진수>`)이다.
//! 키 값은 프록시와 한도 조회만 읽고, 웹뷰·파일·로그에는 내보내지 않는다.

pub const SERVICE: &str = "io.rchemist.doorwest.glm";

pub trait KeyStore: Send + Sync {
    /// (별칭, 키) 전부. 읽을 수 없으면 오류 — 빈 목록과 구별해야 있던 키를 버리지 않는다.
    fn load(&self) -> Result<Vec<(String, String)>, String>;
    fn put(&self, alias: &str, secret: &str) -> Result<(), String>;
    fn remove(&self, alias: &str) -> Result<(), String>;
}

#[cfg(any(target_os = "macos", windows))]
pub struct Keychain {
    pub service: String,
}

#[cfg(target_os = "macos")]
mod mac {
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
    use security_framework::passwords;

    use super::{KeyStore, Keychain};

    /// errSecItemNotFound
    const NOT_FOUND: i32 = -25300;

    fn text(e: security_framework::base::Error) -> String {
        format!("keychain error {}", e.code())
    }

    impl KeyStore for Keychain {
        fn load(&self) -> Result<Vec<(String, String)>, String> {
            let found = ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(&self.service)
                .load_attributes(true)
                .limit(Limit::All)
                .search();
            let found = match found {
                Ok(found) => found,
                Err(e) if e.code() == NOT_FOUND => return Ok(Vec::new()),
                Err(e) => return Err(text(e)),
            };
            let mut keys = Vec::new();
            for alias in found
                .iter()
                .filter_map(|r| r.simplify_dict()?.remove("acct"))
            {
                // 한 항목을 못 읽어도(접근 거부) 나머지 키는 쓴다.
                if let Ok(bytes) = passwords::get_generic_password(&self.service, &alias) {
                    if let Ok(secret) = String::from_utf8(bytes) {
                        keys.push((alias, secret));
                    }
                }
            }
            Ok(keys)
        }

        fn put(&self, alias: &str, secret: &str) -> Result<(), String> {
            passwords::set_generic_password(&self.service, alias, secret.as_bytes()).map_err(text)
        }

        fn remove(&self, alias: &str) -> Result<(), String> {
            match passwords::delete_generic_password(&self.service, alias) {
                Err(e) if e.code() != NOT_FOUND => Err(text(e)),
                _ => Ok(()),
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredEnumerateW, CredFree, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    };

    use super::{KeyStore, Keychain};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn failed() -> String {
        // SAFETY: 직전 호출의 오류 번호를 읽기만 한다.
        format!("credential manager error {}", unsafe { GetLastError() })
    }

    /// 대상 이름은 대소문자를 가리지 않으므로 별칭을 16진수로 적는다.
    fn target(service: &str, alias: &str) -> Vec<u16> {
        let hex: String = alias.bytes().map(|b| format!("{b:02x}")).collect();
        wide(&format!("{service}/{hex}"))
    }

    /// # Safety
    /// `ptr`은 null이거나 0으로 끝나는 UTF-16 글이어야 한다.
    unsafe fn text(ptr: *const u16) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let length = (0..).take_while(|&i| *ptr.add(i) != 0).count();
        String::from_utf16(std::slice::from_raw_parts(ptr, length)).ok()
    }

    impl KeyStore for Keychain {
        fn load(&self) -> Result<Vec<(String, String)>, String> {
            let filter = wide(&format!("{}/*", self.service));
            let mut count = 0;
            let mut list: *mut *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: 성공하면 `count`개의 항목을 돌려주고, 다 읽은 뒤 한 번에 해제한다.
            unsafe {
                if CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut list) == 0 {
                    return match GetLastError() {
                        ERROR_NOT_FOUND => Ok(Vec::new()),
                        _ => Err(failed()),
                    };
                }
                let mut keys = Vec::new();
                for &item in std::slice::from_raw_parts(list, count as usize) {
                    let item = &*item;
                    if item.Type != CRED_TYPE_GENERIC || item.CredentialBlob.is_null() {
                        continue;
                    }
                    let blob = std::slice::from_raw_parts(
                        item.CredentialBlob,
                        item.CredentialBlobSize as usize,
                    );
                    if let (Some(alias), Ok(secret)) =
                        (text(item.UserName), String::from_utf8(blob.to_vec()))
                    {
                        keys.push((alias, secret));
                    }
                }
                CredFree(list.cast());
                Ok(keys)
            }
        }

        fn put(&self, alias: &str, secret: &str) -> Result<(), String> {
            let mut target = target(&self.service, alias);
            let mut user = wide(alias);
            let mut blob = secret.as_bytes().to_vec();
            // SAFETY: 구조체의 포인터는 모두 이 호출 동안 살아 있는 버퍼를 가리킨다.
            unsafe {
                let mut credential: CREDENTIALW = std::mem::zeroed();
                credential.Type = CRED_TYPE_GENERIC;
                credential.TargetName = target.as_mut_ptr();
                credential.UserName = user.as_mut_ptr();
                credential.CredentialBlob = blob.as_mut_ptr();
                credential.CredentialBlobSize = blob.len() as u32;
                // 이 PC에만 둔다(다른 PC로 따라가지 않는다).
                credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
                if CredWriteW(&credential, 0) == 0 {
                    return Err(failed());
                }
            }
            Ok(())
        }

        fn remove(&self, alias: &str) -> Result<(), String> {
            let target = target(&self.service, alias);
            // SAFETY: 0으로 끝나는 대상 이름을 준다.
            unsafe {
                if CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) == 0
                    && GetLastError() != ERROR_NOT_FOUND
                {
                    return Err(failed());
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub struct MemoryKeys(pub std::sync::Mutex<std::collections::BTreeMap<String, String>>);

#[cfg(test)]
impl KeyStore for MemoryKeys {
    fn load(&self) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().clone().into_iter().collect())
    }
    fn put(&self, alias: &str, secret: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(alias.into(), secret.into());
        Ok(())
    }
    fn remove(&self, alias: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(alias);
        Ok(())
    }
}

#[cfg(all(test, any(target_os = "macos", windows)))]
mod tests {
    use super::*;

    /// 로그인 키체인(Windows: 자격 증명 관리자)에 가짜 값을 썼다 지운다. 손으로만 돌린다:
    /// `cargo test keychain_round_trip -- --ignored`
    #[test]
    #[ignore = "writes to the login keychain"]
    fn keychain_round_trip() {
        let store = Keychain {
            service: format!("{SERVICE}.test-{}", std::process::id()),
        };
        assert!(store.load().unwrap().is_empty());
        store.put("one", "fake-1").unwrap();
        store.put("둘", "fake-2").unwrap();
        let mut loaded = store.load().unwrap();
        loaded.sort();
        store.remove("one").unwrap();
        store.remove("둘").unwrap();
        store.remove("둘").unwrap();
        assert_eq!(
            loaded,
            [
                ("one".into(), "fake-1".into()),
                ("둘".into(), "fake-2".into())
            ]
        );
        assert!(store.load().unwrap().is_empty());
    }
}
