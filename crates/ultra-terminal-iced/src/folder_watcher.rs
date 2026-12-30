//! Folder-granularity filesystem watching.
//!
//! On macOS this talks to FSEvents directly instead of going through
//! `notify`, because `notify` always requests per-file events with zero
//! latency (`kFSEventStreamCreateFlagFileEvents`, latency 0). That setting
//! delivers one callback per changed file, which is exactly the volume this
//! app does not want: the file tree and search catalog only need to know
//! *which folders* changed.
//!
//! The stream here asks for folder-level events with a coalescing latency and
//! `NoDefer`. FSEvents still flushes early whenever its internal buffer fills,
//! so under heavy writes it can call back about a hundred times a second no
//! matter the latency. [`coalesce`] therefore enforces the window in-process:
//! the first change after a quiet period is delivered immediately, later
//! changes accumulate and are delivered together at most once per window.
//! When FSEvents reports that it dropped or coalesced events
//! beyond recovery (`MustScanSubDirs`, `UserDropped`, `KernelDropped`,
//! `RootChanged`), the batch is flagged `rescan` and callers fall back to
//! refreshing what they have loaded.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// One coalesced delivery from the OS.
#[derive(Debug, Default)]
pub struct FolderEvents {
    /// Folders whose contents changed.
    pub folders: Vec<PathBuf>,
    /// The OS could not describe every change; refresh broadly.
    pub rescan: bool,
}

/// Default coalescing window. The first change after a quiet period is
/// delivered immediately; changes during a busy period arrive at most once
/// per window.
pub const FOLDER_WATCH_LATENCY: Duration = Duration::from_secs(1);

/// Folders a pending delivery may accumulate before it degrades to `rescan`.
const MAX_PENDING_FOLDERS: usize = 8_192;

impl FolderEvents {
    fn absorb(&mut self, other: FolderEvents) {
        self.rescan |= other.rescan;
        self.folders.extend(other.folders);
        if self.folders.len() > MAX_PENDING_FOLDERS {
            self.folders.sort_unstable();
            self.folders.dedup();
            if self.folders.len() > MAX_PENDING_FOLDERS {
                self.folders.clear();
                self.rescan = true;
            }
        }
    }
}

/// Wraps `deliver` so it runs at most once per `window`. The first change
/// after a quiet period is delivered at once; changes arriving within the
/// window after a delivery are merged and delivered together when it ends.
/// The coalescing thread exits when the returned callback is dropped.
fn coalesce(
    window: Duration,
    deliver: impl Fn(FolderEvents) + Send + 'static,
) -> impl Fn(FolderEvents) + Send + 'static {
    let (sender, receiver) = mpsc::channel::<FolderEvents>();
    let _ = std::thread::Builder::new()
        .name("ultra-folder-coalescer".to_owned())
        .spawn(move || {
            let mut last_delivery: Option<Instant> = None;
            while let Ok(mut pending) = receiver.recv() {
                if let Some(deadline) = last_delivery.map(|last| last + window) {
                    loop {
                        let now = Instant::now();
                        if now >= deadline {
                            break;
                        }
                        match receiver.recv_timeout(deadline - now) {
                            Ok(more) => pending.absorb(more),
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
                while let Ok(more) = receiver.try_recv() {
                    pending.absorb(more);
                }
                pending.folders.sort_unstable();
                pending.folders.dedup();
                deliver(pending);
                last_delivery = Some(Instant::now());
            }
        });
    move |events| {
        let _ = sender.send(events);
    }
}

#[cfg(target_os = "macos")]
pub use macos::FolderWatcher;

#[cfg(not(target_os = "macos"))]
pub use portable::FolderWatcher;

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use fsevent_sys as fs;
    use fsevent_sys::core_foundation as cf;
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::os::unix::ffi::OsStrExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::JoinHandle;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRunLoopRunInMode(
            mode: cf::CFStringRef,
            seconds: cf::CFTimeInterval,
            return_after_source_handled: cf::Boolean,
        ) -> i32;
    }

    /// Bounded run-loop slice. Lets the thread notice a stop request even if
    /// `CFRunLoopStop` raced ahead of the loop starting.
    const RUN_LOOP_SLICE_SECONDS: f64 = 2.0;

    type Callback = Box<dyn Fn(FolderEvents) + Send + 'static>;

    /// A running FSEvents stream on a dedicated run-loop thread. Dropping it
    /// stops the stream and joins the thread.
    pub struct FolderWatcher {
        run_loop: RunLoop,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    #[derive(Clone, Copy)]
    struct RunLoop(cf::CFRunLoopRef);

    // SAFETY: CFRunLoopStop is documented as safe to call from any thread;
    // the reference is only used for that call.
    unsafe impl Send for RunLoop {}

    struct StreamPtr(fs::FSEventStreamRef);
    unsafe impl Send for StreamPtr {}

    impl FolderWatcher {
        pub fn start(
            paths: &[PathBuf],
            latency: Duration,
            callback: impl Fn(FolderEvents) + Send + 'static,
        ) -> std::io::Result<Self> {
            let paths = paths
                .iter()
                .map(|path| {
                    CString::new(path.as_os_str().as_bytes()).map_err(|_| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "watched path contains a NUL byte",
                        )
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let callback: Box<Callback> = Box::new(Box::new(coalesce(latency, callback)));
            let (ready_sender, ready_receiver) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let thread_stop = stop.clone();
            let thread = std::thread::Builder::new()
                .name("ultra-folder-watcher".to_owned())
                .spawn(move || {
                    // SAFETY: every CoreFoundation object created here is
                    // released on this thread after the run loop exits.
                    unsafe { run_stream(paths, latency, callback, ready_sender, thread_stop) }
                })?;
            let run_loop = ready_receiver
                .recv()
                .map_err(|_| std::io::Error::other("folder watcher thread exited early"))?
                .map_err(std::io::Error::other)?;
            Ok(Self {
                run_loop,
                stop,
                thread: Some(thread),
            })
        }
    }

    impl Drop for FolderWatcher {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // SAFETY: the run loop belongs to the watcher thread, which stays
            // alive until it observes this stop.
            unsafe { cf::CFRunLoopStop(self.run_loop.0) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    unsafe fn run_stream(
        paths: Vec<CString>,
        latency: Duration,
        callback: Box<Callback>,
        ready: mpsc::Sender<Result<RunLoop, String>>,
        stop: Arc<AtomicBool>,
    ) {
        unsafe {
            let array = cf::CFArrayCreateMutable(
                cf::kCFAllocatorDefault,
                paths.len() as cf::CFIndex,
                &cf::kCFTypeArrayCallBacks,
            );
            for path in &paths {
                let string = cf::CFStringCreateWithCString(
                    cf::kCFAllocatorDefault,
                    path.as_ptr(),
                    cf::kCFStringEncodingUTF8,
                );
                cf::CFArrayAppendValue(array, string);
                cf::CFRelease(string);
            }
            let info = Box::into_raw(callback);
            let context = fs::FSEventStreamContext {
                version: 0,
                info: info.cast::<c_void>(),
                retain: None,
                release: None,
                copy_description: None,
            };
            let stream = fs::FSEventStreamCreate(
                cf::kCFAllocatorDefault,
                stream_callback,
                &context,
                array,
                fs::kFSEventStreamEventIdSinceNow,
                latency.as_secs_f64(),
                fs::kFSEventStreamCreateFlagNoDefer,
            );
            cf::CFRelease(array);
            if stream.is_null() {
                drop(Box::from_raw(info));
                let _ = ready.send(Err("FSEventStreamCreate failed".to_owned()));
                return;
            }
            let stream = StreamPtr(stream);
            let run_loop = cf::CFRunLoopGetCurrent();
            fs::FSEventStreamScheduleWithRunLoop(stream.0, run_loop, cf::kCFRunLoopDefaultMode);
            if fs::FSEventStreamStart(stream.0) == 0 {
                fs::FSEventStreamInvalidate(stream.0);
                fs::FSEventStreamRelease(stream.0);
                drop(Box::from_raw(info));
                let _ = ready.send(Err("FSEventStreamStart failed".to_owned()));
                return;
            }
            let _ = ready.send(Ok(RunLoop(run_loop)));
            while !stop.load(Ordering::SeqCst) {
                CFRunLoopRunInMode(cf::kCFRunLoopDefaultMode, RUN_LOOP_SLICE_SECONDS, 0);
            }
            fs::FSEventStreamStop(stream.0);
            fs::FSEventStreamInvalidate(stream.0);
            fs::FSEventStreamRelease(stream.0);
            drop(Box::from_raw(info));
        }
    }

    const RESCAN_FLAGS: fs::FSEventStreamEventFlags = fs::kFSEventStreamEventFlagMustScanSubDirs
        | fs::kFSEventStreamEventFlagUserDropped
        | fs::kFSEventStreamEventFlagKernelDropped
        | fs::kFSEventStreamEventFlagRootChanged;

    extern "C" fn stream_callback(
        _stream: fs::FSEventStreamRef,
        info: *mut c_void,
        count: usize,
        paths: *mut c_void,
        flags: *const fs::FSEventStreamEventFlags,
        _ids: *const fs::FSEventStreamEventId,
    ) {
        // SAFETY: FSEvents passes `count` C strings and flags (no
        // kFSEventStreamCreateFlagUseCFTypes), and `info` is the boxed
        // callback installed in `run_stream`, alive until the stream is
        // released.
        let result = std::panic::catch_unwind(|| unsafe {
            let callback = &*(info as *const Callback);
            let paths = std::slice::from_raw_parts(paths as *const *const c_char, count);
            let flags = std::slice::from_raw_parts(flags, count);
            let mut events = FolderEvents::default();
            for (path, flag) in paths.iter().zip(flags) {
                if flag & RESCAN_FLAGS != 0 {
                    events.rescan = true;
                }
                let path = CStr::from_ptr(*path);
                let path = Path::new(std::ffi::OsStr::from_bytes(path.to_bytes()));
                events.folders.push(path.to_path_buf());
            }
            // FSEvents repeats a folder once per underlying change within a
            // delivery; consumers only need each folder once.
            events.folders.sort_unstable();
            events.folders.dedup();
            callback(events);
        });
        let _ = result;
    }
}

#[cfg(not(target_os = "macos"))]
mod portable {
    use super::*;
    use notify_debouncer_mini::Debouncer;
    use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};

    /// Fallback for non-macOS builds: per-file events reduced to their
    /// parent folders.
    pub struct FolderWatcher {
        _debouncer: Debouncer<RecommendedWatcher>,
    }

    impl FolderWatcher {
        pub fn start(
            paths: &[PathBuf],
            latency: Duration,
            callback: impl Fn(FolderEvents) + Send + 'static,
        ) -> std::io::Result<Self> {
            let mut debouncer = notify_debouncer_mini::new_debouncer(
                latency,
                move |events: notify_debouncer_mini::DebounceEventResult| {
                    let mut batch = FolderEvents::default();
                    match events {
                        Ok(events) => {
                            for event in events {
                                let folder = if event.path.is_dir() {
                                    event.path
                                } else {
                                    event
                                        .path
                                        .parent()
                                        .map(Path::to_path_buf)
                                        .unwrap_or(event.path)
                                };
                                batch.folders.push(folder);
                            }
                        }
                        Err(_) => batch.rescan = true,
                    }
                    batch.folders.sort_unstable();
                    batch.folders.dedup();
                    callback(batch);
                },
            )
            .map_err(std::io::Error::other)?;
            for path in paths {
                debouncer
                    .watcher()
                    .watch(path, RecursiveMode::Recursive)
                    .map_err(std::io::Error::other)?;
            }
            Ok(Self {
                _debouncer: debouncer,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn reports_changed_folders_not_individual_files() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("busy")).unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let watcher =
            FolderWatcher::start(&[root.clone()], Duration::from_millis(200), move |events| {
                let _ = sender.send(events);
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        for index in 0..200 {
            std::fs::write(root.join("busy").join(format!("file-{index}.txt")), "x").unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut folders = Vec::new();
        let mut deliveries = 0;
        while Instant::now() < deadline {
            if let Ok(events) = receiver.recv_timeout(Duration::from_millis(600)) {
                deliveries += 1;
                folders.extend(events.folders);
            } else if !folders.is_empty() {
                break;
            }
        }
        drop(watcher);
        assert!(
            folders.iter().any(|folder| folder.ends_with("busy")),
            "folder-level event for the busy folder: {folders:?}"
        );
        assert!(
            folders.len() < 20,
            "200 file writes collapse into a handful of folder events, got {}",
            folders.len()
        );
        assert!(deliveries < 10, "coalesced deliveries, got {deliveries}");
    }

    #[test]
    fn heavy_bursts_are_delivered_at_most_once_per_window() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let watcher =
            FolderWatcher::start(&[root.clone()], Duration::from_millis(500), move |events| {
                let _ = sender.send(events);
            })
            .unwrap();
        let started = Instant::now();
        let mut round = 0;
        while started.elapsed() < Duration::from_secs(3) {
            let burst = root.join(format!("burst-{}", round % 2));
            let _ = std::fs::remove_dir_all(&burst);
            std::fs::create_dir(&burst).unwrap();
            for index in 0..3_000 {
                std::fs::write(burst.join(format!("b{index}.tmp")), "b").unwrap();
            }
            round += 1;
        }
        std::thread::sleep(Duration::from_millis(700));
        let elapsed = started.elapsed();
        drop(watcher);
        let deliveries = receiver.try_iter().count();
        // At most one delivery per window (plus the leading one); without the
        // coalescer FSEvents delivers about a hundred times a second here.
        let bound = (elapsed.as_secs_f64() / 0.5).ceil() as usize + 2;
        assert!(
            (1..=bound).contains(&deliveries),
            "{elapsed:?} of heavy bursts with a 500ms window allows {bound} deliveries, got {deliveries}"
        );
    }

    #[test]
    fn dropping_the_watcher_stops_delivery() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let watcher =
            FolderWatcher::start(&[root.clone()], Duration::from_millis(100), move |events| {
                let _ = sender.send(events);
            })
            .unwrap();
        drop(watcher);
        std::fs::write(root.join("after-drop.txt"), "x").unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(700)).is_err());
    }
}
