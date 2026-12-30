//! Lifetime tracking for private PTY sessions and app-owned command groups.
//! Never target the parent process group or processes by executable name.
use std::io;
use std::process::{Child, Command};
use std::sync::Mutex;
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    // portable-pty calls setsid before exec. Interactive job control creates
    // additional process groups that still belong to this session.
    Session(i32),
    Group(i32),
}

struct Registry {
    closing: bool,
    scopes: Vec<Scope>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    closing: false,
    scopes: Vec::new(),
});

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Held for exactly the lifetime of the child, including worker-thread helpers.
pub struct Owner(Scope);

impl Owner {
    pub(crate) fn spawn_pty<T>(
        spawn: impl FnOnce() -> anyhow::Result<T>,
        pid: impl FnOnce(&T) -> Option<u32>,
    ) -> anyhow::Result<(T, Self)> {
        let mut state = registry();
        anyhow::ensure!(!state.closing, "terminal is shutting down");
        let child = spawn()?;
        let id = pid(&child)
            .filter(|id| *id > 1)
            .ok_or_else(|| anyhow::anyhow!("missing PTY process ID"))?;
        let scope = Scope::Session(id as i32);
        state.scopes.push(scope);
        Ok((child, Self(scope)))
    }

    /// The registry lock covers spawn and registration so shutdown cannot miss
    /// a helper that is just starting on a worker thread.
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        use std::os::unix::process::CommandExt;
        let mut state = registry();
        if state.closing {
            return Err(io::Error::other("terminal is shutting down"));
        }
        let child = command.process_group(0).spawn()?;
        let scope = Scope::Group(child.id() as i32);
        state.scopes.push(scope);
        Ok((child, Self(scope)))
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let mut state = registry();
        if let Some(index) = state.scopes.iter().position(|s| *s == self.0) {
            state.scopes.swap_remove(index);
            stop(&[self.0]);
        }
    }
}

/// Register once in the app binary. Native Dock Quit can exit from AppKit
/// without unwinding the Rust event loop or worker threads.
pub fn install_exit_hook() {
    extern "C" fn on_exit() {
        shutdown();
    }
    // SAFETY: on_exit has static lifetime and the C callback signature.
    if unsafe { libc::atexit(on_exit) } != 0 {
        eprintln!("Could not register native process cleanup on exit");
    }
}

/// Call only after the user has committed to quitting. All sessions share a
/// single grace period regardless of the number of tabs.
pub fn shutdown() {
    let mut state = registry();
    state.closing = true;
    stop(&state.scopes);
    state.scopes.clear();
}

#[cfg(target_os = "macos")]
fn members(scopes: &[Scope]) -> Vec<(i32, Scope)> {
    // A completed helper normally has no group left. Avoid a system-wide PID
    // snapshot on that frequent path. Signal zero only checks for existence.
    if let [Scope::Group(group)] = scopes
        && unsafe { libc::kill(-*group, 0) } == -1
        && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
    {
        return Vec::new();
    }
    let mut pids = vec![0i32; 2048];
    loop {
        // SAFETY: libproc takes a byte capacity and returns a count of PIDs.
        let n = unsafe {
            libc::proc_listallpids(
                pids.as_mut_ptr().cast(),
                std::mem::size_of_val(&pids[..]) as i32,
            )
        };
        if n < pids.len() as i32 {
            pids.truncate(n.max(0) as usize);
            break;
        }
        pids.resize(pids.len() * 2, 0);
    }
    let sessions = scopes.iter().any(|s| matches!(s, Scope::Session(_)));
    let groups = scopes.iter().any(|s| matches!(s, Scope::Group(_)));
    pids.into_iter()
        .filter(|&p| p > 1)
        .filter_map(|pid| {
            // SAFETY: these calls only query kernel process metadata.
            let scope = sessions
                .then(|| Scope::Session(unsafe { libc::getsid(pid) }))
                .filter(|id| scopes.contains(id))
                .or_else(|| {
                    groups
                        .then(|| Scope::Group(unsafe { libc::getpgid(pid) }))
                        .filter(|id| scopes.contains(id))
                })?;
            let mut info = std::mem::MaybeUninit::<libc::proc_bsdshortinfo>::uninit();
            let len = std::mem::size_of_val(&info) as i32;
            // SAFETY: the requested structure matches the buffer. Only read a
            // successful full result. A zombie needs reaping, not another signal.
            unsafe {
                if libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDT_SHORTBSDINFO,
                    0,
                    info.as_mut_ptr().cast(),
                    len,
                ) == len
                    && info.assume_init().pbsi_status == libc::SZOMB
                {
                    return None;
                }
            }
            Some((pid, scope))
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn stop(scopes: &[Scope]) {
    if scopes.is_empty() {
        return;
    }
    let start = Instant::now();
    let mut first = true;
    loop {
        // Rescan to include jobs created by a shell's exit handlers.
        let pending = members(scopes);
        if pending.is_empty() {
            break;
        }
        let force = start.elapsed() >= Duration::from_millis(200);
        if first || force {
            for (pid, scope) in pending {
                // SAFETY: only positive PIDs, rechecked against our private
                // session/group immediately before signalling.
                unsafe {
                    let signal = match scope {
                        Scope::Session(id) if libc::getsid(pid) == id => libc::SIGHUP,
                        Scope::Group(id) if libc::getpgid(pid) == id => libc::SIGTERM,
                        _ => continue,
                    };
                    libc::kill(pid, if force { libc::SIGKILL } else { signal });
                }
            }
            first = false;
        }
        if start.elapsed() >= Duration::from_millis(400) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(not(target_os = "macos"))]
fn stop(scopes: &[Scope]) {
    for &scope in scopes {
        if let Scope::Group(id) = scope {
            unsafe {
                libc::kill(-id, libc::SIGTERM);
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::{TerminalEngine, TerminalSpawnCommand, TerminalSpawnOptions};
    use std::path::Path;

    fn shell(dir: &Path) -> TerminalEngine {
        TerminalEngine::spawn_with_options(TerminalSpawnOptions {
            command: TerminalSpawnCommand::Program {
                executable: "/bin/zsh".into(),
                args: vec![
                    "-fc".into(),
                    r#"setopt monitor
echo $$ > shell
/bin/zsh -fc 'trap "" HUP TERM; echo $$ > job; exec /bin/sleep 12' &
wait"#
                        .into(),
                ],
                env: Vec::new(),
            },
            cwd: dir.to_owned(),
            scrollback: 100,
        })
        .unwrap()
    }

    fn pid(path: &Path) -> i32 {
        for _ in 0..200 {
            if let Ok(s) = std::fs::read_to_string(path)
                && let Ok(id) = s.trim().parse()
            {
                return id;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no PID recorded for {path:?}");
    }

    #[test]
    fn quit_reaps_separate_job_groups_and_busy_helpers() {
        const KEY: &str = "ULTRA_SHUTDOWN_TEST_DIR";
        if let Some(dir) = std::env::var_os(KEY) {
            let dir = Path::new(&dir);
            install_exit_hook();
            let _terminal = shell(dir);
            let leader = pid(&dir.join("shell"));
            let job = pid(&dir.join("job"));
            assert_eq!(unsafe { libc::getsid(job) }, leader);
            assert_ne!(unsafe { libc::getpgid(job) }, leader);
            let (mut helper, _guard) =
                Owner::spawn(Command::new("/bin/sh").current_dir(dir).args([
                    "-c",
                    r#"trap "" TERM; echo $$ > helper; sleep 12 & echo $! > worker; wait"#,
                ]))
                .unwrap();
            let _ = pid(&dir.join("worker"));
            if dir.ends_with("normal") {
                shutdown();
                shutdown();
                assert!(Owner::spawn(&mut Command::new("/usr/bin/true")).is_err());
                helper.wait().unwrap();
            }
            // Simulate AppKit terminating without Rust destructors.
            std::process::exit(0);
        }

        let root = std::env::temp_dir().join(format!("ultra-quit-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let mut control = Command::new("/bin/sleep").arg("15").spawn().unwrap();
        for mode in ["normal", "native"] {
            let dir = root.join(mode);
            std::fs::create_dir(&dir).unwrap();
            let status = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "shutdown::tests::quit_reaps_separate_job_groups_and_busy_helpers",
                ])
                .env(KEY, &dir)
                .status()
                .unwrap();
            assert!(status.success());
            for file in ["shell", "job", "helper", "worker"] {
                let id = pid(&dir.join(file));
                for _ in 0..100 {
                    if unsafe { libc::kill(id, 0) } < 0 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert_eq!(unsafe { libc::kill(id, 0) }, -1, "{mode}: surviving {file}");
            }
            assert!(control.try_wait().unwrap().is_none());
        }
        control.kill().unwrap();
        control.wait().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn closing_one_terminal_preserves_the_other() {
        let root = std::env::temp_dir().join(format!("ultra-tabs-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let other = root.join("other");
        std::fs::create_dir(&other).unwrap();
        let first = shell(&root);
        let second = shell(&other);
        let a = pid(&root.join("job"));
        let b = pid(&other.join("job"));
        drop(first);
        assert_eq!(unsafe { libc::kill(a, 0) }, -1);
        assert_eq!(unsafe { libc::kill(b, 0) }, 0);
        drop(second);
        std::fs::remove_dir_all(root).unwrap();
    }
}
