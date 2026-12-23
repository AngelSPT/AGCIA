//! Una identidad de instalación y una autorización por usuario de WSL.
//! El bloqueo vive tanto como Store. No se guardan tokens ni datos de turnos.
use time::OffsetDateTime;

#[derive(Clone)]
pub(crate) struct Record {
    pub id: String,
    pub key: Vec<u8>,
    pub permissions: Vec<String>,
    pub share_answer: bool,
    pub expires: OffsetDateTime,
}

#[cfg(target_os = "linux")]
pub(crate) use linux::Store;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
    use ring::{
        digest::{digest, SHA256},
        rand::{self, SystemRandom},
        signature::{
            EcdsaKeyPair, KeyPair, UnparsedPublicKey, ECDSA_P256_SHA256_ASN1,
            ECDSA_P256_SHA256_ASN1_SIGNING,
        },
    };
    use serde::{Deserialize, Serialize};
    use std::{
        cell::Cell,
        fs::{self, File, OpenOptions, TryLockError},
        io::{ErrorKind, Read, Write},
        os::unix::{
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
            io::AsRawFd,
        },
        path::{Path, PathBuf},
        time::Instant,
    };

    const DIR: &str = ".agcia-remote-trust";
    const IDENTITY: &str = "identity.p8";
    const PHONE: &str = "phone.json";
    const MAX_BYTES: u64 = 8192;
    const TTL: i64 = 8 * 3600;
    const IO: u16 = 503;

    fn home() -> Result<PathBuf, u16> {
        std::env::var_os("HOME").map(PathBuf::from).ok_or(IO)
    }

    fn random_id() -> Result<String, u16> {
        Ok(B64.encode(
            rand::generate::<[u8; 32]>(&SystemRandom::new())
                .map_err(|_| IO)?
                .expose(),
        ))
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

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Grant {
        id: String,
        scope: String,
        public_key: String,
        permissions: Vec<String>,
        share_answer: bool,
        issued: i64,
    }

    impl Grant {
        fn message(&self) -> Result<Vec<u8>, u16> {
            let mut message = b"AGCIA-TRUST-STORE-1\n".to_vec();
            serde_json::to_writer(&mut message, self).map_err(|_| IO)?;
            Ok(message)
        }
    }

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Signed {
        grant: Grant,
        signature: String,
    }

    fn project_id(path: &Path) -> Result<String, u16> {
        let canon = path.canonicalize().map_err(|_| IO)?;
        let m = canon.metadata().map_err(|_| IO)?;
        if !path.is_absolute() || !m.is_dir() {
            return Err(IO);
        }
        let hash = B64.encode(digest(&SHA256, canon.as_os_str().as_encoded_bytes()));
        Ok(format!("{}:{}:{hash}", m.dev(), m.ino()))
    }

    pub(crate) struct Store {
        dir: Directory,
        identity: EcdsaKeyPair,
        project: PathBuf,
        project_id: String,
        scope: String,
        deadline: Cell<Option<(i64, Instant)>>,
    }

    impl Store {
        pub fn open(project: &str, origin: &str, peer: &str) -> Result<Self, u16> {
            Self::at(&home()?, Path::new(project), origin, peer)
        }

        pub(crate) fn at(
            home: &Path,
            project: &Path,
            origin: &str,
            peer: &str,
        ) -> Result<Self, u16> {
            if origin.is_empty() || peer.is_empty() {
                return Err(400);
            }
            let project_id = project_id(project)?;
            let scope = B64.encode(digest(
                &SHA256,
                &serde_json::to_vec(&(&project_id, origin, peer)).map_err(|_| IO)?,
            ));
            let dir = Directory::lock(home)?;
            let alg = &ECDSA_P256_SHA256_ASN1_SIGNING;
            let rng = SystemRandom::new();
            let pkcs = match dir.read(IDENTITY)? {
                Some(bytes) => bytes,
                None => {
                    if dir.read(PHONE)?.is_some() {
                        return Err(IO);
                    }
                    let key = EcdsaKeyPair::generate_pkcs8(alg, &rng).map_err(|_| IO)?;
                    dir.write(IDENTITY, key.as_ref())?;
                    key.as_ref().to_vec()
                }
            };
            let identity = EcdsaKeyPair::from_pkcs8(alg, &pkcs, &rng).map_err(|_| IO)?;
            Ok(Self {
                dir,
                identity,
                project: project.to_owned(),
                project_id,
                scope,
                deadline: Cell::new(None),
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

        pub fn forget() -> Result<(), u16> {
            Directory::lock(&home()?)?.clear()
        }

        pub fn clear(&self) -> Result<(), u16> {
            self.dir.clear()?;
            self.deadline.set(None);
            Ok(())
        }

        pub fn valid(&self) -> bool {
            project_id(&self.project).is_ok_and(|id| id == self.project_id)
                && self.deadline.get().is_some_and(|(issued, end)| {
                    let now = OffsetDateTime::now_utc().unix_timestamp();
                    (issued..issued + TTL).contains(&now) && Instant::now() < end
                })
        }

        fn grant(&self) -> Result<Grant, u16> {
            let bytes = self.dir.read(PHONE)?.ok_or(404u16)?;
            let signed: Signed = serde_json::from_slice(&bytes).map_err(|_| IO)?;
            let payload = signed.grant.message()?;
            let sig = B64.decode(signed.signature).map_err(|_| IO)?;
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, self.identity.public_key())
                .verify(&payload, &sig)
                .map_err(|_| IO)?;
            Ok(signed.grant)
        }

        pub fn load(&self) -> Result<Record, u16> {
            let grant = self.grant()?;
            if grant.scope != self.scope || project_id(&self.project)? != self.project_id {
                return Err(403);
            }
            let expires =
                OffsetDateTime::from_unix_timestamp(grant.issued + TTL).map_err(|_| IO)?;
            let now = OffsetDateTime::now_utc();
            if now.unix_timestamp() < grant.issued || now >= expires {
                return Err(410);
            }
            let end = Instant::now() + (expires - now).unsigned_abs();
            let prior = self.deadline.get().map_or(end, |(_, old)| old.min(end));
            if prior <= Instant::now() {
                return Err(410);
            }
            self.deadline.set(Some((grant.issued, prior)));
            Ok(Record {
                id: grant.id,
                key: B64.decode(grant.public_key).map_err(|_| IO)?,
                permissions: grant.permissions,
                share_answer: grant.share_answer,
                expires,
            })
        }

        pub fn enroll(
            &self,
            key: &[u8],
            permissions: &[String],
            share_answer: bool,
        ) -> Result<Record, u16> {
            if key.len() != 65
                || key[0] != 4
                || !permissions.iter().any(|p| p == "read")
                || !permissions.iter().any(|p| p == "instruction.submit")
                || permissions.iter().enumerate().any(|(i, p)| {
                    permissions[..i].contains(p)
                        || !matches!(
                            p.as_str(),
                            "read" | "instruction.submit" | "approval.resolve"
                        )
                })
            {
                return Err(400);
            }
            if project_id(&self.project)? != self.project_id {
                return Err(403);
            }
            let issued = OffsetDateTime::now_utc().unix_timestamp();
            match self.grant() {
                Ok(g) if issued < g.issued + TTL => return Err(409),
                Ok(_) | Err(404) => (),
                Err(status) => return Err(status),
            }
            let grant = Grant {
                id: random_id()?,
                scope: self.scope.clone(),
                public_key: B64.encode(key),
                permissions: permissions.to_vec(),
                share_answer,
                issued,
            };
            let signature = self.sign(&grant.message()?)?;
            self.dir.write(
                PHONE,
                &serde_json::to_vec(&Signed { grant, signature }).map_err(|_| IO)?,
            )?;
            self.deadline.set(None);
            self.load()
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::{symlink, PermissionsExt};

        struct Lab(PathBuf);
        impl Lab {
            fn new() -> Self {
                let home =
                    std::env::temp_dir().join(format!("remote-trust-{}", random_id().unwrap()));
                fs::create_dir(&home).unwrap();
                fs::create_dir(home.join("project")).unwrap();
                Self(home)
            }
            fn open(&self) -> Result<Store, u16> {
                Store::at(&self.0, &self.0.join("project"), "origin", "phone")
            }
        }
        impl Drop for Lab {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        fn add(store: &Store) -> Result<Record, u16> {
            let mut point = vec![1; 65];
            point[0] = 4;
            store.enroll(&point, &["read".into(), "instruction.submit".into()], true)
        }

        #[test]
        fn one_phone_per_user_and_explicit_forgetting() {
            let lab = Lab::new();
            let store = lab.open().unwrap();
            assert_eq!(lab.open().err(), Some(409));
            assert_eq!(store.load().err(), Some(404));
            let identity = store.public_key();
            let record = add(&store).unwrap();
            assert!(store.valid());
            assert_eq!(add(&store).err(), Some(409));
            assert_eq!(B64.decode(&record.id).unwrap().len(), 32);
            assert!(record.expires <= OffsetDateTime::now_utc() + time::Duration::hours(8));
            drop(store);
            let store = lab.open().unwrap();
            assert_eq!(identity, store.public_key());
            let saved = store.load().unwrap();
            assert_eq!(saved.key, record.key);
            assert_eq!(saved.permissions, record.permissions);
            assert_eq!(saved.expires, record.expires);
            assert!(saved.share_answer);
            assert_eq!(saved.id, record.id);
            store.clear().unwrap();
            assert!(!store.valid());
            store.clear().unwrap();
            assert_eq!(store.load().err(), Some(404));
            assert_ne!(add(&store).unwrap().id, saved.id);
        }

        #[test]
        fn peer_origin_directory_and_both_clocks_are_bound() {
            let lab = Lab::new();
            let project = lab.0.join("project");
            let store = lab.open().unwrap();
            add(&store).unwrap();
            let (issued, _) = store.deadline.get().unwrap();
            store.deadline.set(Some((issued, Instant::now())));
            assert!(!store.valid());
            assert_eq!(store.load().err(), Some(410));
            drop(store);
            for (origin, peer) in [("foreign", "phone"), ("origin", "other")] {
                let store = Store::at(&lab.0, &project, origin, peer).unwrap();
                assert_eq!(store.load().err(), Some(403));
                assert_eq!(add(&store).err(), Some(409));
            }
            let store = lab.open().unwrap();
            store.load().unwrap();
            fs::rename(&project, lab.0.join("old")).unwrap();
            fs::create_dir(&project).unwrap();
            assert!(!store.valid());
            assert_eq!(store.load().err(), Some(403));
            drop(store);
            assert_eq!(lab.open().unwrap().load().err(), Some(403));
        }

        #[test]
        fn expired_record_can_be_replaced_but_tampering_is_rejected() {
            let lab = Lab::new();
            let store = lab.open().unwrap();
            add(&store).unwrap();
            let mut grant = store.grant().unwrap();
            grant.issued -= TTL;
            let signature = store.sign(&grant.message().unwrap()).unwrap();
            store
                .dir
                .write(
                    PHONE,
                    &serde_json::to_vec(&Signed { grant, signature }).unwrap(),
                )
                .unwrap();
            assert_eq!(store.load().err(), Some(410));
            add(&store).unwrap();
            let path = store.dir.path(PHONE);
            let mut signed: Signed = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            signed.grant.permissions.push("approval.resolve".into());
            store
                .dir
                .write(PHONE, &serde_json::to_vec(&signed).unwrap())
                .unwrap();
            assert_eq!(store.load().err(), Some(IO));
            assert_eq!(add(&store).err(), Some(IO));
        }

        #[test]
        fn rejects_links_invalid_permissions_and_oversized_data() {
            let lab = Lab::new();
            let root = lab.0.join(DIR);
            symlink(lab.0.join("project"), &root).unwrap();
            assert_eq!(lab.open().err(), Some(IO));
            fs::remove_file(&root).unwrap();
            let store = lab.open().unwrap();
            add(&store).unwrap();
            let phone = root.join(PHONE);
            fs::hard_link(&phone, lab.0.join("second")).unwrap();
            assert_eq!(store.load().err(), Some(IO));
            fs::remove_file(&phone).unwrap();
            symlink(root.join(IDENTITY), &phone).unwrap();
            assert_eq!(store.load().err(), Some(IO));
            store.clear().unwrap();
            add(&store).unwrap();
            OpenOptions::new()
                .write(true)
                .open(&phone)
                .unwrap()
                .set_len(MAX_BYTES + 1)
                .unwrap();
            assert_eq!(store.load().err(), Some(IO));
            drop(store);
            fs::set_permissions(root.join(IDENTITY), fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(lab.open().err(), Some(IO));
        }
    }
}

// La instalación persistente requiere las garantías del almacenamiento local de WSL.
#[cfg(not(target_os = "linux"))]
pub(crate) struct Store;

#[cfg(not(target_os = "linux"))]
impl Store {
    pub fn open(_: &str, _: &str, _: &str) -> Result<Self, u16> {
        Err(503)
    }
    pub fn forget() -> Result<(), u16> {
        Err(503)
    }
    pub fn clear(&self) -> Result<(), u16> {
        Err(503)
    }
    pub fn load(&self) -> Result<Record, u16> {
        Err(503)
    }
    pub fn enroll(&self, _: &[u8], _: &[String], _: bool) -> Result<Record, u16> {
        Err(503)
    }
    pub fn public_key(&self) -> String {
        String::new()
    }
    pub fn sign(&self, _: &[u8]) -> Result<String, u16> {
        Err(503)
    }
    pub fn valid(&self) -> bool {
        false
    }
}
