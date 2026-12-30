//! Shared git command execution and parsing.
//!
//! Both the status bar poller (`status_bar_git`) and the inspector's git tracker
//! (`inspector/git_tracker`) need to run git commands and parse porcelain output.
//! This module is the single source of truth for those operations, preventing
//! parser drift and duplicated subprocess logic.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Run a git command, returning stdout on success or empty string on failure.
/// Used for polling where errors are silently ignored.
pub fn run_git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output();
    match output {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => String::new(),
    }
}

/// Run a git command, returning Ok(stdout) on success or Err(stderr) on failure.
/// Used for user-initiated actions where errors must be surfaced.
pub fn run_git_checked(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if stderr.is_empty() {
            format!("git exited with {}", output.status)
        } else {
            stderr
        })
    }
}

/// Run a git command and preserve stdout bytes exactly.
///
/// This is used for index-stage conflict content, where attempting UTF-8
/// conversion would misclassify binary files or corrupt their payload.
pub fn run_git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|error| format!("failed to run git: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if stderr.is_empty() {
            format!("git exited with {}", output.status)
        } else {
            stderr
        })
    }
}

/// Run a git command with exact bytes on stdin.
///
/// This is the only path used for patch application and commit messages. It
/// intentionally avoids shell interpolation and preserves the caller's bytes.
pub fn run_git_checked_with_stdin(
    dir: &Path,
    args: &[&str],
    stdin: &[u8],
) -> Result<String, String> {
    let mut child = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed to run git: {error}"))?;
    child
        .stdin
        .take()
        .ok_or_else(|| "git stdin was unavailable".to_owned())?
        .write_all(stdin)
        .map_err(|error| format!("failed to write git stdin: {error}"))?;
    let output = child
        .wait_with_output()
        .map_err(|error| format!("failed to wait for git: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(if stderr.is_empty() {
            format!("git exited with {}", output.status)
        } else {
            stderr
        })
    }
}

/// Parsed ahead/behind info for a branch relative to its upstream.
#[derive(Clone, Debug, Default)]
pub struct AheadBehind {
    pub ahead: usize,
    pub behind: usize,
    pub has_upstream: bool,
}

/// Parse ahead/behind counts from the current repo.
/// Runs `git rev-parse --abbrev-ref @{upstream}` to check for upstream,
/// then `git rev-list --left-right --count HEAD...@{upstream}` to get counts.
pub fn parse_ahead_behind(dir: &Path) -> AheadBehind {
    let upstream_check = run_git(dir, &["rev-parse", "--abbrev-ref", "@{upstream}"]);
    if upstream_check.trim().is_empty() {
        return AheadBehind::default();
    }

    let counts = run_git(
        dir,
        &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
    );
    let parts: Vec<&str> = counts.trim().split('\t').collect();
    let ahead = parts.first().and_then(|s| s.parse().ok()).unwrap_or(0);
    let behind = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);

    AheadBehind {
        ahead,
        behind,
        has_upstream: true,
    }
}

/// File-level status counts from `git status --porcelain=v2` output.
#[derive(Clone, Debug, Default)]
pub struct StatusCounts {
    pub staged: usize,
    pub modified: usize,
    pub untracked: usize,
}

/// Count staged, modified (unstaged), and untracked files from
/// `git status --porcelain=v2` output.
pub fn count_statuses(raw: &str) -> StatusCounts {
    let mut counts = StatusCounts::default();

    for line in raw.lines() {
        if line.starts_with('1') || line.starts_with('2') {
            // Ordinary/rename change.  XY is at index 2-3.
            let parts: Vec<&str> = line.splitn(9, ' ').collect();
            if parts.len() < 2 {
                continue;
            }
            let xy = parts[1].as_bytes();
            let x = xy.first().copied().unwrap_or(b'.');
            let y = xy.get(1).copied().unwrap_or(b'.');
            if x != b'.' {
                counts.staged += 1;
            }
            if y != b'.' {
                counts.modified += 1;
            }
        } else if line.starts_with('?') {
            counts.untracked += 1;
        }
    }

    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_statuses_parses_porcelain_v2() {
        let raw = "\
1 M. N... 100644 100644 100644 abc123 def456 src/main.rs
1 .M N... 100644 100644 100644 abc123 def456 src/lib.rs
1 AM N... 100644 100644 100644 abc123 def456 src/new.rs
? untracked.txt
? another.txt";
        let counts = count_statuses(raw);
        assert_eq!(counts.staged, 2); // M. and AM have staged changes
        assert_eq!(counts.modified, 2); // .M and AM have unstaged changes
        assert_eq!(counts.untracked, 2); // two ? lines
    }

    #[test]
    fn count_statuses_empty_input() {
        let counts = count_statuses("");
        assert_eq!(counts.staged, 0);
        assert_eq!(counts.modified, 0);
        assert_eq!(counts.untracked, 0);
    }

    #[test]
    fn count_statuses_rename_lines() {
        // Porcelain v2 renames start with '2'.
        let raw = "2 R. N... 100644 100644 100644 abc def R100 old.rs\tnew.rs";
        let counts = count_statuses(raw);
        assert_eq!(counts.staged, 1); // R in index
        assert_eq!(counts.modified, 0);
        assert_eq!(counts.untracked, 0);
    }

    #[test]
    fn count_statuses_deleted_staged_and_unstaged() {
        let raw = "\
1 D. N... 100644 000000 000000 abc 000 removed.rs
1 .D N... 100644 100644 000000 abc def still_tracked.rs";
        let counts = count_statuses(raw);
        assert_eq!(counts.staged, 1); // D.
        assert_eq!(counts.modified, 1); // .D
    }
}
