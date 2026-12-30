use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::json;
use ultra_terminal_core::{
    TerminalCellPoint, TerminalEngine, TerminalEvent, TerminalInput, TerminalModifiers,
    TerminalMouseButton, TerminalMouseEvent, TerminalMouseEventKind, TerminalMouseMode,
    TerminalSnapshot,
};

const SAMPLE_COUNT: usize = 25;
const EVENT_TIMEOUT: Duration = Duration::from_secs(3);

fn main() -> Result<()> {
    let mut engine = TerminalEngine::spawn("/bin/sh", Some(Path::new("/tmp")), 2_000)?;
    let events = engine.event_receiver();

    let mut echo_latency_ms = Vec::with_capacity(SAMPLE_COUNT);
    for index in 0..SAMPLE_COUNT {
        let marker = format!("__ultra_terminal_echo_{index:02}__");
        let started = Instant::now();
        engine.send(TerminalInput::Text(format!("printf '{marker}\\n'\n")))?;
        wait_for_output(&mut engine, &events, |snapshot| {
            snapshot_text(snapshot).contains(&marker)
        })
        .with_context(|| format!("key echo sample {index}"))?;
        echo_latency_ms.push(started.elapsed().as_secs_f64() * 1_000.0);
    }

    let before_reuse = engine.performance_counters().snapshot();
    let first = engine.snapshot_shared();
    for _ in 0..100 {
        let current = engine.snapshot_shared();
        if !std::sync::Arc::ptr_eq(&first, &current) {
            bail!("unchanged terminal generation rebuilt its shared snapshot");
        }
    }
    let after_reuse = engine.performance_counters().snapshot();
    if after_reuse.snapshot_builds != before_reuse.snapshot_builds {
        bail!("unchanged terminal generation increased snapshot builds");
    }

    let burst_marker = "__ultra_terminal_burst_complete__";
    engine.send(TerminalInput::Text(format!(
        "i=0; while [ $i -lt 400 ]; do printf 'burst %03d\\n' \"$i\"; i=$((i+1)); done; printf '{burst_marker}\\n'\n"
    )))?;
    wait_for_output(&mut engine, &events, |snapshot| {
        snapshot_text(snapshot).contains(burst_marker)
    })
    .context("sustained output burst")?;
    let mouse_latency_ms = measure_mouse_latency()?;

    echo_latency_ms.sort_by(f64::total_cmp);
    let counters = engine.performance_counters().snapshot();
    let report = json!({
        "contracts": ["TERM-PERF-02", "TERM-PERF-04"],
        "measurement_scope": "in-process terminal engine round trip; not packaged input-to-paint latency",
        "sample_count": echo_latency_ms.len(),
        "in_process_engine_round_trip_ms": {
            "keyboard_echo": {
                "min": echo_latency_ms.first().copied().unwrap_or_default(),
                "p50": echo_latency_ms[echo_latency_ms.len() / 2],
                "p95": percentile_95(&echo_latency_ms),
                "max": echo_latency_ms.last().copied().unwrap_or_default()
            },
            "mouse_probe": {
                "sample_count": mouse_latency_ms.len(),
                "min": mouse_latency_ms.first().copied().unwrap_or_default(),
                "p50": mouse_latency_ms[mouse_latency_ms.len() / 2],
                "p95": percentile_95(&mouse_latency_ms),
                "max": mouse_latency_ms.last().copied().unwrap_or_default()
            }
        },
        "engine_counters": {
            "reader_chunks": counters.reader_chunks,
            "output_wakes": counters.output_wakes,
            "engine_drains": counters.engine_drains,
            "snapshot_builds": counters.snapshot_builds
        },
        "unchanged_generation_snapshot_build_delta": after_reuse
            .snapshot_builds
            .saturating_sub(before_reuse.snapshot_builds),
        "packaged_numeric_p95": {
            "available": false,
            "reason": "full packaged input-to-visible-paint instrumentation is deferred to Layer 5F"
        }
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn measure_mouse_latency() -> Result<Vec<f64>> {
    let probe = MouseProbe::create()?;
    let mut engine = TerminalEngine::spawn(
        probe.path.to_string_lossy().as_ref(),
        Some(Path::new("/tmp")),
        2_000,
    )?;
    let events = engine.event_receiver();
    wait_for_output(&mut engine, &events, |snapshot| {
        snapshot_text(snapshot).contains("MOUSE_PROBE_READY")
    })
    .context("mouse probe readiness")?;
    if engine.interaction_snapshot().mouse_mode != TerminalMouseMode::AnyMotion {
        bail!("mouse probe did not negotiate AnyMotion reporting");
    }

    let mut latency_ms = Vec::with_capacity(SAMPLE_COUNT);
    for index in 1..=SAMPLE_COUNT {
        let started = Instant::now();
        engine.send(TerminalInput::Mouse(TerminalMouseEvent {
            cell: TerminalCellPoint::new(4, 4 + (index % 8) as u16),
            button: TerminalMouseButton::Left,
            kind: TerminalMouseEventKind::Press,
            modifiers: TerminalModifiers::default(),
        }))?;
        let marker = format!("MOUSE_EVENT_{index:02}");
        wait_for_output(&mut engine, &events, |snapshot| {
            snapshot_text(snapshot).contains(&marker)
        })
        .with_context(|| format!("mouse sample {index}"))?;
        latency_ms.push(started.elapsed().as_secs_f64() * 1_000.0);
    }
    engine.send(TerminalInput::Text("q".to_owned()))?;
    latency_ms.sort_by(f64::total_cmp);
    Ok(latency_ms)
}

fn percentile_95(samples: &[f64]) -> f64 {
    let index = ((samples.len() as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(samples.len().saturating_sub(1));
    samples.get(index).copied().unwrap_or_default()
}

fn wait_for_output(
    engine: &mut TerminalEngine,
    events: &crossbeam_channel::Receiver<TerminalEvent>,
    complete: impl Fn(&TerminalSnapshot) -> bool,
) -> Result<()> {
    let deadline = Instant::now() + EVENT_TIMEOUT;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let event = events
            .recv_timeout(remaining.min(Duration::from_millis(100)))
            .ok();
        if matches!(event, Some(TerminalEvent::OutputReady)) {
            engine.drain();
            let snapshot = engine.snapshot_shared();
            if complete(&snapshot) {
                return Ok(());
            }
        }
    }
    bail!("timed out waiting for terminal output")
}

fn snapshot_text(snapshot: &TerminalSnapshot) -> String {
    let mut text = String::new();
    for row in 0..snapshot.rows {
        for col in 0..snapshot.cols {
            if let Some(cell) = snapshot.cell(row, col) {
                text.push_str(&cell.text);
            }
        }
        text.push('\n');
    }
    text
}

struct MouseProbe {
    path: PathBuf,
}

impl MouseProbe {
    fn create() -> Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "ultra-terminal-mouse-latency-{}-{}.sh",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        fs::write(&path, MOUSE_PROBE)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&path)?.permissions();
            permissions.set_mode(0o700);
            fs::set_permissions(&path, permissions)?;
        }
        Ok(Self { path })
    }
}

impl Drop for MouseProbe {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

const MOUSE_PROBE: &str = r#"#!/usr/bin/env python3
import os
import re
import sys
import termios
import tty

fd = sys.stdin.fileno()
previous = termios.tcgetattr(fd)
pattern = re.compile(rb"\x1b\[<(\d+);(\d+);(\d+)([Mm])")
count = 0

try:
    tty.setraw(fd)
    sys.stdout.write("\x1b[?1049h\x1b[2J\x1b[H\x1b[?1003h\x1b[?1006hMOUSE_PROBE_READY\r\n")
    sys.stdout.flush()
    pending = b""
    while True:
        pending += os.read(fd, 128)
        if b"q" in pending or b"\x03" in pending:
            break
        consumed = 0
        for match in pattern.finditer(pending):
            count += 1
            sys.stdout.write(f"MOUSE_EVENT_{count:02}\r\n")
            sys.stdout.flush()
            consumed = match.end()
        if consumed:
            pending = pending[consumed:]
        elif len(pending) > 64:
            pending = pending[-32:]
finally:
    sys.stdout.write("\x1b[?1006l\x1b[?1003l\x1b[?1049l\x1b[0m\r\n")
    sys.stdout.flush()
    termios.tcsetattr(fd, termios.TCSADRAIN, previous)
"#;
