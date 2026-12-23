//! Reservar y sincronizar antes de contactar a Codex. Una caída deja el
//! estado anterior o el nuevo, nunca permiso para repetir el envío.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ring::digest::{digest, SHA256};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const UNAVAILABLE: u16 = 503;
const MAX_RECORD: u64 = 16 * 1024;
#[cfg(target_os = "linux")]
const RETENTION: std::time::Duration = std::time::Duration::from_secs(86400);

pub struct Journal(PathBuf);

fn tag(data: &[u8]) -> String {
    B64.encode(digest(&SHA256, data))
}

#[cfg(target_os = "linux")]
fn private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => File::open(path.parent().unwrap())?.sync_all()?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let m = path.symlink_metadata()?;
    if !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != fs::metadata("/proc/self")?.uid() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

impl Journal {
    pub fn open(project: &str, public_key: &[u8]) -> Result<Self, u16> {
        #[cfg(target_os = "linux")]
        {
            let home = std::env::var_os("HOME").ok_or(UNAVAILABLE)?;
            Self::at(Path::new(&home), Path::new(project), public_key).map_err(|_| UNAVAILABLE)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (project, public_key);
            Err(UNAVAILABLE)
        }
    }

    #[cfg(target_os = "linux")]
    fn at(home: &Path, project: &Path, public_key: &[u8]) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        if !home.is_absolute() || !project.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let project = project.canonicalize()?;
        let m = project.metadata()?;
        let root = home.join(".agcia-remote-receipts");
        private_dir(&root)?;
        let scope = format!(
            "{}:{}:{}:{}",
            m.dev(),
            m.ino(),
            tag(project.as_os_str().as_encoded_bytes()),
            tag(public_key)
        );
        let dir = root.join(tag(scope.as_bytes()));
        private_dir(&dir)?;
        // El plazo se cuenta desde la última actualización.
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry
                    .metadata()?
                    .modified()?
                    .elapsed()
                    .is_ok_and(|age| age >= RETENTION)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(Self(dir))
    }

    fn path(&self, key: &str) -> PathBuf {
        self.0.join(tag(key.as_bytes()))
    }

    pub fn load(&self, key: &str) -> Result<Option<(String, Value)>, u16> {
        let file = match File::open(self.path(key)) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(UNAVAILABLE),
        };
        let mut entry: Value =
            serde_json::from_reader(file.take(MAX_RECORD)).map_err(|_| UNAVAILABLE)?;
        let hash = entry["hash"].as_str().ok_or(UNAVAILABLE)?.to_owned();
        if entry["receipt"]["receipt_id"] != key {
            return Err(UNAVAILABLE);
        }
        Ok(Some((hash, entry["receipt"].take())))
    }

    fn write(&self, path: &Path, hash: &str, receipt: &Value) -> io::Result<()> {
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let bytes = serde_json::to_vec(&json!({"hash":hash, "receipt":receipt}))?;
        if bytes.len() as u64 >= MAX_RECORD {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut file = options.create_new(true).write(true).open(path)?;
        file.write_all(&bytes)?;
        file.sync_all()
    }

    pub fn reserve(&self, key: &str, body_hash: &str, receipt: &Value) -> Result<(), u16> {
        self.write(&self.path(key), body_hash, receipt)
            .map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    409
                } else {
                    UNAVAILABLE
                }
            })?;
        File::open(&self.0)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| UNAVAILABLE)
    }

    pub fn update(&self, key: &str, receipt: &Value) -> Result<(), u16> {
        let (hash, _) = self.load(key)?.ok_or(UNAVAILABLE)?;
        let path = self.path(key);
        let tmp = path.with_extension("tmp");
        self.write(&tmp, &hash, receipt)
            .and_then(|_| fs::rename(tmp, path))
            .and_then(|_| File::open(&self.0)?.sync_all())
            .map_err(|_| UNAVAILABLE)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn reserve_once_reopen_isolate_and_expire() {
        let home = std::env::temp_dir().join(format!("agm-journal-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let key = "test-instruction-key";
        let initial = json!({"receipt_id":key,"status":"uncertain"});
        let journal = Journal::at(&home, &home, b"phone").unwrap();
        journal.reserve(key, "digest", &initial).unwrap();
        let reopened = Journal::at(&home, &home, b"phone").unwrap();
        assert_eq!(reopened.reserve(key, "other", &initial), Err(409));
        assert_eq!(
            reopened.load(key).unwrap(),
            Some(("digest".into(), initial))
        );
        let delivered = json!({"receipt_id":key,"status":"delivered"});
        reopened.update(key, &delivered).unwrap();
        assert_eq!(journal.load(key).unwrap().unwrap().1, delivered);
        for other in [
            Journal::at(&home, &home, b"other"),
            Journal::at(&home, &journal.0, b"phone"),
        ] {
            assert!(other.unwrap().load(key).unwrap().is_none());
        }
        let path = journal.path(key);
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        File::open(path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - RETENTION)
            .unwrap();
        assert!(Journal::at(&home, &home, b"phone")
            .unwrap()
            .load(key)
            .unwrap()
            .is_none());
        fs::remove_dir_all(home).unwrap();
    }
}
