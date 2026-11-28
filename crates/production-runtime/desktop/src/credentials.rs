#[cfg(target_os = "macos")]
pub use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

#[cfg(windows)]
mod windows_vault {
    use anyhow::{ensure, Result};
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        io::{Read, Write},
        path::PathBuf,
    };
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{LocalFree, HLOCAL},
            Security::Cryptography::{
                CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
            },
        },
    };

    const MAX_RECORD: usize = 1024 * 1024;

    #[derive(Debug, thiserror::Error)]
    pub enum Error {
        #[error("Credential does not exist")]
        Missing,
        #[error("Windows could not access the secure credential store")]
        Storage(#[source] anyhow::Error),
    }
    impl Error {
        pub fn code(&self) -> i32 {
            match self {
                Self::Missing => -25300,
                Self::Storage(_) => -1,
            }
        }
    }

    struct Blob(CRYPT_INTEGER_BLOB);
    impl Drop for Blob {
        fn drop(&mut self) {
            if !self.0.pbData.is_null() {
                unsafe { LocalFree(Some(HLOCAL(self.0.pbData.cast()))) };
            }
        }
    }

    fn crypt(bytes: &[u8], encrypt: bool) -> Result<Blob> {
        ensure!(
            !bytes.is_empty() && bytes.len() <= MAX_RECORD,
            "Invalid credential size"
        );
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr().cast_mut(),
        };
        let mut output = Blob(CRYPT_INTEGER_BLOB::default());
        // DPAPI uses the current user's key and allocates output with LocalAlloc.
        unsafe {
            if encrypt {
                CryptProtectData(
                    &input,
                    PCWSTR::null(),
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output.0,
                )?;
            } else {
                CryptUnprotectData(
                    &input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output.0,
                )?;
            }
        }
        ensure!(
            !output.0.pbData.is_null() && (1..=MAX_RECORD).contains(&(output.0.cbData as usize)),
            "Invalid DPAPI result"
        );
        Ok(output)
    }

    fn path(service: &str, account: &str) -> PathBuf {
        let id = Sha256::new()
            .chain_update(service.as_bytes())
            .chain_update([0])
            .chain_update(account.as_bytes())
            .finalize();
        crate::workspace_root()
            .join(".credentials")
            .join(format!("{id:x}.dpapi"))
    }

    pub fn get_generic_password(service: &str, account: &str) -> Result<Vec<u8>, Error> {
        load_file(&path(service, account))
    }

    pub(crate) fn load_file(path: &std::path::Path) -> Result<Vec<u8>, Error> {
        let file = fs::File::open(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::Missing
            } else {
                Error::Storage(e.into())
            }
        })?;
        let mut bytes = Vec::new();
        file.take(MAX_RECORD as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| Error::Storage(e.into()))?;
        let clear = crypt(&bytes, false).map_err(Error::Storage)?;
        Ok(unsafe { std::slice::from_raw_parts(clear.0.pbData, clear.0.cbData as usize) }.to_vec())
    }

    pub fn set_generic_password(service: &str, account: &str, value: &[u8]) -> Result<(), Error> {
        save_file(&path(service, account), value)
    }

    pub(crate) fn save_file(path: &std::path::Path, value: &[u8]) -> Result<(), Error> {
        (|| -> Result<()> {
            let encrypted = crypt(value, true)?;
            let parent = path.parent().unwrap();
            fs::create_dir_all(parent)?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            let bytes = unsafe {
                std::slice::from_raw_parts(encrypted.0.pbData, encrypted.0.cbData as usize)
            };
            file.write_all(bytes)?;
            file.as_file().sync_all()?;
            file.persist(path)?;
            Ok(())
        })()
        .map_err(Error::Storage)
    }

    #[cfg(test)]
    #[test]
    fn dpapi_round_trips_full_size_oauth_records() {
        let bytes = b"synthetic OAuth data".repeat(4096);
        let encrypted = crypt(&bytes, true).unwrap();
        let protected =
            unsafe { std::slice::from_raw_parts(encrypted.0.pbData, encrypted.0.cbData as usize) };
        assert!(!protected
            .windows(b"synthetic OAuth data".len())
            .any(|part| part == b"synthetic OAuth data"));
        let clear = crypt(protected, false).unwrap();
        let recovered =
            unsafe { std::slice::from_raw_parts(clear.0.pbData, clear.0.cbData as usize) };
        assert_eq!(bytes, recovered);
    }

    pub fn delete_generic_password(service: &str, account: &str) -> Result<(), Error> {
        fs::remove_file(path(service, account)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::Missing
            } else {
                Error::Storage(e.into())
            }
        })
    }
}

#[cfg(windows)]
pub use windows_vault::{delete_generic_password, get_generic_password, set_generic_password};
#[cfg(windows)]
pub(crate) use windows_vault::{load_file, save_file};

#[cfg(target_os="linux")]
mod linux_vault {
    use base64::{engine::general_purpose::STANDARD,Engine};
    use std::{io::Write,process::{Command,Stdio}};
    #[derive(Debug,thiserror::Error)]
    pub enum Error {
        #[error("Credential is missing")] Missing,
        #[error("Linux Secret Service failed")] Storage,
    }
    impl Error {pub fn code(&self)->i32 {match self {Self::Missing=>-25300,Self::Storage=>-1}}}
    pub fn get_generic_password(service:&str,account:&str)->Result<Vec<u8>,Error>{
        let out=Command::new("secret-tool").args(["lookup","service",service,"account",account]).output().map_err(|_|Error::Storage)?;
        if !out.status.success(){return Err(if out.stderr.is_empty(){Error::Missing}else{Error::Storage});}
        STANDARD.decode(out.stdout.trim_ascii_end()).map_err(|_|Error::Storage)
    }
    pub fn set_generic_password(service:&str,account:&str,value:&[u8])->Result<(),Error>{
        let mut child=Command::new("secret-tool").args(["store","--label=Producer Studio","service",service,"account",account]).stdin(Stdio::piped()).spawn().map_err(|_|Error::Storage)?;
        let sent=child.stdin.take().ok_or(Error::Storage)?.write_all(STANDARD.encode(value).as_bytes());
        let status=child.wait().map_err(|_|Error::Storage)?;
        if sent.is_ok() && status.success(){Ok(())}else{Err(Error::Storage)}
    }
    pub fn delete_generic_password(service:&str,account:&str)->Result<(),Error>{
        if Command::new("secret-tool").args(["clear","service",service,"account",account]).status().map_err(|_|Error::Storage)?.success(){Ok(())}else{Err(Error::Storage)}
    }
}
#[cfg(target_os="linux")]
pub use linux_vault::{get_generic_password,set_generic_password,delete_generic_password};
