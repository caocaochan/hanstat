//! Small secrets (the Azure Speech key, DuChinese/JJWXC sessions, Dropbox and
//! LastingTales refresh tokens) never kept in plain text: stored in Windows
//! Credential Manager on Windows (with one-time migration from older DPAPI
//! files), in the login Keychain on macOS, and in the Secret Service keyring
//! (GNOME Keyring, KWallet) on Linux.
//!
//! [`Slot::load`] and [`Slot::store`] may wait for the keyring to be
//! unlocked (a password prompt on Linux and macOS): call them off the UI
//! thread.

/// Where one secret is kept on each system (each reads only its own fields).
#[allow(dead_code)]
pub struct Slot {
    /// What it is, for messages: "key", "DuChinese session".
    pub what: &'static str,
    /// Windows Credential Manager generic target name, e.g. `Yedu/LastingTales`.
    pub target: &'static str,
    /// Windows legacy DPAPI file in the app folder (migrated on first load and
    /// removed); empty for slots that never used a file.
    pub file: &'static str,
    /// Windows legacy DPAPI entropy mixed into the old file encryption.
    pub entropy: &'static [u8],
    /// macOS: the Keychain item.
    pub service: &'static str,
    pub account: &'static str,
    /// Linux: the item's `purpose` attribute and its label.
    pub purpose: &'static str,
    pub label: &'static str,
}

/// Where secrets are kept, for settings panels.
pub fn where_kept() -> &'static str {
    if cfg!(windows) {
        "in Windows Credential Manager"
    } else if cfg!(target_os = "macos") {
        "in your Keychain"
    } else {
        "in your keyring"
    }
}

impl Slot {
    /// The secret stored before, if any.
    pub fn load(&self) -> Result<Option<String>, String> {
        imp::load(self)
    }

    /// Keep `secret`, replacing the one stored; an empty one removes it.
    pub fn store(&self, secret: &str) -> Result<(), String> {
        let secret = secret.trim();
        if secret.is_empty() {
            imp::clear(self)
        } else {
            imp::store(self, secret)
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Slot;
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    /// `CRED_MAX_CREDENTIAL_BLOB_SIZE` in `wincred.h`: 2560 bytes per generic
    /// credential entry. Longer payloads (such as a large cookie jar) are split
    /// across numbered Credential Manager parts so nothing ever falls back to disk.
    const MAX_BLOB_BYTES: usize = 2560;
    const CHUNK_HEADER_PREFIX: &[u8] = b"YEDU_CRED_CHUNKS_V1:";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn part_target(base: &str, idx: usize) -> String {
        format!("{base}/part-{idx}")
    }

    fn parse_chunk_count(raw: &[u8]) -> Option<usize> {
        let rest = raw.strip_prefix(CHUNK_HEADER_PREFIX)?;
        std::str::from_utf8(rest).ok()?.parse::<usize>().ok()
    }

    fn cred_read_raw(target: &str, what: &str) -> Result<Option<Vec<u8>>, String> {
        let mut target_w = wide(target);
        let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();
        let ok = unsafe { CredReadW(target_w.as_mut_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                return Ok(None);
            }
            return Err(format!(
                "Windows Credential Manager could not read the {what}: {err}"
            ));
        }
        let bytes = unsafe {
            let cred = &*cred_ptr;
            let v = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
                    .to_vec()
            };
            CredFree(cred_ptr as *const c_void);
            v
        };
        Ok(Some(bytes))
    }

    fn cred_write_raw(target: &str, bytes: &[u8], what: &str) -> Result<(), String> {
        let mut target_w = wide(target);
        let mut user_w = wide("Yedu");
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target_w.as_mut_ptr(),
            Comment: std::ptr::null_mut(),
            LastWritten: windows_sys::Win32::Foundation::FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            CredentialBlobSize: u32::try_from(bytes.len())
                .map_err(|_| format!("The {what} is too large for Windows Credential Manager"))?,
            CredentialBlob: if bytes.is_empty() {
                std::ptr::null_mut()
            } else {
                bytes.as_ptr() as *mut u8
            },
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: user_w.as_mut_ptr(),
        };
        let ok = unsafe { CredWriteW(&cred, 0) };
        if ok == 0 {
            return Err(format!(
                "Windows Credential Manager could not save the {what}: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    fn cred_delete_raw(target: &str, what: &str) -> Result<(), String> {
        let mut target_w = wide(target);
        let ok = unsafe { CredDeleteW(target_w.as_mut_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                return Ok(());
            }
            return Err(format!(
                "Windows Credential Manager could not remove the {what}: {err}"
            ));
        }
        Ok(())
    }

    pub(super) fn read_cred(target: &str, what: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(raw) = cred_read_raw(target, what)? else {
            return Ok(None);
        };
        let Some(parts) = parse_chunk_count(&raw) else {
            return Ok(Some(raw));
        };
        let mut out = Vec::with_capacity(parts * MAX_BLOB_BYTES);
        for i in 0..parts {
            let Some(chunk) = cred_read_raw(&part_target(target, i), what)? else {
                return Err(format!(
                    "The saved {what} in Credential Manager is incomplete"
                ));
            };
            out.extend_from_slice(&chunk);
        }
        Ok(Some(out))
    }

    pub(super) fn write_cred(target: &str, bytes: &[u8], what: &str) -> Result<(), String> {
        let old_parts = cred_read_raw(target, what)
            .ok()
            .flatten()
            .and_then(|raw| parse_chunk_count(&raw))
            .unwrap_or(0);
        let new_parts = if bytes.len() <= MAX_BLOB_BYTES && !bytes.starts_with(CHUNK_HEADER_PREFIX)
        {
            cred_write_raw(target, bytes, what)?;
            0
        } else {
            let chunks: Vec<&[u8]> = bytes.chunks(MAX_BLOB_BYTES).collect();
            for (i, chunk) in chunks.iter().enumerate() {
                cred_write_raw(&part_target(target, i), chunk, what)?;
            }
            let manifest = format!(
                "{}{}",
                std::str::from_utf8(CHUNK_HEADER_PREFIX).unwrap(),
                chunks.len()
            );
            cred_write_raw(target, manifest.as_bytes(), what)?;
            chunks.len()
        };
        for i in new_parts..old_parts {
            let _ = cred_delete_raw(&part_target(target, i), what);
        }
        Ok(())
    }

    pub(super) fn delete_cred(target: &str, what: &str) -> Result<(), String> {
        let old_parts = cred_read_raw(target, what)
            .ok()
            .flatten()
            .and_then(|raw| parse_chunk_count(&raw))
            .unwrap_or(0);
        for i in 0..old_parts {
            cred_delete_raw(&part_target(target, i), what)?;
        }
        cred_delete_raw(target, what)
    }

    fn legacy_path(s: &Slot) -> Option<PathBuf> {
        (!s.file.is_empty()).then(|| crate::models::app_dir().join(s.file))
    }

    fn remove_file_if_exists(path: &Path) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    fn blob(b: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: b.len() as u32,
            pbData: b.as_ptr() as *mut u8,
        }
    }

    /// Copy DPAPI's output and free it.
    unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        unsafe { LocalFree(out.pbData as HLOCAL) };
        v
    }

    /// Legacy DPAPI seal (kept for tests).
    #[cfg(test)]
    pub fn seal(s: &Slot, plain: &[u8]) -> Result<Vec<u8>, String> {
        use windows_sys::Win32::Security::Cryptography::CryptProtectData;
        let (input, entropy) = (blob(plain), blob(s.entropy));
        let mut out = CRYPT_INTEGER_BLOB::default();
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(format!(
                "Windows can't encrypt the {}: {}",
                s.what,
                std::io::Error::last_os_error()
            ));
        }
        Ok(unsafe { take(out) })
    }

    pub fn unseal(s: &Slot, sealed: &[u8]) -> Result<Vec<u8>, String> {
        let (input, entropy) = (blob(sealed), blob(s.entropy));
        let mut out = CRYPT_INTEGER_BLOB::default();
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(format!(
                "The saved {} can't be decrypted (saved by another Windows account?): {}",
                s.what,
                std::io::Error::last_os_error()
            ));
        }
        Ok(unsafe { take(out) })
    }

    pub(super) fn load_with_legacy_path(
        s: &Slot,
        legacy: Option<&Path>,
    ) -> Result<Option<String>, String> {
        if let Some(bytes) = read_cred(s.target, s.what)? {
            if let Some(p) = legacy {
                let _ = remove_file_if_exists(p);
            }
            return String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| format!("The saved {} is damaged", s.what));
        }
        let Some(p) = legacy else {
            return Ok(None);
        };
        let data = match std::fs::read(p) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let plain = String::from_utf8(unseal(s, &data)?)
            .map_err(|_| format!("The saved {} is damaged", s.what))?;
        write_cred(s.target, plain.as_bytes(), s.what)?;
        let _ = remove_file_if_exists(p);
        Ok(Some(plain))
    }

    pub fn load(s: &Slot) -> Result<Option<String>, String> {
        let legacy = legacy_path(s);
        load_with_legacy_path(s, legacy.as_deref())
    }

    pub fn store(s: &Slot, secret: &str) -> Result<(), String> {
        write_cred(s.target, secret.as_bytes(), s.what)?;
        if let Some(p) = legacy_path(s) {
            let _ = remove_file_if_exists(&p);
        }
        Ok(())
    }

    pub fn clear(s: &Slot) -> Result<(), String> {
        delete_cred(s.target, s.what)?;
        if let Some(p) = legacy_path(s) {
            remove_file_if_exists(&p)?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Slot;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    /// errSecItemNotFound.
    const NOT_FOUND: i32 = -25300;

    pub fn load(s: &Slot) -> Result<Option<String>, String> {
        match get_generic_password(s.service, s.account) {
            Ok(b) => String::from_utf8(b)
                .map(Some)
                .map_err(|_| format!("The saved {} is damaged", s.what)),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(format!("The Keychain refused: {e}")),
        }
    }

    pub fn store(s: &Slot, secret: &str) -> Result<(), String> {
        set_generic_password(s.service, s.account, secret.as_bytes())
            .map_err(|e| format!("The Keychain refused: {e}"))
    }

    pub fn clear(s: &Slot) -> Result<(), String> {
        match delete_generic_password(s.service, s.account) {
            Err(e) if e.code() != NOT_FOUND => Err(format!("The Keychain refused: {e}")),
            _ => Ok(()),
        }
    }
}

/// The Secret Service D-Bus API (freedesktop.org), spoken directly: the
/// secret travels over the session bus in the clear ("plain" session), as
/// with most clients; it is stored encrypted by the keyring.
#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::Slot;
    use futures_util::StreamExt;
    use std::collections::HashMap;
    use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Type, Variant};

    #[derive(Debug, serde::Serialize, serde::Deserialize, Type)]
    struct Secret {
        session: OwnedObjectPath,
        parameters: Vec<u8>,
        value: Vec<u8>,
        content_type: String,
    }

    #[zbus::proxy(
        interface = "org.freedesktop.Secret.Service",
        default_service = "org.freedesktop.secrets",
        default_path = "/org/freedesktop/secrets"
    )]
    trait Service {
        fn open_session(
            &self,
            algorithm: &str,
            input: &Variant<'_>,
        ) -> zbus::Result<(OwnedVariant, OwnedObjectPath)>;
        fn search_items(
            &self,
            attributes: HashMap<&str, &str>,
        ) -> zbus::Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)>;
        fn unlock(
            &self,
            objects: &[ObjectPath<'_>],
        ) -> zbus::Result<(Vec<OwnedObjectPath>, OwnedObjectPath)>;
        fn read_alias(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
    }

    #[zbus::proxy(
        interface = "org.freedesktop.Secret.Collection",
        default_service = "org.freedesktop.secrets"
    )]
    trait Collection {
        fn create_item(
            &self,
            properties: HashMap<&str, Variant<'_>>,
            secret: &Secret,
            replace: bool,
        ) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)>;
    }

    #[zbus::proxy(
        interface = "org.freedesktop.Secret.Item",
        default_service = "org.freedesktop.secrets"
    )]
    trait Item {
        fn get_secret(&self, session: &ObjectPath<'_>) -> zbus::Result<Secret>;
        fn delete(&self) -> zbus::Result<OwnedObjectPath>;
    }

    #[zbus::proxy(
        interface = "org.freedesktop.Secret.Prompt",
        default_service = "org.freedesktop.secrets"
    )]
    trait Prompt {
        fn prompt(&self, window_id: &str) -> zbus::Result<()>;
        #[zbus(signal)]
        fn completed(&self, dismissed: bool, result: Variant<'_>) -> zbus::Result<()>;
    }

    fn attributes(s: &Slot) -> HashMap<&'static str, &'static str> {
        HashMap::from([("application", "hanstat"), ("purpose", s.purpose)])
    }

    fn err(e: zbus::Error) -> String {
        format!("The keyring (Secret Service) refused: {e}")
    }

    struct Session<'c> {
        conn: &'c Connection,
        service: ServiceProxy<'c>,
        path: OwnedObjectPath,
    }

    impl<'c> Session<'c> {
        async fn open(conn: &'c Connection, what: &str) -> Result<Session<'c>, String> {
            let none =
                |e: zbus::Error| format!("No keyring (Secret Service) to keep the {what} in: {e}");
            let service = ServiceProxy::new(conn).await.map_err(none)?;
            let (_, path) = service
                .open_session("plain", &Variant::from(""))
                .await
                .map_err(none)?;
            Ok(Session {
                conn,
                service,
                path,
            })
        }

        /// Run a prompt (unlocking the keyring) and wait for the user.
        async fn prompt(&self, prompt: OwnedObjectPath) -> Result<(), String> {
            if prompt.as_str() == "/" {
                return Ok(());
            }
            let p = PromptProxy::builder(self.conn)
                .path(prompt)
                .build()
                .await
                .map_err(err)?;
            let mut done = p.receive_completed().await.map_err(err)?;
            p.prompt("").await.map_err(err)?;
            let signal = done
                .next()
                .await
                .ok_or_else(|| "The keyring's prompt went away".to_owned())?;
            let args = signal.args().map_err(err)?;
            if args.dismissed {
                Err("The keyring stayed locked".to_owned())
            } else {
                Ok(())
            }
        }

        async fn unlock(&self, path: &OwnedObjectPath) -> Result<(), String> {
            let (_, prompt) = self.service.unlock(&[path.as_ref()]).await.map_err(err)?;
            self.prompt(prompt).await
        }

        /// The stored item, unlocked.
        async fn item(&self, s: &Slot) -> Result<Option<OwnedObjectPath>, String> {
            let (unlocked, locked) = self
                .service
                .search_items(attributes(s))
                .await
                .map_err(err)?;
            if let Some(i) = unlocked.into_iter().next() {
                return Ok(Some(i));
            }
            let Some(i) = locked.into_iter().next() else {
                return Ok(None);
            };
            self.unlock(&i).await?;
            Ok(Some(i))
        }

        async fn item_proxy(&self, path: OwnedObjectPath) -> Result<ItemProxy<'c>, String> {
            ItemProxy::builder(self.conn)
                .path(path)
                .build()
                .await
                .map_err(err)
        }
    }

    async fn connect() -> Result<Connection, String> {
        Connection::session()
            .await
            .map_err(|e| format!("No session bus for the keyring: {e}"))
    }

    pub fn load(s: &Slot) -> Result<Option<String>, String> {
        zbus::block_on(async {
            let conn = connect().await?;
            let session = Session::open(&conn, s.what).await?;
            let Some(path) = session.item(s).await? else {
                return Ok(None);
            };
            let secret = session
                .item_proxy(path)
                .await?
                .get_secret(&session.path.as_ref())
                .await
                .map_err(err)?;
            String::from_utf8(secret.value)
                .map(Some)
                .map_err(|_| format!("The saved {} is damaged", s.what))
        })
    }

    pub fn store(s: &Slot, value: &str) -> Result<(), String> {
        zbus::block_on(async {
            let conn = connect().await?;
            let session = Session::open(&conn, s.what).await?;
            let collection = session.service.read_alias("default").await.map_err(err)?;
            if collection.as_str() == "/" {
                return Err(format!(
                    "The keyring has no default collection to keep the {} in",
                    s.what
                ));
            }
            session.unlock(&collection).await?;
            let c = CollectionProxy::builder(&conn)
                .path(collection)
                .build()
                .await
                .map_err(err)?;
            let props = HashMap::from([
                ("org.freedesktop.Secret.Item.Label", Variant::from(s.label)),
                (
                    "org.freedesktop.Secret.Item.Attributes",
                    Variant::from(attributes(s)),
                ),
            ]);
            let secret = Secret {
                session: session.path.clone(),
                parameters: Vec::new(),
                value: value.as_bytes().to_vec(),
                content_type: "text/plain".to_owned(),
            };
            let (_, prompt) = c.create_item(props, &secret, true).await.map_err(err)?;
            session.prompt(prompt).await
        })
    }

    pub fn clear(s: &Slot) -> Result<(), String> {
        zbus::block_on(async {
            let conn = connect().await?;
            let session = Session::open(&conn, s.what).await?;
            if let Some(path) = session.item(s).await? {
                let prompt = session
                    .item_proxy(path)
                    .await?
                    .delete()
                    .await
                    .map_err(err)?;
                session.prompt(prompt).await?;
            }
            Ok(())
        })
    }
}

#[cfg(all(test, windows))]
mod tests {
    const SLOT: super::Slot = super::Slot {
        what: "test secret",
        target: "Yedu/TestSecret-unused",
        file: "never-written.key",
        entropy: b"hanstat test secret",
        service: "",
        account: "",
        purpose: "",
        label: "",
    };

    struct Cleanup(String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = super::imp::delete_cred(&self.0, "test secret");
        }
    }

    /// In memory only: no secret file is touched.
    #[test]
    fn dpapi_round_trip() {
        let key = "0123456789abcdef0123456789abcdef";
        let sealed = super::imp::seal(&SLOT, key.as_bytes()).unwrap();
        assert!(
            !sealed.windows(key.len()).any(|w| w == key.as_bytes()),
            "not in the clear"
        );
        assert_eq!(super::imp::unseal(&SLOT, &sealed).unwrap(), key.as_bytes());
        let mut bad = sealed.clone();
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert!(
            super::imp::unseal(&SLOT, &bad).is_err(),
            "tampering is caught"
        );
        let other = super::Slot {
            entropy: b"another program",
            ..SLOT
        };
        assert!(
            super::imp::unseal(&other, &sealed).is_err(),
            "another slot's blob is refused"
        );
    }

    #[test]
    fn credential_manager_round_trip_and_chunking() {
        let target = format!("Yedu/TestSecret-{}", std::process::id());
        let _guard = Cleanup(target.clone());
        let _ = super::imp::delete_cred(&target, "test secret");
        assert_eq!(super::imp::read_cred(&target, "test secret").unwrap(), None);

        let small = b"refresh-token-value-123";
        super::imp::write_cred(&target, small, "test secret").unwrap();
        assert_eq!(
            super::imp::read_cred(&target, "test secret")
                .unwrap()
                .as_deref(),
            Some(small.as_slice())
        );

        let large = vec![b'x'; 7000];
        super::imp::write_cred(&target, &large, "test secret").unwrap();
        assert_eq!(
            super::imp::read_cred(&target, "test secret").unwrap(),
            Some(large)
        );

        super::imp::write_cred(&target, small, "test secret").unwrap();
        assert_eq!(
            super::imp::read_cred(&target, "test secret")
                .unwrap()
                .as_deref(),
            Some(small.as_slice())
        );

        super::imp::delete_cred(&target, "test secret").unwrap();
        assert_eq!(super::imp::read_cred(&target, "test secret").unwrap(), None);
    }

    #[test]
    fn legacy_dpapi_file_migrates_to_credential_manager() {
        let target = Box::leak(format!("Yedu/TestMigrate-{}", std::process::id()).into_boxed_str());
        let _guard = Cleanup((*target).to_owned());
        let slot = super::Slot { target, ..SLOT };
        let _ = super::imp::delete_cred(target, slot.what);

        let dir = tempfile::tempdir().unwrap();
        let legacy_file = dir.path().join("legacy.key");
        let sealed = super::imp::seal(&slot, b"migrated-secret-token").unwrap();
        std::fs::write(&legacy_file, &sealed).unwrap();

        let loaded = super::imp::load_with_legacy_path(&slot, Some(&legacy_file)).unwrap();
        assert_eq!(loaded.as_deref(), Some("migrated-secret-token"));
        assert!(!legacy_file.exists(), "legacy DPAPI file should be deleted");
        assert_eq!(
            super::imp::read_cred(target, slot.what).unwrap().as_deref(),
            Some(b"migrated-secret-token".as_slice())
        );
    }
}
