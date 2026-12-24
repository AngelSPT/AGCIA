//! Almacén privado independiente de /v1; un vínculo por usuario WSL.
use agm_proto::remote::Permissions;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ring::{
    rand::{self, SystemRandom},
    signature::{
        EcdsaKeyPair, KeyPair, UnparsedPublicKey, ECDSA_P256_SHA256_ASN1,
        ECDSA_P256_SHA256_ASN1_SIGNING,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{ErrorKind, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
};
const DIR: &str = ".agcia-workspace";
const PHONE: &str = "phone.json";
const MAX_BYTES: u64 = 8192;
const IO: u16 = 503;
pub(super) fn random_id() -> Result<String, u16> {
    Ok(B64.encode(
        rand::generate::<[u8; 32]>(&SystemRandom::new())
            .map_err(|_| IO)?
            .expose(),
    ))
}
fn home() -> Result<PathBuf, u16> {
    std::env::var_os("HOME").map(PathBuf::from).ok_or(IO)
}
struct Directory(File);

impl Directory {
    fn lock(home: &Path) -> Result<Self, u16> {
        if !home.is_absolute() || home.canonicalize().map_err(|_| IO)? != home {
            return Err(IO);
        }
        let root = home.join(DIR);
        match fs::DirBuilder::new().mode(0o700).create(&root) {
            Ok(()) => File::open(home)
                .and_then(|dir| dir.sync_all())
                .map_err(|_| IO)?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(_) => return Err(IO),
        }
        let m = root.symlink_metadata().map_err(|_| IO)?;
        let uid = fs::metadata("/proc/self").map_err(|_| IO)?.uid();
        if !m.is_dir() || m.uid() != uid || m.mode() & 0o7777 != 0o700 {
            return Err(IO);
        }
        let file = File::open(root).map_err(|_| IO)?;
        let opened = file.metadata().map_err(|_| IO)?;
        if m.dev() != opened.dev() || m.ino() != opened.ino() {
            return Err(IO);
        }
        file.try_lock().map_err(|err| match err {
            TryLockError::WouldBlock => 409u16,
            TryLockError::Error(_) => IO,
        })?;
        Ok(Self(file))
    }

    // Usar siempre el directorio validado y bloqueado aunque cambie el nombre.
    fn path(&self, name: &str) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.0.as_raw_fd())).join(name)
    }

    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, u16> {
        let path = self.path(name);
        let m = match path.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(IO),
        };
        if !m.is_file()
            || m.nlink() != 1
            || m.len() > MAX_BYTES
            || m.mode() & 0o7777 != 0o600
            || m.uid() != self.0.metadata().map_err(|_| IO)?.uid()
        {
            return Err(IO);
        }
        let file = File::open(path).map_err(|_| IO)?;
        let opened = file.metadata().map_err(|_| IO)?;
        if m.dev() != opened.dev() || m.ino() != opened.ino() {
            return Err(IO);
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| IO)?;
        if bytes.len() as u64 != m.len() {
            return Err(IO);
        }
        Ok(Some(bytes))
    }

    fn write(&self, name: &str, data: &[u8]) -> Result<(), u16> {
        if data.len() as u64 > MAX_BYTES {
            return Err(IO);
        }
        let tmp = self.path(&random_id()?);
        let mut file = OpenOptions::new()
            .mode(0o600)
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|_| IO)?;
        if file
            .write_all(data)
            .and_then(|_| file.sync_all())
            .and_then(|_| fs::rename(&tmp, self.path(name)))
            .is_err()
        {
            let _ = fs::remove_file(tmp);
            return Err(IO);
        }
        self.0.sync_all().map_err(|_| IO)
    }

    fn clear(&self) -> Result<(), u16> {
        match fs::remove_file(self.path(PHONE)) {
            Ok(()) => self.0.sync_all().map_err(|_| IO),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(_) => Err(IO),
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub key: String,
    pub scope: String,
    pub permissions: Permissions,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    record: Record,
    signature: String,
}
pub(super) struct Store {
    dir: Directory,
    identity: EcdsaKeyPair,
    pub record: Option<Record>,
    scope: String,
}
impl Store {
    pub fn open(origin: &str, peer: &str) -> Result<Self, u16> {
        Self::at(&home()?, origin, peer)
    }
    pub(super) fn at(home: &Path, origin: &str, peer: &str) -> Result<Self, u16> {
        let dir = Directory::lock(home)?;
        let rng = SystemRandom::new();
        let alg = &ECDSA_P256_SHA256_ASN1_SIGNING;
        let key = match dir.read("identity.p8")? {
            Some(k) => k,
            None => {
                if dir.read(PHONE)?.is_some() {
                    return Err(IO);
                }
                let k = EcdsaKeyPair::generate_pkcs8(alg, &rng).map_err(|_| IO)?;
                dir.write("identity.p8", k.as_ref())?;
                k.as_ref().to_vec()
            }
        };
        let identity = EcdsaKeyPair::from_pkcs8(alg, &key, &rng).map_err(|_| IO)?;
        let scope = serde_json::to_string(&(origin, peer)).map_err(|_| IO)?;
        let record = dir
            .read(PHONE)?
            .map(|b| {
                let signed: Signed = serde_json::from_slice(&b).map_err(|_| IO)?;
                let data = serde_json::to_vec(&signed.record).map_err(|_| IO)?;
                let sig = B64.decode(&signed.signature).map_err(|_| IO)?;
                UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, identity.public_key())
                    .verify(&data, &sig)
                    .map_err(|_| IO)?;
                Ok::<Record, u16>(signed.record)
            })
            .transpose()?;
        if record.as_ref().is_some_and(|r| r.scope != scope) {
            return Err(403);
        }
        Ok(Self {
            dir,
            identity,
            record,
            scope,
        })
    }
    pub fn public_key(&self) -> String {
        B64.encode(self.identity.public_key())
    }
    pub fn sign(&self, data: &[u8]) -> Result<String, u16> {
        Ok(B64.encode(
            self.identity
                .sign(&SystemRandom::new(), data)
                .map_err(|_| IO)?,
        ))
    }
    pub fn enroll(&mut self, key: String, permissions: Permissions) -> Result<(), u16> {
        if self.record.is_some() {
            return Err(409);
        }
        let record = Record {
            key,
            scope: self.scope.clone(),
            permissions,
        };
        let signature = self.sign(&serde_json::to_vec(&record).map_err(|_| IO)?)?;
        let signed = Signed {
            record: record.clone(),
            signature,
        };
        self.dir
            .write(PHONE, &serde_json::to_vec(&signed).map_err(|_| IO)?)?;
        self.record = Some(record);
        Ok(())
    }
    pub fn clear(&mut self) -> Result<(), u16> {
        self.dir.clear()?;
        self.record = None;
        Ok(())
    }
    pub fn forget() -> Result<(), u16> {
        Directory::lock(&home()?)?.clear()
    }
}
