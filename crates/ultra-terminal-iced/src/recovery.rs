//! Private crash drafts. Only files created by this process are cleaned up.
//! Stale drafts are offered for manual review, never applied over a project file.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};

pub struct Draft {
    dir: TempDir,
    path: PathBuf,
    revision: Option<u64>,
}

pub fn folder(config: &Path) -> PathBuf {
    config.join("Recovery")
}

pub fn available(config: &Path) -> bool {
    fs::read_dir(folder(config))
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let name = entry.file_name();
            let Some(pid) = name
                .to_str()
                .and_then(|n| n.strip_prefix("draft-"))
                .and_then(|n| n.split('-').next())
                .and_then(|pid| pid.parse::<i32>().ok())
            else {
                return false;
            };
            // Signal zero tests for process existence without sending a signal.
            pid > 0
                && unsafe { libc::kill(pid, 0) } != 0
                && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
                && entry.path().join("contents.txt").is_file()
        })
}

impl Draft {
    pub fn checkpoint(
        slot: &mut Option<Self>,
        config: &Path,
        path: &Path,
        revision: u64,
        content: &str,
    ) -> io::Result<()> {
        if slot
            .as_ref()
            .is_some_and(|d| d.path == path && d.revision == Some(revision))
        {
            return Ok(());
        }
        if slot.as_ref().is_none_or(|d| d.path != path) {
            use std::os::unix::fs::DirBuilderExt;
            let root = folder(config);
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&root)?;
            let dir = tempfile::Builder::new()
                .prefix(&format!("draft-{}-", std::process::id()))
                .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .tempdir_in(root)?;
            let mut origin = NamedTempFile::new_in(dir.path())?;
            writeln!(origin, "{}", path.display())?;
            origin.persist(dir.path().join("original-path.txt"))?;
            let next = Self {
                dir,
                path: path.to_owned(),
                revision: None,
            };
            next.write(content)?;
            *slot = Some(Self {
                revision: Some(revision),
                ..next
            });
        } else if let Some(draft) = slot {
            draft.write(content)?;
            draft.revision = Some(revision);
        }
        Ok(())
    }

    fn write(&self, content: &str) -> io::Result<()> {
        let mut temp = NamedTempFile::new_in(self.dir.path())?;
        temp.write_all(content.as_bytes())?;
        temp.persist(self.dir.path().join("contents.txt"))?;
        Ok(())
    }
}
