use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};

use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, Sender, unbounded};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::protocol::{Osc8Scanner, TerminalOutputSegment, TerminalProtocolState};
use crate::{
    CellSnapshot, TerminalCapabilityState, TerminalInput, TerminalMouseEncoding, TerminalMouseMode,
    encode_key_event, encode_mouse,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    OutputReady,
    TitleChanged(String),
    DirectoryChanged(PathBuf),
    CommandStarted(String),
    OscCommandStarted(Option<String>),
    CommandFinished {
        osc: bool,
        status: Option<i32>,
        elapsed: std::time::Duration,
        output: Option<crate::buffer::Span>,
    },
    Bell,
    Exited(String),
    Error(String),
}

#[derive(Clone, Debug)]
pub struct TerminalSpawnOptions {
    pub command: TerminalSpawnCommand,
    pub cwd: PathBuf,
    pub scrollback: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSpawnCommand {
    Shell(PathBuf),
    ShellWithOptions {
        shell: PathBuf,
        suggestions: bool,
        prompt_editing: bool,
    },
    Program {
        executable: PathBuf,
        args: Vec<OsString>,
        env: Vec<(OsString, OsString)>,
    },
}

#[derive(Clone, Debug)]
pub struct TerminalSnapshot {
    pub rows: u16,
    pub cols: u16,
    pub cells: Vec<CellSnapshot>,
    pub cursor: (u16, u16),
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,
    pub cursor_visible: bool,
    pub application_cursor: bool,
    pub bracketed_paste: bool,
    pub alternate_screen: bool,
    pub scrollback_offset: usize,
    pub mouse_mode: TerminalMouseMode,
    pub mouse_encoding: TerminalMouseEncoding,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalInteractionSnapshot {
    pub generation: u64,
    pub cursor_blink: bool,
    pub cursor_visible: bool,
    pub text_blink: bool,
    pub application_cursor: bool,
    pub bracketed_paste: bool,
    pub alternate_screen: bool,
    pub scrollback_offset: usize,
    pub mouse_mode: TerminalMouseMode,
    pub mouse_encoding: TerminalMouseEncoding,
    pub capability: TerminalCapabilityState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct TerminalPerformanceSnapshot {
    pub reader_chunks: u64,
    pub output_wakes: u64,
    pub engine_drains: u64,
    pub snapshot_builds: u64,
    pub scene_builds: u64,
    pub base_geometry_builds: u64,
    pub motion_messages: u64,
    pub motion_writes: u64,
}

#[derive(Debug, Default)]
pub struct TerminalPerformanceCounters {
    reader_chunks: AtomicU64,
    output_wakes: AtomicU64,
    engine_drains: AtomicU64,
    snapshot_builds: AtomicU64,
    scene_builds: AtomicU64,
    base_geometry_builds: AtomicU64,
    motion_messages: AtomicU64,
    motion_writes: AtomicU64,
}

impl TerminalPerformanceCounters {
    pub fn snapshot(&self) -> TerminalPerformanceSnapshot {
        TerminalPerformanceSnapshot {
            reader_chunks: self.reader_chunks.load(Ordering::Relaxed),
            output_wakes: self.output_wakes.load(Ordering::Relaxed),
            engine_drains: self.engine_drains.load(Ordering::Relaxed),
            snapshot_builds: self.snapshot_builds.load(Ordering::Relaxed),
            scene_builds: self.scene_builds.load(Ordering::Relaxed),
            base_geometry_builds: self.base_geometry_builds.load(Ordering::Relaxed),
            motion_messages: self.motion_messages.load(Ordering::Relaxed),
            motion_writes: self.motion_writes.load(Ordering::Relaxed),
        }
    }

    pub fn record_scene_build(&self) {
        self.scene_builds.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_base_geometry_build(&self) {
        self.base_geometry_builds.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_motion_message(&self) {
        self.motion_messages.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_motion_write(&self) {
        self.motion_writes.fetch_add(1, Ordering::Relaxed);
    }
}

impl TerminalSnapshot {
    pub fn cell(&self, row: u16, col: u16) -> Option<&CellSnapshot> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        self.cells
            .get(row as usize * self.cols as usize + col as usize)
    }

    pub fn plain_text(&self) -> String {
        let mut text = String::new();
        for row in 0..self.rows {
            let line_start = text.len();
            for col in 0..self.cols {
                if let Some(cell) = self.cell(row, col) {
                    text.push_str(&cell.text);
                }
            }
            while text.len() > line_start && text.ends_with(' ') {
                text.pop();
            }
            if row + 1 < self.rows {
                text.push('\n');
            }
        }
        text
    }
}

fn output_cursor(screen: &vt100::Screen) -> crate::buffer::Position {
    let (row, col) = screen.cursor_position();
    (screen.history_bounds().1 + u64::from(row), col)
}

fn span_until_cursor(
    screen: &vt100::Screen,
    start: crate::buffer::Position,
) -> Option<crate::buffer::Span> {
    let (row, col) = output_cursor(screen);
    if screen.alternate_screen() || (row, col) <= start {
        return None;
    }
    let end = if col > 0 {
        (row, col - 1)
    } else {
        (row - 1, screen.size().1 - 1)
    };
    Some(crate::buffer::Span {
        start,
        end,
        alternate: false,
    })
}

#[derive(Default)]
struct OscCommand {
    input: Option<crate::buffer::Position>,
    running: Option<(std::time::Instant, crate::buffer::Position)>,
    await_prompt: bool,
}

pub(crate) struct ShellCallbacks {
    bell: bool,
    events: Sender<TerminalEvent>,
    osc: OscCommand,
}

impl ShellCallbacks {
    fn new(events: Sender<TerminalEvent>) -> Self {
        Self {
            events,
            bell: false,
            osc: OscCommand::default(),
        }
    }

    fn finish(&mut self, screen: &vt100::Screen, status: Option<i32>) {
        if let Some((started, start)) = self.osc.running.take() {
            let _ = self.events.send(TerminalEvent::CommandFinished {
                osc: true,
                status,
                elapsed: started.elapsed(),
                output: span_until_cursor(screen, start),
            });
        }
    }
}

impl vt100::Callbacks for ShellCallbacks {
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.bell = true
    }
    fn visual_bell(&mut self, _: &mut vt100::Screen) {
        self.bell = true
    }

    // The parser calls us at the marker's exact cursor position, even when a
    // single PTY read contains several complete commands.
    fn unhandled_osc(&mut self, screen: &mut vt100::Screen, params: &[&[u8]]) {
        let [b"133", kind, args @ ..] = params else {
            return;
        };
        if screen.alternate_screen() {
            return;
        }
        match *kind {
            b"A" => {
                self.finish(screen, None);
                self.osc = OscCommand::default();
            }
            b"B" if self.osc.running.is_none() => {
                self.osc.await_prompt = false;
                self.osc.input = Some(output_cursor(screen));
            }
            b"C" if !self.osc.await_prompt && self.osc.running.is_none() => {
                // Only use visible input. Never interpret OSC options as command text.
                let label = self
                    .osc
                    .input
                    .take()
                    .and_then(|start| span_until_cursor(screen, start))
                    .filter(|span| {
                        (span.end.0 - span.start.0 + 1) * u64::from(screen.size().1) <= 16384
                    })
                    .and_then(|span| crate::buffer::text(screen, span))
                    .map(|text| text.trim_end().to_owned())
                    .filter(|text| {
                        !text.is_empty()
                            && text.len() <= 4096
                            && !text.chars().any(char::is_control)
                    });
                self.osc.running = Some((std::time::Instant::now(), output_cursor(screen)));
                let _ = self.events.send(TerminalEvent::OscCommandStarted(label));
            }
            b"D" => {
                self.osc.input = None;
                let status = args
                    .first()
                    .and_then(|bytes| std::str::from_utf8(bytes).ok())
                    .and_then(|value| value.parse::<u8>().ok())
                    .map(i32::from);
                self.finish(screen, status);
            }
            _ => {}
        }
    }
}

pub struct TerminalEngine {
    prompt_active: bool,
    command_start: Option<(std::time::Instant, crate::buffer::Position)>,
    pub(crate) parser: vt100::Parser<ShellCallbacks>,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    owner: Option<crate::shutdown::Owner>,
    output_rx: Receiver<Vec<u8>>,
    output_wake_pending: Arc<AtomicBool>,
    process_end_notified: Arc<AtomicBool>,
    event_rx: Receiver<TerminalEvent>,
    event_tx: Sender<TerminalEvent>,
    last_size: (u16, u16),
    cursor_shape: CursorShape,
    cursor_blink: bool,
    text_blink: bool,
    pub(crate) generation: u64,
    snapshot_cache: Option<Arc<TerminalSnapshot>>,
    performance: Arc<TerminalPerformanceCounters>,
    exited: bool,
    current_dir: PathBuf,
    marker_buffer: Vec<u8>,
    osc_buffer: Vec<u8>,
    protocol: TerminalProtocolState,
    osc8_scanner: Osc8Scanner,
    synchronized_dirty: bool,
    _shell_bootstrap: Option<ShellBootstrap>,
}

impl TerminalEngine {
    pub fn spawn(shell: &str, cwd: Option<&Path>, scrollback: usize) -> Result<Self> {
        let cwd = cwd
            .map(Path::to_path_buf)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        Self::spawn_with_options(TerminalSpawnOptions {
            command: TerminalSpawnCommand::Shell(PathBuf::from(shell)),
            cwd,
            scrollback,
        })
    }

    pub fn spawn_with_options(options: TerminalSpawnOptions) -> Result<Self> {
        let rows = 32;
        let cols = 120;
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("failed to open PTY")?;

        let (mut command, shell_bootstrap) =
            build_spawn_command(&options.command, &options.cwd, options.scrollback)?;
        configure_terminal_environment(&mut command);

        let (child, owner) = crate::shutdown::Owner::spawn_pty(
            || {
                pair.slave
                    .spawn_command(command)
                    .context("failed to spawn terminal process")
            },
            |child| child.process_id(),
        )?;
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .context("failed to clone PTY reader")?;
        let writer = pair
            .master
            .take_writer()
            .context("failed to acquire PTY writer")?;
        let (output_tx, output_rx) = unbounded();
        let (event_tx, event_rx) = unbounded();
        let reader_events = event_tx.clone();
        let output_wake_pending = Arc::new(AtomicBool::new(false));
        let reader_wake_pending = Arc::clone(&output_wake_pending);
        let process_end_notified = Arc::new(AtomicBool::new(false));
        let reader_process_end_notified = Arc::clone(&process_end_notified);
        let performance = Arc::new(TerminalPerformanceCounters::default());
        let reader_performance = Arc::clone(&performance);

        thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => {
                        notify_process_end(
                            &reader_process_end_notified,
                            &reader_events,
                            "Process exited",
                        );
                        break;
                    }
                    Ok(read) => {
                        reader_performance
                            .reader_chunks
                            .fetch_add(1, Ordering::Relaxed);
                        if output_tx.send(buffer[..read].to_vec()).is_err() {
                            break;
                        }
                        if claim_output_wake(&reader_wake_pending) {
                            reader_performance
                                .output_wakes
                                .fetch_add(1, Ordering::Relaxed);
                            let _ = reader_events.send(TerminalEvent::OutputReady);
                        }
                    }
                    Err(error) => {
                        if terminal_reader_reached_end(&error) {
                            notify_process_end(
                                &reader_process_end_notified,
                                &reader_events,
                                "Process exited",
                            );
                        } else {
                            let _ = reader_events.send(TerminalEvent::Error(error.to_string()));
                        }
                        break;
                    }
                }
            }
        });

        Ok(Self {
            command_start: None,
            parser: vt100::Parser::new_with_callbacks(
                rows,
                cols,
                options.scrollback,
                ShellCallbacks::new(event_tx.clone()),
            ),
            master: pair.master,
            writer,
            child,
            owner: Some(owner),
            output_rx,
            output_wake_pending,
            process_end_notified,
            event_rx,
            event_tx,
            last_size: (rows, cols),
            cursor_shape: CursorShape::Block,
            cursor_blink: true,
            text_blink: false,
            generation: 0,
            snapshot_cache: None,
            performance,
            exited: false,
            current_dir: options.cwd,
            marker_buffer: Vec::new(),
            osc_buffer: Vec::new(),
            protocol: TerminalProtocolState::default(),
            osc8_scanner: Osc8Scanner::default(),
            synchronized_dirty: false,
            _shell_bootstrap: shell_bootstrap,
            prompt_active: false,
        })
    }

    pub fn event_receiver(&self) -> Receiver<TerminalEvent> {
        self.event_rx.clone()
    }

    pub fn drain(&mut self) -> bool {
        self.performance
            .engine_drains
            .fetch_add(1, Ordering::Relaxed);
        let mut changed = false;
        loop {
            while let Ok(chunk) = self.output_rx.try_recv() {
                let (passthrough, markers) = extract_markers(&mut self.marker_buffer, &chunk);
                // A single PTY read can contain the prompt, multiple commands and their output.
                let mut offset = 0;
                for (at, marker) in markers {
                    self.process_output(&passthrough[offset..at]);
                    offset = at;
                    match marker {
                        ShellMarker::Cwd { cwd } => self.update_directory(PathBuf::from(cwd)),
                        ShellMarker::Prompt { id, cursor } => {
                            if self._shell_bootstrap.as_ref().is_some_and(|b| b.id == id) {
                                self.prompt_active = cursor >= 0;
                            }
                        }
                        ShellMarker::CommandStart { command } => {
                            self.prompt_active = false;
                            // Prefer native Zsh hooks until a nested shell emits a prompt.
                            self.parser.callbacks_mut().osc = OscCommand {
                                await_prompt: true,
                                ..Default::default()
                            };
                            self.command_start = Some((
                                std::time::Instant::now(),
                                output_cursor(self.parser.screen()),
                            ));
                            let _ = self.event_tx.send(TerminalEvent::CommandStarted(command));
                        }
                        ShellMarker::CommandFinish { status } => {
                            if let Some((started, start)) = self.command_start.take() {
                                self.parser.callbacks_mut().osc = OscCommand::default();
                                let output = span_until_cursor(self.parser.screen(), start);
                                let _ = self.event_tx.send(TerminalEvent::CommandFinished {
                                    osc: false,
                                    status: Some(status),
                                    elapsed: started.elapsed(),
                                    output,
                                });
                            }
                        }
                    }
                }
                self.process_output(&passthrough[offset..]);
                changed = true;
            }

            // Re-arm after draining. If bytes raced with the re-arm, either
            // this drain claims them or the reader has already scheduled the
            // one allowed follow-up wake.
            self.output_wake_pending.store(false, Ordering::Release);
            if self.output_rx.is_empty() {
                break;
            }
            if self
                .output_wake_pending
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                break;
            }
        }

        if std::mem::take(&mut self.parser.callbacks_mut().bell) {
            let _ = self.event_tx.send(TerminalEvent::Bell);
        }
        if !self.exited
            && let Ok(Some(status)) = self.child.try_wait()
        {
            self.owner.take();
            self.exited = true;
            let message = format!("Exited with {}", status.exit_code());
            notify_process_end(&self.process_end_notified, &self.event_tx, &message);
            changed = true;
        }

        let synchronized_timed_out = self
            .protocol
            .release_stuck_synchronized_output(std::time::Instant::now());
        if self.protocol.synchronized_output() {
            self.synchronized_dirty |= changed;
        } else if changed || self.synchronized_dirty || synchronized_timed_out {
            self.text_blink = screen_has_blinking_text(self.parser.screen());
            self.generation = self.generation.wrapping_add(1);
            self.synchronized_dirty = false;
        }
        changed
    }

    fn process_output(&mut self, passthrough: &[u8]) {
        if passthrough.is_empty() {
            return;
        }
        for metadata in scan_osc(&mut self.osc_buffer, passthrough) {
            match metadata {
                OscMetadata::Directory(cwd) => {
                    self.update_directory(cwd);
                }
                OscMetadata::Title(title) => {
                    let _ = self.event_tx.send(TerminalEvent::TitleChanged(title));
                }
            }
        }
        apply_decscusr(passthrough, &mut self.cursor_shape, &mut self.cursor_blink);
        for segment in self.osc8_scanner.process(passthrough) {
            match segment {
                TerminalOutputSegment::Data(data) => {
                    let cursor = self.parser.screen().reported_cursor_position();
                    let protocol_update = self.protocol.process(&data, cursor);
                    for response in protocol_update.responses {
                        if let Err(error) = self.write(&response) {
                            let _ = self.event_tx.send(TerminalEvent::Error(error.to_string()));
                        }
                    }
                    self.parser.process(&data);
                    self.protocol
                        .set_alternate_screen(self.parser.screen().alternate_screen());
                    self.parser
                        .screen_mut()
                        .set_hyperlink_id(self.protocol.active_hyperlink().map(|id| id.0));
                }
                TerminalOutputSegment::Hyperlink(uri) => {
                    let id = self.protocol.set_hyperlink(uri.as_deref());
                    self.parser.screen_mut().set_hyperlink_id(id.map(|id| id.0));
                }
            }
        }
    }
    pub fn editing_prompt(&self) -> bool {
        self.prompt_active
            && !self.parser.screen().alternate_screen()
            && self.parser.screen().scrollback() == 0
    }

    pub fn send(&mut self, input: TerminalInput) -> Result<()> {
        match input {
            TerminalInput::Text(text) => self.write(text.as_bytes()),
            TerminalInput::Key(event) => {
                if let Some(bytes) = encode_key_event(
                    &event,
                    self.protocol.keyboard_mode(),
                    self.parser.screen().application_cursor(),
                ) {
                    self.write(&bytes)?;
                }
                Ok(())
            }
            TerminalInput::Focus(focused) => {
                if let Some(report) = self.protocol.focus_report(focused) {
                    self.write(report)?;
                }
                Ok(())
            }
            TerminalInput::Paste(text) => {
                if self.parser.screen().bracketed_paste() {
                    self.write(b"\x1b[200~")?;
                    self.write(text.as_bytes())?;
                    self.write(b"\x1b[201~")
                } else {
                    self.write(text.as_bytes())
                }
            }
            TerminalInput::Resize {
                rows,
                cols,
                pixel_width,
                pixel_height,
            } => self.resize(rows, cols, pixel_width, pixel_height),
            TerminalInput::Scroll(delta) => {
                let current = self.parser.screen().scrollback() as i32;
                self.parser
                    .screen_mut()
                    .set_scrollback((current + delta).max(0) as usize);
                self.generation = self.generation.wrapping_add(1);
                Ok(())
            }
            TerminalInput::Mouse(event) => {
                let screen = self.parser.screen();
                let mode = terminal_mouse_mode(screen.mouse_protocol_mode());
                if mode.reports(event)
                    && let Some(bytes) = encode_mouse(
                        event,
                        terminal_mouse_encoding(screen.mouse_protocol_encoding()),
                    )
                {
                    self.write(&bytes)?;
                }
                Ok(())
            }
        }
    }

    pub fn snapshot(&self) -> TerminalSnapshot {
        snapshot_screen(
            self.parser.screen(),
            self.cursor_shape,
            self.cursor_blink,
            self.generation,
        )
    }

    pub fn snapshot_shared(&mut self) -> Arc<TerminalSnapshot> {
        if self
            .protocol
            .release_stuck_synchronized_output(std::time::Instant::now())
        {
            self.text_blink = screen_has_blinking_text(self.parser.screen());
            self.generation = self.generation.wrapping_add(1);
            self.synchronized_dirty = false;
        }
        if let Some(snapshot) = &self.snapshot_cache
            && snapshot.generation == self.generation
        {
            return Arc::clone(snapshot);
        }
        let snapshot = Arc::new(self.snapshot());
        self.performance
            .snapshot_builds
            .fetch_add(1, Ordering::Relaxed);
        self.snapshot_cache = Some(Arc::clone(&snapshot));
        snapshot
    }

    pub fn interaction_snapshot(&self) -> TerminalInteractionSnapshot {
        let screen = self.parser.screen();
        TerminalInteractionSnapshot {
            generation: self.generation,
            cursor_blink: self.cursor_blink,
            cursor_visible: !screen.hide_cursor(),
            text_blink: self.text_blink,
            application_cursor: screen.application_cursor(),
            bracketed_paste: screen.bracketed_paste(),
            alternate_screen: screen.alternate_screen(),
            scrollback_offset: screen.scrollback(),
            mouse_mode: terminal_mouse_mode(screen.mouse_protocol_mode()),
            mouse_encoding: terminal_mouse_encoding(screen.mouse_protocol_encoding()),
            capability: self.protocol.capability_state(),
        }
    }

    pub fn performance_counters(&self) -> Arc<TerminalPerformanceCounters> {
        Arc::clone(&self.performance)
    }

    pub fn working_directory(&self) -> &Path {
        &self.current_dir
    }

    pub fn hyperlink_uri(&self, id: crate::HyperlinkId) -> Option<String> {
        self.protocol.hyperlink_uri(id).map(str::to_owned)
    }

    fn update_directory(&mut self, cwd: PathBuf) {
        if cwd != self.current_dir {
            self.current_dir = cwd.clone();
            let _ = self.event_tx.send(TerminalEvent::DirectoryChanged(cwd));
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        if self.process_end_notified.load(Ordering::Acquire) {
            bail!("terminal process has exited");
        }
        self.writer
            .write_all(bytes)
            .context("failed to write to PTY")?;
        self.writer.flush().context("failed to flush PTY")
    }

    fn resize(&mut self, rows: u16, cols: u16, pixel_width: u16, pixel_height: u16) -> Result<()> {
        let rows = rows.max(1);
        let cols = cols.max(1);
        if self.last_size == (rows, cols) {
            return Ok(());
        }
        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width,
                pixel_height,
            })
            .context("failed to resize PTY")?;
        self.parser.screen_mut().set_size(rows, cols);
        self.last_size = (rows, cols);
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }
}

fn claim_output_wake(pending: &AtomicBool) -> bool {
    !pending.swap(true, Ordering::AcqRel)
}

fn notify_process_end(notified: &AtomicBool, events: &Sender<TerminalEvent>, message: &str) {
    if !notified.swap(true, Ordering::AcqRel) {
        let _ = events.send(TerminalEvent::Exited(message.to_owned()));
    }
}

fn terminal_reader_reached_end(error: &io::Error) -> bool {
    #[cfg(unix)]
    {
        // PTY masters conventionally return EIO after the final slave closes.
        error.raw_os_error() == Some(5)
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

fn snapshot_screen(
    screen: &vt100::Screen,
    cursor_shape: CursorShape,
    cursor_blink: bool,
    generation: u64,
) -> TerminalSnapshot {
    let (rows, cols) = screen.size();
    let mut cells = Vec::with_capacity(rows as usize * cols as usize);
    for row in 0..rows {
        for col in 0..cols {
            cells.push(CellSnapshot::from_cell(screen.cell(row, col)));
        }
    }
    let live_cursor = screen.cursor_position();
    let cursor = cursor_position_in_viewport(live_cursor, screen.scrollback(), rows)
        .unwrap_or((rows, live_cursor.1));
    TerminalSnapshot {
        rows,
        cols,
        cells,
        cursor,
        cursor_shape,
        cursor_blink,
        cursor_visible: !screen.hide_cursor(),
        application_cursor: screen.application_cursor(),
        bracketed_paste: screen.bracketed_paste(),
        alternate_screen: screen.alternate_screen(),
        scrollback_offset: screen.scrollback(),
        mouse_mode: terminal_mouse_mode(screen.mouse_protocol_mode()),
        mouse_encoding: terminal_mouse_encoding(screen.mouse_protocol_encoding()),
        generation,
    }
}

fn screen_has_blinking_text(screen: &vt100::Screen) -> bool {
    let (rows, cols) = screen.size();
    (0..rows).any(|row| {
        (0..cols).any(|col| {
            screen
                .cell(row, col)
                .is_some_and(|cell| cell.blink() && cell.has_contents() && !cell.invisible())
        })
    })
}

fn terminal_mouse_mode(mode: vt100::MouseProtocolMode) -> TerminalMouseMode {
    match mode {
        vt100::MouseProtocolMode::None => TerminalMouseMode::Disabled,
        vt100::MouseProtocolMode::Press => TerminalMouseMode::Press,
        vt100::MouseProtocolMode::PressRelease => TerminalMouseMode::PressRelease,
        vt100::MouseProtocolMode::ButtonMotion => TerminalMouseMode::ButtonMotion,
        vt100::MouseProtocolMode::AnyMotion => TerminalMouseMode::AnyMotion,
    }
}

fn terminal_mouse_encoding(encoding: vt100::MouseProtocolEncoding) -> TerminalMouseEncoding {
    match encoding {
        vt100::MouseProtocolEncoding::Default => TerminalMouseEncoding::Default,
        vt100::MouseProtocolEncoding::Utf8 => TerminalMouseEncoding::Utf8,
        vt100::MouseProtocolEncoding::Sgr => TerminalMouseEncoding::Sgr,
    }
}

fn cursor_position_in_viewport(
    cursor: (u16, u16),
    scrollback_offset: usize,
    viewport_rows: u16,
) -> Option<(u16, u16)> {
    let row = usize::from(cursor.0).saturating_add(scrollback_offset);
    (row < usize::from(viewport_rows)).then_some((row as u16, cursor.1))
}

impl Drop for TerminalEngine {
    fn drop(&mut self) {
        self.owner.take();
        // portable-pty sends SIGHUP to the raw PID before checking whether
        // the child has exited. Never signal a PID we have already reaped.
        if !self.exited && matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum ShellMarker {
    Prompt {
        id: String,
        cursor: i32,
    },
    Cwd {
        cwd: String,
    },
    CommandStart {
        command: String,
    },
    CommandFinish {
        #[serde(default)]
        status: i32,
    },
}

fn extract_markers(buffer: &mut Vec<u8>, bytes: &[u8]) -> (Vec<u8>, Vec<(usize, ShellMarker)>) {
    buffer.extend_from_slice(bytes);
    let mut passthrough = Vec::new();
    let mut markers = Vec::new();

    loop {
        let Some(start) = buffer.iter().position(|byte| *byte == 0x1f) else {
            passthrough.append(buffer);
            break;
        };
        passthrough.extend_from_slice(&buffer[..start]);
        let Some(relative_end) = buffer[start + 1..].iter().position(|byte| *byte == 0x1f) else {
            buffer.drain(..start);
            break;
        };
        let end = start + 1 + relative_end;
        let payload = buffer[start + 1..end].to_vec();
        buffer.drain(..=end);
        if let Ok(marker) = serde_json::from_slice::<ShellMarker>(&payload) {
            markers.push((passthrough.len(), marker));
        }
    }

    (passthrough, markers)
}

enum OscMetadata {
    Directory(PathBuf),
    Title(String),
}

fn scan_osc(buffer: &mut Vec<u8>, bytes: &[u8]) -> Vec<OscMetadata> {
    const MAX_METADATA_BUFFER: usize = 4096;
    buffer.extend_from_slice(bytes);
    if buffer.len() > MAX_METADATA_BUFFER {
        let keep_from = buffer.len() - MAX_METADATA_BUFFER;
        buffer.drain(..keep_from);
    }

    let mut metadata = Vec::new();
    let mut consumed = 0;
    while let Some(relative_start) = find_bytes(&buffer[consumed..], b"\x1b]") {
        let start = consumed + relative_start;
        let body_start = start + 2;
        let Some((end, terminator_len)) = find_osc_end(&buffer[body_start..]) else {
            if start > 0 {
                buffer.drain(..start);
            }
            return metadata;
        };
        let body_end = body_start + end;
        if let Some(value) = parse_osc_metadata(&buffer[body_start..body_end]) {
            metadata.push(value);
        }
        consumed = body_end + terminator_len;
    }
    buffer.clear();
    metadata
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn find_osc_end(bytes: &[u8]) -> Option<(usize, usize)> {
    for index in 0..bytes.len() {
        if bytes[index] == 0x07 {
            return Some((index, 1));
        }
        if bytes[index] == 0x1b && bytes.get(index + 1) == Some(&b'\\') {
            return Some((index, 2));
        }
    }
    None
}

fn parse_osc_metadata(body: &[u8]) -> Option<OscMetadata> {
    let body = std::str::from_utf8(body).ok()?;
    let (command, value) = body.split_once(';')?;
    match command {
        "0" | "2" => Some(OscMetadata::Title(value.to_owned())),
        "7" => parse_osc7_path(value).map(OscMetadata::Directory),
        _ => None,
    }
}

fn parse_osc7_path(value: &str) -> Option<PathBuf> {
    let path = value.strip_prefix("file://")?;
    let path = path.find('/').map(|index| &path[index..]).unwrap_or("/");
    Some(PathBuf::from(percent_decode(path)))
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            decoded.push(high * 16 + low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn build_shell_command(shell: &str, cwd: &Path) -> CommandBuilder {
    let mut command = CommandBuilder::new(shell);
    command.cwd(cwd);
    command.arg("-l");
    command
}

fn build_spawn_command(
    command: &TerminalSpawnCommand,
    cwd: &Path,
    scrollback: usize,
) -> Result<(CommandBuilder, Option<ShellBootstrap>)> {
    match command {
        TerminalSpawnCommand::Shell(shell)
        | TerminalSpawnCommand::ShellWithOptions { shell, .. } => {
            let shell = shell.to_string_lossy();
            if shell_name(&shell).contains("zsh") {
                let bootstrap = ShellBootstrap::create(scrollback)?;
                if let TerminalSpawnCommand::ShellWithOptions {
                    suggestions,
                    prompt_editing,
                    ..
                } = command
                {
                    if *suggestions {
                        bootstrap.enable_suggestions()?;
                    }
                    if *prompt_editing {
                        bootstrap.enable_prompt()?;
                    }
                }
                let command = build_zsh_command(&shell, cwd, &bootstrap);
                Ok((command, Some(bootstrap)))
            } else {
                Ok((build_shell_command(&shell, cwd), None))
            }
        }
        TerminalSpawnCommand::Program {
            executable,
            args,
            env,
        } => {
            let mut command = CommandBuilder::new(executable);
            command.cwd(cwd);
            command.env("PWD", cwd);
            command.args(args);
            for (key, value) in env {
                command.env(key, value);
            }
            Ok((command, None))
        }
    }
}

fn build_zsh_command(shell: &str, cwd: &Path, bootstrap: &ShellBootstrap) -> CommandBuilder {
    let mut command = CommandBuilder::new(shell);
    command.cwd(cwd);
    command.arg("-i");
    command.arg("-l");
    command.env("ZDOTDIR", &bootstrap.zdotdir);
    command
}

fn configure_terminal_environment(command: &mut CommandBuilder) {
    // The embedding application may intentionally disable color in its own
    // logs. That policy must not leak into interactive PTY sessions, where it
    // causes color-aware TUIs to ignore the capabilities advertised below.
    command.env_remove("NO_COLOR");
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    #[cfg(feature = "official-branding")]
    command.env("TERM_PROGRAM", "UltraTerminal");
    #[cfg(not(feature = "official-branding"))]
    command.env("TERM_PROGRAM", "TerminalWorkspace");
    command.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
}

fn shell_name(shell: &str) -> String {
    Path::new(shell)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(shell)
        .to_owned()
}

struct ShellBootstrap {
    id: String,
    zdotdir: PathBuf,
}

impl ShellBootstrap {
    fn create(scrollback: usize) -> Result<Self> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let original_zdotdir = std::env::var_os("ZDOTDIR");
        Self::create_for_environment(&home, original_zdotdir.as_deref(), scrollback)
    }

    fn enable_prompt(&self) -> Result<()> {
        fs::OpenOptions::new()
            .append(true)
            .open(self.zdotdir.join(".zshrc"))?
            .write_all(
                include_str!("prompt.zsh")
                    .replace("__ID__", &self.id)
                    .as_bytes(),
            )?;
        Ok(())
    }
    fn enable_suggestions(&self) -> Result<()> {
        // Load only the explicitly opted-in Homebrew plugin after user startup.
        // Don't alter dotfiles, look in the current project or load the plugin twice.
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(self.zdotdir.join(".zshrc"))?;
        file.write_all(br#"
if (( ! $+functions[_zsh_autosuggest_start] )) && [[ -r /opt/homebrew/share/zsh-autosuggestions/zsh-autosuggestions.zsh ]]; then
  source /opt/homebrew/share/zsh-autosuggestions/zsh-autosuggestions.zsh
fi
"#)?;
        Ok(())
    }
    fn create_for_environment(
        home: &Path,
        original_zdotdir: Option<&OsStr>,
        scrollback: usize,
    ) -> Result<Self> {
        let root = std::env::temp_dir()
            .join("ultra-terminal")
            .join("zsh-cwd")
            .join(format!("{}-{}", std::process::id(), unique_suffix()));
        fs::create_dir_all(&root).context("failed to create zsh bootstrap directory")?;
        let integration_path = root.join("ultra-terminal.zsh");
        fs::write(&integration_path, integration_script(scrollback, &root))
            .context("failed to write zsh integration")?;
        let user_zdotdir = original_zdotdir
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.to_path_buf());
        for file in [".zshenv", ".zprofile", ".zlogin"] {
            fs::write(
                root.join(file),
                conditional_source(&user_zdotdir.join(file)),
            )?;
        }
        fs::write(
            root.join(".zshrc"),
            format!(
                "{}source {}\n{}",
                conditional_source(&user_zdotdir.join(".zshrc")),
                shell_quote(&integration_path),
                restore_zdotdir_script(&root, original_zdotdir),
            ),
        )?;
        Ok(Self {
            zdotdir: root,
            id: uuid::Uuid::new_v4().simple().to_string(),
        })
    }
}

impl Drop for ShellBootstrap {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.zdotdir);
    }
}

fn conditional_source(path: &Path) -> String {
    let path = shell_quote(path);
    format!("if [[ -f {path} ]]; then\n  source {path}\nfi\n")
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn restore_zdotdir_script(bootstrap_zdotdir: &Path, original_zdotdir: Option<&OsStr>) -> String {
    let restoration = original_zdotdir.map_or_else(
        || "  unset ZDOTDIR\n".to_owned(),
        |value| format!("  export ZDOTDIR={}\n", shell_quote(Path::new(value))),
    );
    format!(
        "if [[ \"${{ZDOTDIR-}}\" == {} ]]; then\n{restoration}fi\n",
        shell_quote(bootstrap_zdotdir)
    )
}

fn integration_script(scrollback: usize, bootstrap_zdotdir: &Path) -> String {
    const HISTORY_LIMIT_PLACEHOLDER: &str = "__ULTRA_ZSH_HISTORY_LIMIT__";
    const BOOTSTRAP_HISTORY_PLACEHOLDER: &str = "__ULTRA_ZSH_BOOTSTRAP_HISTORY__";
    let history_limit = scrollback.clamp(1_000, 200_000);
    r#"
autoload -Uz add-zsh-hook
# macOS derives its system history default from ZDOTDIR. Ultra Terminal uses a
# temporary ZDOTDIR for startup integration, so that exact system default is
# ephemeral and must be treated like an unset HISTFILE. User paths remain
# authoritative because they no longer point at the bootstrap directory.
if [[ -z ${HISTFILE-} || "$HISTFILE" == __ULTRA_ZSH_BOOTSTRAP_HISTORY__ ]]; then
  HISTFILE="$HOME/.zsh_history"
  HISTSIZE=__ULTRA_ZSH_HISTORY_LIMIT__
  SAVEHIST=__ULTRA_ZSH_HISTORY_LIMIT__
fi
if [[ -n ${HISTFILE-} && -r "$HISTFILE" ]]; then
  builtin fc -RI "$HISTFILE" 2>/dev/null || true
fi
if ! [[ -o SHARE_HISTORY || -o INC_APPEND_HISTORY || -o INC_APPEND_HISTORY_TIME ]]; then
  setopt INC_APPEND_HISTORY
fi
ut_iced_json_escape() {
  local value="$1"
  value=${value//\\/\\\\}
  value=${value//\"/\\\"}
  value=${value//$'\n'/\\n}
  value=${value//$'\r'/\\r}
  value=${value//$'\t'/\\t}
  print -r -- "$value"
}
ut_iced_emit_cwd() {
  local cwd
  cwd=$(ut_iced_json_escape "$PWD")
  print -rn -- $'\x1f'"{\"event\":\"cwd\",\"cwd\":\"${cwd}\"}"$'\x1f'
}
ut_iced_emit_command_start() {
  local command
  command=$(ut_iced_json_escape "$1")
  print -rn -- $'\x1f'"{\"event\":\"command_start\",\"command\":\"${command}\"}"$'\x1f'
}
ut_iced_emit_command_finish() {
  print -rn -- $'\x1f''{"event":"command_finish","status":'"$?"'}'$'\x1f'
}
ut_iced_emit_cwd
add-zsh-hook chpwd ut_iced_emit_cwd
add-zsh-hook preexec ut_iced_emit_command_start
add-zsh-hook precmd ut_iced_emit_command_finish
add-zsh-hook precmd ut_iced_emit_cwd
add-zsh-hook periodic ut_iced_emit_cwd
PERIOD=5
"#
    .replace(HISTORY_LIMIT_PLACEHOLDER, &history_limit.to_string())
    .replace(
        BOOTSTRAP_HISTORY_PLACEHOLDER,
        &shell_quote(&bootstrap_zdotdir.join(".zsh_history")),
    )
}

pub fn apply_decscusr(data: &[u8], shape: &mut CursorShape, blink: &mut bool) {
    let mut index = 0;
    while index + 3 < data.len() {
        if data[index] == 0x1b && data[index + 1] == b'[' {
            let start = index + 2;
            let mut end = start;
            while end < data.len()
                && (data[end].is_ascii_digit() || data[end] == b';' || data[end] == b' ')
            {
                end += 1;
            }
            if end < data.len() && data[end] == b'q' && end > start && data[end - 1] == b' ' {
                let value = data[start..end - 1].iter().fold(0_u8, |value, byte| {
                    if byte.is_ascii_digit() {
                        value.wrapping_mul(10).wrapping_add(byte - b'0')
                    } else {
                        value
                    }
                });
                match value {
                    0 | 1 => (*shape, *blink) = (CursorShape::Block, true),
                    2 => (*shape, *blink) = (CursorShape::Block, false),
                    3 => (*shape, *blink) = (CursorShape::Underline, true),
                    4 => (*shape, *blink) = (CursorShape::Underline, false),
                    5 => (*shape, *blink) = (CursorShape::Bar, true),
                    6 => (*shape, *blink) = (CursorShape::Bar, false),
                    _ => {}
                }
                index = end + 1;
                continue;
            }
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TerminalColor, TerminalTheme, build_scene};

    #[cfg(target_os = "macos")]
    const ZSH_TEST_PROMPT: &str = "UT5D> ";

    #[cfg(target_os = "macos")]
    struct ZshTestHome {
        path: PathBuf,
    }

    #[cfg(target_os = "macos")]
    impl ZshTestHome {
        fn new(zshrc: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "ultra-terminal-zsh-history-test-{}-{}",
                std::process::id(),
                unique_suffix()
            ));
            fs::create_dir_all(&path).unwrap();
            fs::write(
                path.join(".zshrc"),
                format!(
                    "PROMPT={}\n{zshrc}\n",
                    shell_quote(Path::new(ZSH_TEST_PROMPT))
                ),
            )
            .unwrap();
            Self { path }
        }

        fn history(&self) -> String {
            String::from_utf8_lossy(&fs::read(self.path.join(".zsh_history")).unwrap()).into_owned()
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for ZshTestHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[cfg(target_os = "macos")]
    struct ZshTestPty {
        _bootstrap: ShellBootstrap,
        _master: Box<dyn MasterPty + Send>,
        writer: Box<dyn Write + Send>,
        child: Box<dyn portable_pty::Child + Send + Sync>,
        output_rx: Receiver<Vec<u8>>,
        output: Vec<u8>,
    }

    #[cfg(target_os = "macos")]
    impl ZshTestPty {
        fn spawn(home: &Path, scrollback: usize) -> Self {
            Self::spawn_with_zdotdir(home, None, scrollback)
        }

        fn spawn_with_zdotdir(
            home: &Path,
            original_zdotdir: Option<&Path>,
            scrollback: usize,
        ) -> Self {
            let bootstrap = ShellBootstrap::create_for_environment(
                home,
                original_zdotdir.map(Path::as_os_str),
                scrollback,
            )
            .unwrap();
            if home.join("enable-prompt").exists() {
                bootstrap.enable_prompt().unwrap();
            }
            let mut command = build_zsh_command("/bin/zsh", home, &bootstrap);
            command.env("HOME", home);
            configure_terminal_environment(&mut command);
            let pair = native_pty_system()
                .openpty(PtySize {
                    rows: 24,
                    cols: 320,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .unwrap();
            let child = pair.slave.spawn_command(command).unwrap();
            drop(pair.slave);
            let mut reader = pair.master.try_clone_reader().unwrap();
            let writer = pair.master.take_writer().unwrap();
            let (output_tx, output_rx) = unbounded();
            thread::spawn(move || {
                let mut buffer = [0_u8; 4096];
                while let Ok(read) = reader.read(&mut buffer) {
                    if read == 0 || output_tx.send(buffer[..read].to_vec()).is_err() {
                        break;
                    }
                }
            });
            let mut terminal = Self {
                _bootstrap: bootstrap,
                _master: pair.master,
                writer,
                child,
                output_rx,
                output: Vec::new(),
            };
            terminal.wait_for_after(0, ZSH_TEST_PROMPT);
            terminal
        }

        fn output_checkpoint(&self) -> usize {
            self.output.len()
        }

        fn send(&mut self, bytes: &[u8]) {
            self.writer.write_all(bytes).unwrap();
            self.writer.flush().unwrap();
        }

        fn run_line(&mut self, command: &str) -> String {
            let checkpoint = self.output_checkpoint();
            self.send(command.as_bytes());
            self.send(b"\r");
            self.wait_for_after(checkpoint, "\"event\":\"command_finish\"")
        }

        fn wait_for_after(&mut self, checkpoint: usize, needle: &str) -> String {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let visible = String::from_utf8_lossy(&self.output[checkpoint..]);
                if visible.contains(needle) {
                    return visible.into_owned();
                }
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                assert!(!remaining.is_zero(), "timed out waiting for Zsh output");
                let chunk = self
                    .output_rx
                    .recv_timeout(remaining)
                    .expect("Zsh PTY closed before expected output");
                self.output.extend_from_slice(&chunk);
            }
        }

        fn stop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for ZshTestPty {
        fn drop(&mut self) {
            self.stop();
        }
    }

    #[test]
    fn snapshot_projects_terminal_mouse_modes_and_encoding() {
        let mut parser = vt100::Parser::new(8, 16, 100);
        let snapshot =
            |parser: &vt100::Parser| snapshot_screen(parser.screen(), CursorShape::Block, false, 0);

        parser.process(b"\x1b[?9h");
        assert_eq!(snapshot(&parser).mouse_mode, TerminalMouseMode::Press);
        parser.process(b"\x1b[?9l\x1b[?1000h");
        assert_eq!(
            snapshot(&parser).mouse_mode,
            TerminalMouseMode::PressRelease
        );
        parser.process(b"\x1b[?1000l\x1b[?1002h");
        assert_eq!(
            snapshot(&parser).mouse_mode,
            TerminalMouseMode::ButtonMotion
        );
        parser.process(b"\x1b[?1002l\x1b[?1003h\x1b[?1005h");
        assert_eq!(snapshot(&parser).mouse_mode, TerminalMouseMode::AnyMotion);
        assert_eq!(
            snapshot(&parser).mouse_encoding,
            TerminalMouseEncoding::Utf8
        );
        parser.process(b"\x1b[?1005l\x1b[?1006h");
        assert_eq!(snapshot(&parser).mouse_encoding, TerminalMouseEncoding::Sgr);
        parser.process(b"\x1b[?1003l\x1b[?1006l");
        assert_eq!(snapshot(&parser).mouse_mode, TerminalMouseMode::Disabled);
        assert_eq!(
            snapshot(&parser).mouse_encoding,
            TerminalMouseEncoding::Default
        );
    }

    #[test]
    fn snapshot_exposes_alternate_screen_and_scrollback_offset() {
        let mut parser = vt100::Parser::new(2, 8, 10);
        parser.process(b"one\r\ntwo\r\nthree\r\n");
        parser.screen_mut().set_scrollback(1);
        let normal = snapshot_screen(parser.screen(), CursorShape::Block, false, 0);
        assert_eq!(normal.scrollback_offset, 1);
        assert!(!normal.alternate_screen);

        parser.process(b"\x1b[?1049h");
        let alternate = snapshot_screen(parser.screen(), CursorShape::Block, false, 0);
        assert!(alternate.alternate_screen);
    }

    #[test]
    fn alternate_screens_restore_main_content_and_cursor_while_origin_reports_relative_rows() {
        let mut parser = vt100::Parser::new(8, 12, 10);
        parser.process(b"main\x1b[2;3H");
        let main_cursor = parser.screen().cursor_position();

        parser.process(b"\x1b[?1049halt\x1b[6;7H\x1b[?1049l");
        assert!(!parser.screen().alternate_screen());
        assert!(parser.screen().contents().contains("main"));
        assert_eq!(parser.screen().cursor_position(), main_cursor);

        parser.process(b"\x1b[?1047halt-1047\x1b[?1047l");
        assert!(!parser.screen().alternate_screen());
        assert!(parser.screen().contents().contains("main"));

        parser.process(b"\x1b[3;6r\x1b[?6h\x1b[2;4H");
        assert_eq!(parser.screen().cursor_position(), (3, 3));
        assert_eq!(parser.screen().reported_cursor_position(), (1, 3));
    }

    #[test]
    fn decscusr_maps_all_cursor_shapes() {
        let cases = [
            (1, CursorShape::Block, true),
            (2, CursorShape::Block, false),
            (3, CursorShape::Underline, true),
            (4, CursorShape::Underline, false),
            (5, CursorShape::Bar, true),
            (6, CursorShape::Bar, false),
        ];
        for (value, expected_shape, expected_blink) in cases {
            let mut shape = CursorShape::Block;
            let mut blink = true;
            apply_decscusr(format!("\x1b[{value} q").as_bytes(), &mut shape, &mut blink);
            assert_eq!((shape, blink), (expected_shape, expected_blink));
        }
    }

    #[test]
    fn snapshots_ansi_truecolor_wide_and_combining_cells() {
        let mut parser = vt100::Parser::new(3, 16, 0);
        parser.process(b"\x1b[31mR\x1b[38;2;1;2;3mT\x1b[0m");
        parser.process("界e\u{301}".as_bytes());
        let snapshot = snapshot_screen(parser.screen(), CursorShape::Block, true, 7);
        assert_eq!(
            snapshot.cell(0, 0).unwrap().foreground,
            TerminalColor::Indexed(1)
        );
        assert_eq!(
            snapshot.cell(0, 1).unwrap().foreground,
            TerminalColor::Rgb(crate::Rgb(1, 2, 3))
        );
        assert!(snapshot.cell(0, 2).unwrap().wide);
        assert!(snapshot.cell(0, 3).unwrap().wide_continuation);
        assert_eq!(snapshot.cell(0, 4).unwrap().text, "e\u{301}");
        let scene = build_scene(&snapshot, &TerminalTheme::catppuccin_frappe(), 8.0, 16.0);
        assert_eq!(scene.width, 128.0);
        assert!(!scene.runs.is_empty());
    }

    #[test]
    fn snapshots_dec_graphics_extended_styles_and_exact_resets() {
        let mut parser = vt100::Parser::new(3, 40, 0);
        parser.process(b"\x1b(0lqk\x1b(B ");
        parser.process(b"\x1b[1;2;3;4:3;5;8;9;58;2;10;20;30mX\x1b[22;23;24;25;28;29;59mN");
        let snapshot = snapshot_screen(parser.screen(), CursorShape::Block, true, 9);
        assert_eq!(snapshot.cell(0, 0).unwrap().text, "┌");
        assert_eq!(snapshot.cell(0, 1).unwrap().text, "─");
        assert_eq!(snapshot.cell(0, 2).unwrap().text, "┐");
        let styled = snapshot.cell(0, 4).unwrap();
        assert!(styled.bold && styled.dim && styled.italic);
        assert_eq!(styled.underline_style, crate::UnderlineStyle::Curly);
        assert_eq!(
            styled.underline_color,
            TerminalColor::Rgb(crate::Rgb(10, 20, 30))
        );
        assert!(styled.blink && styled.invisible && styled.strikethrough);
        let reset = snapshot.cell(0, 5).unwrap();
        assert!(!reset.bold && !reset.dim && !reset.italic);
        assert_eq!(reset.underline_style, crate::UnderlineStyle::None);
        assert!(!reset.blink && !reset.invisible && !reset.strikethrough);
    }

    #[test]
    fn cursor_visibility_and_representative_unicode_occupancy_are_projected() {
        let mut parser = vt100::Parser::new(3, 40, 0);
        parser.process("e\u{301} 日本 ✈️ 👍🏽 🇺🇸 👩‍💻".as_bytes());
        let visible = snapshot_screen(parser.screen(), CursorShape::Block, true, 1);
        assert_eq!(visible.cell(0, 0).unwrap().text, "e\u{301}");
        for cluster in ["✈️", "👍🏽", "🇺🇸", "👩‍💻"] {
            let index = visible
                .cells
                .iter()
                .position(|cell| cell.text == cluster)
                .unwrap_or_else(|| panic!("missing representative cluster {cluster}"));
            assert!(visible.cells[index].wide, "{cluster} must occupy two cells");
            assert!(
                visible.cells[index + 1].wide_continuation,
                "{cluster} must reserve its continuation cell"
            );
        }
        parser.process(b"\x1b[?25l");
        assert!(!snapshot_screen(parser.screen(), CursorShape::Block, true, 2).cursor_visible);
        parser.process(b"\x1b[?25h");
        assert!(snapshot_screen(parser.screen(), CursorShape::Block, true, 3).cursor_visible);
    }

    #[test]
    fn scrollback_moves_the_cursor_with_live_content_until_it_leaves_the_viewport() {
        assert_eq!(cursor_position_in_viewport((2, 7), 0, 6), Some((2, 7)));
        assert_eq!(cursor_position_in_viewport((2, 7), 2, 6), Some((4, 7)));
        assert_eq!(cursor_position_in_viewport((2, 7), 4, 6), None);
        assert_eq!(cursor_position_in_viewport((2, 7), usize::MAX, 6), None);
    }

    #[test]
    fn real_engine_resizes_snapshot() {
        let mut engine = TerminalEngine::spawn("/bin/sh", None, 100).unwrap();
        engine
            .send(TerminalInput::Resize {
                rows: 20,
                cols: 80,
                pixel_width: 640,
                pixel_height: 320,
            })
            .unwrap();
        let snapshot = engine.snapshot();
        assert_eq!((snapshot.rows, snapshot.cols), (20, 80));
    }

    #[test]
    fn shared_snapshots_are_reused_until_generation_changes() {
        let mut engine = TerminalEngine::spawn("/bin/sh", None, 100).unwrap();
        let first = engine.snapshot_shared();
        let second = engine.snapshot_shared();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(engine.performance_counters().snapshot().snapshot_builds, 1);

        engine
            .send(TerminalInput::Resize {
                rows: 20,
                cols: 80,
                pixel_width: 640,
                pixel_height: 320,
            })
            .unwrap();
        let resized = engine.snapshot_shared();
        assert!(!Arc::ptr_eq(&first, &resized));
        assert_eq!(engine.performance_counters().snapshot().snapshot_builds, 2);
    }

    #[test]
    fn snapshot_plain_text_trims_cell_padding_but_preserves_lines() {
        let mut parser = vt100::Parser::new(2, 8, 0);
        parser.process(b"agy\r\n--ok");
        let snapshot = snapshot_screen(parser.screen(), CursorShape::Block, false, 0);
        assert_eq!(snapshot.plain_text(), "agy\n--ok");
    }

    #[test]
    fn blinking_text_detection_tracks_visible_glyphs_only() {
        let mut parser = vt100::Parser::new(2, 12, 0);
        parser.process(b"\x1b[5mblink\x1b[25m");
        assert!(screen_has_blinking_text(parser.screen()));

        parser.process(b"\r\x1b[8;5mblink\x1b[28;25m");
        assert!(!screen_has_blinking_text(parser.screen()));
    }

    #[test]
    fn interaction_policy_does_not_build_a_cell_snapshot() {
        let engine = TerminalEngine::spawn("/bin/sh", None, 100).unwrap();
        let interaction = engine.interaction_snapshot();
        assert_eq!(interaction.generation, 0);
        assert_eq!(engine.performance_counters().snapshot().snapshot_builds, 0);
    }

    #[test]
    fn output_wake_gate_allows_only_one_pending_wake() {
        let pending = AtomicBool::new(false);
        assert!(claim_output_wake(&pending));
        assert!(!claim_output_wake(&pending));
        assert!(!claim_output_wake(&pending));
        pending.store(false, Ordering::Release);
        assert!(claim_output_wake(&pending));
    }

    #[test]
    fn terminal_environment_advertises_color_without_inheriting_no_color() {
        let mut command = CommandBuilder::new("/bin/sh");
        command.env("NO_COLOR", "1");

        configure_terminal_environment(&mut command);

        assert!(command.get_env("NO_COLOR").is_none());
        assert_eq!(command.get_env("TERM"), Some(OsStr::new("xterm-256color")));
        assert_eq!(command.get_env("COLORTERM"), Some(OsStr::new("truecolor")));
        assert_eq!(
            command.get_env("TERM_PROGRAM"),
            Some(OsStr::new(if cfg!(feature = "official-branding") {
                "UltraTerminal"
            } else {
                "TerminalWorkspace"
            }))
        );
        assert_eq!(
            command.get_env("TERM_PROGRAM_VERSION"),
            Some(OsStr::new(env!("CARGO_PKG_VERSION")))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn prompt_widgets_move_undo_and_insert_newlines_without_executing() {
        let home = ZshTestHome::new("bindkey -e");
        fs::write(home.path.join("enable-prompt"), "").unwrap();
        let mut shell = ZshTestPty::spawn(&home.path, 100);
        shell.send(b"echo yes");
        shell.wait_for_after(0, r#""cursor":8"#);
        shell.send(b"\x1b[9116~");
        shell.wait_for_after(0, r#""cursor":0"#);
        shell.send(b"\x1b[9117~\x1b[9113~");
        let progress = shell.wait_for_after(0, r#""cursor":9"#);
        assert!(!progress.contains("command_start"));
        let from = shell.output_checkpoint();
        shell.send(b"\x1b[9114~");
        shell.wait_for_after(from, r#""cursor":8"#);
        let out = shell.run_line("");
        assert!(out.contains(r#""command":"echo yes""#));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_history_bootstrap_supplies_bounded_defaults_and_one_import() {
        let bootstrap = Path::new("/tmp/ultra-bootstrap");
        let minimum = integration_script(12, bootstrap);
        assert!(minimum.contains("HISTFILE=\"$HOME/.zsh_history\""));
        assert!(minimum.contains("\"$HISTFILE\" == '/tmp/ultra-bootstrap/.zsh_history'"));
        assert!(minimum.contains("HISTSIZE=1000"));
        assert!(minimum.contains("SAVEHIST=1000"));
        assert_eq!(minimum.matches("builtin fc -RI").count(), 1);
        assert!(minimum.contains("setopt INC_APPEND_HISTORY"));
        assert!(minimum.contains("-o SHARE_HISTORY"));
        assert!(minimum.contains("-o INC_APPEND_HISTORY_TIME"));

        let maximum = integration_script(999_999, bootstrap);
        assert!(maximum.contains("HISTSIZE=200000"));
        assert!(maximum.contains("SAVEHIST=200000"));
        assert_eq!(maximum.matches("builtin fc -RI").count(), 1);
        assert!(
            maximum.find("builtin fc -RI").unwrap() < maximum.find("add-zsh-hook precmd").unwrap()
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_bootstrap_does_not_redirect_installer_updates_into_temporary_zdotdir() {
        let home = ZshTestHome::new("");
        let marker = format!("UT_INSTALL_PATH_{}", unique_suffix());
        let mut terminal = ZshTestPty::spawn(&home.path, 10_000);
        let bootstrap_zshrc = terminal._bootstrap.zdotdir.join(".zshrc");

        let state = terminal.run_line("print -r -- ZDOT:${ZDOTDIR-unset}");
        assert!(
            state.contains("ZDOT:unset"),
            "temporary ZDOTDIR leaked into the interactive shell: {state}"
        );

        terminal.run_line(&format!(
            "print -r -- {} >> \"${{ZDOTDIR:-$HOME}}/.zshrc\"",
            shell_quote(Path::new(&marker))
        ));

        assert!(
            fs::read_to_string(home.path.join(".zshrc"))
                .unwrap()
                .contains(&marker),
            "installer-style update did not reach the persistent user .zshrc"
        );
        assert!(
            !fs::read_to_string(bootstrap_zshrc)
                .unwrap()
                .contains(&marker),
            "installer-style update was redirected into the temporary bootstrap .zshrc"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_bootstrap_restores_custom_zdotdir_and_sources_its_startup_files() {
        let home = ZshTestHome::new("FAIL_IF_HOME_ZSHRC_IS_SOURCED");
        let custom_zdotdir = home.path.join("custom z'dotdir");
        fs::create_dir_all(&custom_zdotdir).unwrap();
        fs::write(
            custom_zdotdir.join(".zshrc"),
            format!(
                "PROMPT={}\ntypeset -g UT_CUSTOM_ZSHRC=loaded\n",
                shell_quote(Path::new(ZSH_TEST_PROMPT))
            ),
        )
        .unwrap();
        fs::write(
            custom_zdotdir.join(".zlogin"),
            "typeset -gi UT_ZLOGIN_LOADS=$(( ${UT_ZLOGIN_LOADS:-0} + 1 ))\n",
        )
        .unwrap();
        let marker = format!("UT_CUSTOM_INSTALL_PATH_{}", unique_suffix());
        let mut terminal =
            ZshTestPty::spawn_with_zdotdir(&home.path, Some(&custom_zdotdir), 10_000);

        let state = terminal
            .run_line("print -r -- CUSTOM:$ZDOTDIR:$UT_CUSTOM_ZSHRC:$UT_ZLOGIN_LOADS:$HISTFILE");
        assert!(state.contains(&format!(
            "CUSTOM:{}:loaded:1:{}/.zsh_history",
            custom_zdotdir.display(),
            home.path.display()
        )));

        terminal.run_line(&format!(
            "print -r -- {} >> \"${{ZDOTDIR:-$HOME}}/.zshrc\"",
            shell_quote(Path::new(&marker))
        ));
        assert!(
            fs::read_to_string(custom_zdotdir.join(".zshrc"))
                .unwrap()
                .contains(&marker),
            "installer-style update did not follow the restored custom ZDOTDIR"
        );
        assert!(
            !fs::read_to_string(home.path.join(".zshrc"))
                .unwrap()
                .contains(&marker),
            "custom ZDOTDIR installer update leaked into HOME/.zshrc"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_bootstrap_preserves_a_zdotdir_change_made_by_user_zshrc() {
        let home = ZshTestHome::new("export ZDOTDIR=\"$HOME/session-zdotdir\"");
        let mut terminal = ZshTestPty::spawn(&home.path, 10_000);

        let state = terminal.run_line("print -r -- USER_ZDOT:$ZDOTDIR");
        assert!(state.contains(&format!(
            "USER_ZDOT:{}/session-zdotdir",
            home.path.display()
        )));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_history_survives_forced_teardown_and_supports_up_and_ctrl_r() {
        let home = ZshTestHome::new("bindkey -e");
        let token = format!("UT_HISTORY_RECALL_{}", unique_suffix());
        let command = format!("print -r -- {token}");

        {
            let mut first = ZshTestPty::spawn(&home.path, 10_000);
            let state = first.run_line(
                "print -r -- STATE:$HISTFILE:$HISTSIZE:$SAVEHIST:${options[incappendhistory]}:${options[incappendhistorytime]}:${options[sharehistory]}",
            );
            assert!(
                state.contains(&format!(
                    "STATE:{}/.zsh_history:10000:10000:on:off:off",
                    home.path.display()
                )),
                "unexpected Zsh history policy state"
            );
            let output = first.run_line(&command);
            assert!(output.contains(&token));
            first.stop();
        }
        assert!(
            home.history().contains(&command),
            "history file did not contain the accepted command"
        );

        {
            let mut second = ZshTestPty::spawn(&home.path, 10_000);
            let checkpoint = second.output_checkpoint();
            second.send(b"\x1bOA\r");
            let output = second.wait_for_after(checkpoint, "\"event\":\"command_finish\"");
            assert!(output.contains(&token), "Up-arrow did not recover history");
        }

        {
            let mut third = ZshTestPty::spawn(&home.path, 10_000);
            let checkpoint = third.output_checkpoint();
            third.send(b"\x12");
            third.send(token.as_bytes());
            third.send(b"\r");
            let output = third.wait_for_after(checkpoint, "\"event\":\"command_finish\"");
            assert!(output.contains(&token), "Ctrl-R did not recover history");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_history_isolates_live_tabs_but_imports_into_future_tabs() {
        let home = ZshTestHome::new("");
        let token = format!("UT_FUTURE_TAB_{}", unique_suffix());
        let command = format!("print -r -- {token} >/dev/null");
        let mut first = ZshTestPty::spawn(&home.path, 10_000);
        let mut concurrent = ZshTestPty::spawn(&home.path, 10_000);

        first.run_line(&command);
        let live_history = concurrent.run_line("builtin fc -l 1");
        assert!(
            !live_history.contains(&token),
            "a live tab imported another tab's command"
        );

        let mut future = ZshTestPty::spawn(&home.path, 10_000);
        let future_history = future.run_line("builtin fc -l 1");
        assert!(
            future_history.contains(&token),
            "a future tab did not import persisted history"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_history_preserves_custom_file_sizes_and_modes() {
        let home = ZshTestHome::new(
            r#"
HISTFILE="$HOME/custom-history"
HISTSIZE=4321
SAVEHIST=1234
setopt SHARE_HISTORY
unsetopt INC_APPEND_HISTORY INC_APPEND_HISTORY_TIME
"#,
        );
        let mut terminal = ZshTestPty::spawn(&home.path, 10_000);
        let output = terminal.run_line(
            "print -r -- POLICY:$HISTFILE:$HISTSIZE:$SAVEHIST:${options[sharehistory]}:${options[incappendhistory]}",
        );

        assert!(output.contains(&format!(
            "POLICY:{}/custom-history:4321:1234:on:off",
            home.path.display()
        )));
        assert!(!home.path.join(".zsh_history").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_history_preserves_explicit_timed_incremental_mode() {
        let home = ZshTestHome::new(
            r#"
HISTFILE="$HOME/timed-history"
HISTSIZE=8765
SAVEHIST=5678
unsetopt SHARE_HISTORY INC_APPEND_HISTORY
setopt INC_APPEND_HISTORY_TIME
"#,
        );
        let mut terminal = ZshTestPty::spawn(&home.path, 10_000);
        let output = terminal.run_line(
            "print -r -- TIMED:$HISTFILE:$HISTSIZE:$SAVEHIST:${options[sharehistory]}:${options[incappendhistory]}:${options[incappendhistorytime]}",
        );

        assert!(output.contains(&format!(
            "TIMED:{}/timed-history:8765:5678:off:off:on",
            home.path.display()
        )));
        assert!(!home.path.join(".zsh_history").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_native_history_policies_keep_multiline_unicode_and_exclusions() {
        let home = ZshTestHome::new("setopt HIST_IGNORE_SPACE HIST_IGNORE_DUPS EXTENDED_HISTORY");
        let private = format!("UT_PRIVATE_{}", unique_suffix());
        let duplicate = format!("UT_DUPLICATE_{}", unique_suffix());
        let unicode = format!("UT_UNICODE_雪_{}", unique_suffix());
        let mut terminal = ZshTestPty::spawn(&home.path, 10_000);

        let state = terminal.run_line(
            "print -r -- NATIVE:$HISTFILE:${options[incappendhistory]}:${options[histignorespace]}:${options[histignoredups]}:${options[extendedhistory]}",
        );
        assert!(
            state.contains(&format!(
                "NATIVE:{}/.zsh_history:on:on:on:on",
                home.path.display()
            )),
            "unexpected native history policy state"
        );
        assert!(
            !home.history().is_empty(),
            "INC_APPEND_HISTORY did not persist the state command"
        );

        terminal.run_line(&format!(" print -r -- {private} >/dev/null"));
        let duplicate_command = format!("print -r -- {duplicate} >/dev/null");
        terminal.run_line(&duplicate_command);
        terminal.run_line(&duplicate_command);
        terminal.run_line("for item in one two; do\n  print -r -- $item >/dev/null\ndone");
        terminal.run_line(&format!("print -r -- {unicode} >/dev/null"));
        terminal.stop();

        let history = home.history();
        assert!(!history.contains(&private));
        assert_eq!(
            history.matches(&duplicate).count(),
            1,
            "unexpected duplicate policy result"
        );
        assert!(
            history.contains("for item in one two; do\\\n"),
            "multiline command was not stored natively"
        );

        let mut future = ZshTestPty::spawn(&home.path, 10_000);
        let recalled = future.run_line("builtin fc -l 1");
        assert!(
            recalled.contains(&unicode),
            "Unicode command was not decoded from native history"
        );
    }

    #[test]
    fn direct_program_preserves_exact_argv_environment_and_cwd() {
        let cwd = PathBuf::from("/tmp/agent-session");
        let spawn = TerminalSpawnCommand::Program {
            executable: PathBuf::from("/usr/bin/env"),
            args: vec![OsString::from("python3"), OsString::from("--version")],
            env: vec![(
                OsString::from("AGENT_SESSION_ID"),
                OsString::from("session-42"),
            )],
        };

        let (command, bootstrap) = build_spawn_command(&spawn, &cwd, 10_000).unwrap();

        assert!(bootstrap.is_none());
        assert_eq!(
            command.get_argv(),
            &vec![
                OsString::from("/usr/bin/env"),
                OsString::from("python3"),
                OsString::from("--version"),
            ]
        );
        assert_eq!(
            command.get_cwd(),
            Some(&OsString::from("/tmp/agent-session"))
        );
        assert_eq!(
            command.get_env("AGENT_SESSION_ID"),
            Some(OsStr::new("session-42"))
        );
    }

    #[test]
    fn direct_program_reports_a_quiet_exit_without_an_output_drain() {
        let cwd = std::env::current_dir().unwrap();
        let mut engine = TerminalEngine::spawn_with_options(TerminalSpawnOptions {
            command: TerminalSpawnCommand::Program {
                executable: PathBuf::from("/bin/sh"),
                args: vec![OsString::from("-c"), OsString::from("exit 0")],
                env: Vec::new(),
            },
            cwd,
            scrollback: 100,
        })
        .unwrap();
        let events = engine.event_receiver();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);

        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let event = events
                .recv_timeout(remaining)
                .expect("quiet process should report its exit");
            if matches!(event, TerminalEvent::Exited(_)) {
                break;
            }
        }

        let error = engine
            .send(TerminalInput::Text("ignored".to_owned()))
            .expect_err("a stopped process must reject later input");
        assert_eq!(error.to_string(), "terminal process has exited");
    }

    #[test]
    fn cwd_markers_survive_chunk_boundaries_without_reaching_terminal() {
        let mut buffer = Vec::new();
        let (first, markers) = extract_markers(&mut buffer, b"prompt\x1f{\"event\":\"cwd\",");
        assert_eq!(first, b"prompt");
        assert!(markers.is_empty());
        let (second, markers) = extract_markers(&mut buffer, b"\"cwd\":\"/tmp/work\"}\x1fnext");
        assert_eq!(second, b"next");
        assert_eq!(
            markers,
            vec![(
                0,
                ShellMarker::Cwd {
                    cwd: "/tmp/work".to_owned()
                }
            )]
        );
    }

    #[test]
    fn command_markers_are_structured_and_do_not_reach_the_terminal() {
        let mut buffer = Vec::new();
        let (passthrough, markers) = extract_markers(
            &mut buffer,
            b"before\x1f{\"event\":\"command_start\",\"command\":\"cargo test --workspace\"}\x1f\
              after\x1f{\"event\":\"command_finish\"}\x1f",
        );
        assert_eq!(passthrough, b"beforeafter");
        assert_eq!(
            markers,
            vec![
                (
                    6,
                    ShellMarker::CommandStart {
                        command: "cargo test --workspace".to_owned()
                    }
                ),
                (11, ShellMarker::CommandFinish { status: 0 })
            ]
        );
    }

    #[test]
    fn osc_metadata_tracks_titles_and_percent_decoded_directories() {
        let mut buffer = Vec::new();
        let values = scan_osc(
            &mut buffer,
            b"\x1b]2;editor\x07\x1b]7;file://host/tmp/hello%20world\x1b\\",
        );
        assert!(matches!(&values[0], OscMetadata::Title(title) if title == "editor"));
        assert!(matches!(
            &values[1],
            OscMetadata::Directory(path) if path == Path::new("/tmp/hello world")
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn zsh_reports_status_even_with_a_prompt_plugin() {
        let home = ZshTestHome::new(
            "autoload -Uz add-zsh-hook\nuser_prompt() { return 0; }\nadd-zsh-hook precmd user_prompt",
        );
        let mut shell = ZshTestPty::spawn(&home.path, 1000);
        let out = shell.run_line("false");
        assert!(out.contains(r#""command_finish","status":1"#), "{out:?}");
        assert!(
            shell
                .run_line("true")
                .contains(r#""command_finish","status":0"#)
        );
    }

    #[test]
    fn osc133_uses_exact_boundaries_and_handles_fragmented_terminators() {
        let bytes = b"\x1b]133;A\x07host$ \x1b]133;B\x1b\\echo hi\r\n\x1b]133;C;ignored\x07hi\r\n\x1b]133;D;7\x1b\\\x1b]133;A\x07next$ ";
        for chunk in [1, bytes.len()] {
            let (tx, rx) = unbounded();
            let mut parser = vt100::Parser::new_with_callbacks(2, 40, 20, ShellCallbacks::new(tx));
            for part in bytes.chunks(chunk) {
                parser.process(part);
            }
            assert!(!parser.callbacks().bell);
            assert_eq!(
                rx.try_recv().unwrap(),
                TerminalEvent::OscCommandStarted(Some("echo hi".into()))
            );
            let TerminalEvent::CommandFinished {
                osc: true,
                status: Some(7),
                output: Some(span),
                ..
            } = rx.try_recv().unwrap()
            else {
                panic!()
            };
            assert_eq!(crate::buffer::text(parser.screen(), span).unwrap(), "hi");
            assert!(rx.is_empty());
        }
    }

    #[test]
    fn osc133_ignores_duplicate_and_alternate_markers_and_preserves_unknown_status() {
        let (tx, rx) = unbounded();
        let mut parser = vt100::Parser::new_with_callbacks(4, 40, 20, ShellCallbacks::new(tx));
        parser.process(b"\x1b]133;D;0\x07\x1b[?1049h\x1b]133;C\x07\x1b[?1049l");
        assert!(rx.is_empty());
        for end in [b"D".as_slice(), b"D;invalid", b"A"] {
            parser.process(b"\x1b]133;C\x07\x1b]133;C\x07\x1b]133;");
            parser.process(end);
            parser.process(b"\x07");
            assert_eq!(
                rx.try_recv().unwrap(),
                TerminalEvent::OscCommandStarted(None)
            );
            assert!(matches!(
                rx.try_recv(),
                Ok(TerminalEvent::CommandFinished {
                    status: None,
                    output: None,
                    ..
                })
            ));
            assert!(rx.is_empty());
        }
    }

    #[test]
    fn osc133_nested_ssh_preserves_native_shell_events() {
        let mut engine = TerminalEngine::spawn_with_options(TerminalSpawnOptions {
            command:TerminalSpawnCommand::Program{
                executable:"/bin/sh".into(),args:vec!["-c".into(),r#"printf '\037{"event":"command_start","command":"ssh host"}\037\033]133;C\007\033]133;A\007host$ \033]133;B\007false\n\033]133;C\007test\n\033]133;D;1\007\037{"event":"command_finish","status":0}\037\033]133;D;0\007'; sleep 2"#.into()],env:vec![]},
            cwd:std::env::temp_dir(),scrollback:100
        }).unwrap();
        let rx = engine.event_receiver();
        let mut events = Vec::new();
        for _ in 0..100 {
            engine.drain();
            events.extend(
                rx.try_iter()
                    .filter(|e| !matches!(e, TerminalEvent::OutputReady)),
            );
            if events.len() >= 4 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            matches!(events.as_slice(), [
            TerminalEvent::CommandStarted(_),
            TerminalEvent::OscCommandStarted(Some(cmd)),
            TerminalEvent::CommandFinished{osc:true,status:Some(1),output:Some(_),..},
            TerminalEvent::CommandFinished{osc:false,status:Some(0),..}
        ] if cmd=="false"),
            "{events:?}"
        );
    }

    #[test]
    fn output_boundaries_bells_and_search_use_the_real_pty() {
        let mut engine=TerminalEngine::spawn_with_options(TerminalSpawnOptions{
            command:TerminalSpawnCommand::Program{
                executable:"/bin/sh".into(),args:vec!["-c".into(),r#"printf 'before\037{"event":"command_start","command":"demo"}\037HeLLo\nworld\n\037{"event":"command_finish","status":7}\037prompt\007'; sleep 2"#.into()],env:vec![]},
            cwd:std::env::temp_dir(),scrollback:100
        }).unwrap();
        let rx = engine.event_receiver();
        let mut output = None;
        let mut bell = false;
        for _ in 0..100 {
            engine.drain();
            for event in rx.try_iter() {
                match event {
                    TerminalEvent::CommandFinished {
                        status,
                        output: span,
                        ..
                    } => {
                        assert_eq!(status, Some(7));
                        output = span
                    }
                    TerminalEvent::Bell => bell = true,
                    _ => {}
                }
            }
            if bell && output.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(bell);
        assert_eq!(engine.buffer_text(output.unwrap()).unwrap(), "HeLLo\nworld");
        let handle = Arc::new(std::sync::Mutex::new(engine));
        let weak = Arc::downgrade(&handle);
        let search =
            |q, case, re| crate::buffer::search(&weak, q, case, re, &AtomicBool::new(false));
        assert_eq!(search("hello", false, false).unwrap().len(), 1);
        assert!(search("hello", true, false).unwrap().is_empty());
        assert_eq!(search("He.*o|world", true, true).unwrap().len(), 2);
        assert!(search("[", true, true).is_err());
    }
}
