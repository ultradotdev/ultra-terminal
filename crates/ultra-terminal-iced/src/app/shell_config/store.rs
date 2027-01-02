//! Back up the exact prior contents before each reviewed replacement, including restores.
use super::model::Source;
use anyhow::{Context, Result, bail, ensure};
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const LIMIT: u64 = 1024 * 1024;
const KEEP: usize = 10;

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Snapshot {
    pub text: String,
    pub mode: Option<u32>,
}
impl Snapshot {
    pub fn read(path: &Path) -> Result<Self> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    text: String::new(),
                    mode: None,
                });
            }
            Err(e) => return Err(e).context("Cannot open file. Symbolic links are unsupported"),
        };
        let meta = file.metadata()?;
        ensure!(
            meta.is_file()
                && meta.nlink() == 1
                && meta.uid() == unsafe { libc::geteuid() }
                && meta.gid() == unsafe { libc::getegid() },
            "Only regular, single-link files owned by your user and primary group can be managed"
        );
        ensure!(
            meta.mode() & 0o7022 == 0,
            "Check file permissions before editing. Special bits and group or public writes are unsupported"
        );
        let mut text = String::new();
        file.take(LIMIT + 1)
            .read_to_string(&mut text)
            .context("Expected a UTF-8 configuration file")?;
        ensure!(
            text.len() <= LIMIT as usize && !text.contains('\0'),
            "Only text files up to 1 MiB can be managed"
        );
        Ok(Self {
            text,
            mode: Some(meta.mode() & 0o777),
        })
    }
}

#[derive(Clone)]
pub(super) struct Store {
    pub source: Source,
    pub path: PathBuf,
    directory: PathBuf,
}
impl Store {
    pub fn new(source: Source, path: PathBuf, root: &Path) -> Self {
        let id = format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()));
        Self {
            source,
            path,
            directory: root.join("shell-backups").join(id),
        }
    }
    fn check_parent(&self) -> Result<()> {
        let dir = self
            .path
            .parent()
            .context("Missing configuration directory")?;
        if self.source == Source::Ssh && !dir.exists() {
            return Ok(());
        }
        let meta = fs::symlink_metadata(dir)?;
        ensure!(
            meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o022 == 0,
            "The configuration directory must be owned by you and not writable by others"
        );
        Ok(())
    }
    pub fn read(&self) -> Result<Snapshot> {
        self.check_parent()?;
        Snapshot::read(&self.path)
    }
    pub fn backups(&self) -> Result<Vec<String>> {
        if !self.directory.try_exists()? {
            return Ok(vec![]);
        }
        self.check_storage()?;
        let mut entries = Vec::new();
        for f in fs::read_dir(&self.directory)? {
            let f = f?;
            let name = f.file_name().to_string_lossy().into_owned();
            if f.file_type()?.is_file() && valid_id(&name) {
                entries.push(name);
            }
        }
        entries.sort_unstable_by(|a, b| b.cmp(a));
        Ok(entries)
    }
    fn check_storage(&self) -> Result<()> {
        for dir in [self.directory.parent().unwrap(), self.directory.as_path()] {
            let meta = fs::symlink_metadata(dir)?;
            ensure!(
                meta.is_dir()
                    && meta.mode() & 0o077 == 0
                    && meta.uid() == unsafe { libc::geteuid() },
                "Backup directory must be private and owned by you"
            );
        }
        Ok(())
    }
    pub fn restore(&self, id: &str, key: &[u8]) -> Result<Snapshot> {
        ensure!(valid_id(id), "Invalid backup name");
        self.check_storage()?;
        let mut bytes = vec![];
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.directory.join(id))?
            .take(LIMIT * 7)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() > 12, "Truncated backup");
        let (nonce, data) = bytes.split_at_mut(12);
        let plain = cipher(key)?
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(nonce).unwrap(),
                self.aad(id),
                data,
            )
            .map_err(|_| anyhow::anyhow!("Could not authenticate this backup"))?;
        Ok(serde_json::from_slice(plain)?)
    }
    fn aad(&self, id: &str) -> aead::Aad<Vec<u8>> {
        aead::Aad::from(
            [
                self.path.as_os_str().as_encoded_bytes(),
                b"\x00",
                id.as_bytes(),
            ]
            .concat(),
        )
    }
    pub fn backup(&self, original: &Snapshot, key: &[u8]) -> Result<()> {
        ensure!(
            self.read()? == *original,
            "File changed. Reload before backing up"
        );
        let mut dir = fs::DirBuilder::new();
        dir.recursive(true).mode(0o700);
        dir.create(self.directory.parent().unwrap())?;
        ensure!(
            !self.directory.parent().unwrap().is_symlink(),
            "Invalid backup folder"
        );
        dir.create(&self.directory)?;
        self.check_storage()?;
        let id = format!(
            "{:020}.utb",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        );
        let mut nonce = [0; 12];
        random(&mut nonce)?;
        let mut data = serde_json::to_vec(original)?;
        cipher(key)?
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                self.aad(&id),
                &mut data,
            )
            .map_err(|_| anyhow::anyhow!("Encryption failed"))?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.directory)?;
        temp.write_all(&nonce)?;
        temp.write_all(&data)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(self.directory.join(&id))?;
        File::open(&self.directory)?.sync_all()?;
        ensure!(
            self.restore(&id, key)? == *original,
            "Backup verification failed"
        );
        for entry in self
            .backups()?
            .into_iter()
            .filter(|s| s != &id)
            .skip(KEEP - 1)
        {
            fs::remove_file(self.directory.join(entry))?;
        }
        Ok(())
    }
    pub fn commit(&self, old: &Snapshot, next: &Snapshot, key: &[u8]) -> Result<()> {
        ensure!(old != next, "No changes to save");
        ensure!(next.text.len() <= LIMIT as usize, "File exceeds 1 MiB");
        let parent = self.path.parent().unwrap();
        if !parent.exists() && self.source == Source::Ssh {
            fs::DirBuilder::new().mode(0o700).create(parent)?;
        }
        self.check_parent()?;
        if let Some(mode) = next.mode {
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            temp.write_all(next.text.as_bytes())?;
            // Parse only. Never source a profile or run ssh -G (Match exec can run code).
            if self.source != Source::Ssh {
                let mut command = if self.source.zsh() {
                    let mut cmd = Command::new("/bin/zsh");
                    cmd.arg("-dfn");
                    cmd
                } else {
                    let mut cmd = Command::new("/bin/bash");
                    cmd.args(["--noprofile", "--norc", "-n"]);
                    cmd
                };
                ensure!(
                    command
                        .env_clear()
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .arg(temp.path())
                        .status()?
                        .success(),
                    "Shell syntax check failed. Original file unchanged"
                );
            }
            self.backup(old, key)?;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(mode))?;
            temp.as_file().sync_all()?;
            ensure!(self.read()? == *old, "File changed. Reload first");
            if old.mode.is_none() {
                temp.persist_noclobber(&self.path)?;
            } else {
                temp.persist(&self.path)?;
            }
        } else {
            self.backup(old, key)?;
            ensure!(self.read()? == *old, "File changed. Reload first");
            fs::remove_file(&self.path)?;
        }
        File::open(parent)?.sync_all()?;
        Ok(())
    }
}
fn valid_id(id: &str) -> bool {
    id.strip_suffix(".utb")
        .is_some_and(|s| s.len() == 20 && s.bytes().all(|b| b.is_ascii_digit()))
}
fn cipher(key: &[u8]) -> Result<aead::LessSafeKey> {
    Ok(aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, key)
            .map_err(|_| anyhow::anyhow!("Invalid backup key"))?,
    ))
}
fn random(bytes: &mut [u8]) -> Result<()> {
    SystemRandom::new()
        .fill(bytes)
        .map_err(|_| anyhow::anyhow!("Randomness unavailable"))
}
#[cfg(target_os = "macos")]
pub(super) fn key(create: bool) -> Result<Vec<u8>> {
    use security_framework::{
        item::{ItemAddOptions, ItemAddValue, ItemClass},
        passwords::get_generic_password,
    };
    let service = if cfg!(feature = "ultra-themes") {
        "dev.ultra.terminal.shell-backups"
    } else {
        "org.community.terminalworkspace.shell-backups"
    };
    let account = "v1";
    match get_generic_password(service, account) {
        Ok(k) => Ok(k),
        Err(e) if e.code() == -25300 && create => {
            let mut k = [0; 32];
            random(&mut k)?;
            // Add only. A racing launch must never replace an existing key.
            ItemAddOptions::new(ItemAddValue::Data {
                class: ItemClass::generic_password(),
                data: core_foundation::data::CFData::from_buffer(&k),
            })
            .set_service(service)
            .set_account_name(account)
            .add()
            .context("Cannot create Keychain backup key")?;
            Ok(get_generic_password(service, account)?)
        }
        Err(_) => bail!("Backup key unavailable in Keychain. File unchanged"),
    }
}
#[cfg(not(target_os = "macos"))]
pub(super) fn key(_: bool) -> Result<Vec<u8>> {
    bail!("Backup encryption requires macOS Keychain")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_verifies_encryption_retention_permissions_and_external_changes() {
        let temp = tempfile::tempdir().unwrap();
        let s = Store::new(Source::Zsh, temp.path().join(".zshrc"), temp.path());
        let key = [7; 32];
        fs::write(&s.path, "# top secret\nalias ll='ls'\n").unwrap();
        fs::set_permissions(&s.path, fs::Permissions::from_mode(0o640)).unwrap();
        let old = s.read().unwrap();
        let next = Snapshot {
            text: "alias ll='ls -l'\n".into(),
            mode: old.mode,
        };
        s.commit(&old, &next, &key).unwrap();
        assert_eq!(s.read().unwrap().mode, Some(0o640));
        let id = s.backups().unwrap().remove(0);
        let path = s.directory.join(&id);
        let mut bytes = fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("top secret"));
        assert!(s.restore(&id, &[3; 32]).is_err());
        assert!(s.restore("../.zshrc", &key).is_err());
        let restored = s.restore(&id, &key).unwrap();
        assert!(restored == old);
        s.commit(&next, &restored, &key).unwrap();
        bytes[14] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(s.restore(&id, &key).is_err());
        for _ in 0..11 {
            s.backup(&old, &key).unwrap();
        }
        assert_eq!(s.backups().unwrap().len(), KEEP);
        fs::write(&s.path, "# changed elsewhere").unwrap();
        assert!(s.commit(&old, &next, &key).is_err());
        assert_eq!(fs::read_to_string(&s.path).unwrap(), "# changed elsewhere");
    }
    #[test]
    fn refuses_symlinks_and_invalid_syntax_without_executing_profiles() {
        let temp = tempfile::tempdir().unwrap();
        for source in [Source::Zsh, Source::Bash] {
            let s = Store::new(source, temp.path().join(source.label()), temp.path());
            let flag = temp.path().join("executed");
            let empty = s.read().unwrap();
            let changed = Snapshot {
                text: format!("touch '{}'\n", flag.display()),
                mode: Some(0o600),
            };
            let key = [1; 32];
            s.commit(&empty, &changed, &key).unwrap();
            assert!(!flag.exists());
            let invalid = Snapshot {
                text: "if then\n".into(),
                mode: Some(0o600),
            };
            assert!(s.commit(&changed, &invalid, &key).is_err());
            assert!(s.read().unwrap() == changed);
            s.commit(&changed, &empty, &key).unwrap();
            std::os::unix::fs::symlink(&flag, &s.path).unwrap();
            assert!(s.read().is_err());
        }
    }
    #[test]
    fn new_ssh_config_is_private_and_backup_failure_blocks_write() {
        let temp = tempfile::tempdir().unwrap();
        let s = Store::new(Source::Ssh, temp.path().join(".ssh/config"), temp.path());
        let empty = s.read().unwrap();
        let next = Snapshot {
            text: "Host host\n    HostName example.test\n".into(),
            mode: Some(0o600),
        };
        assert!(s.commit(&empty, &next, &[]).is_err());
        assert!(!s.path.exists());
        s.commit(&empty, &next, &[1; 32]).unwrap();
        assert!(s.read().unwrap() == next);
        assert_eq!(
            fs::metadata(s.path.parent().unwrap()).unwrap().mode() & 0o777,
            0o700
        );
    }
}
