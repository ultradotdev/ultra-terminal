#!/usr/bin/env python3
"""Measure Ultra Terminal's idle resource cost and fail when it regresses.

Launches the release binary against isolated config directories and a set of
project folders, waits for startup work to settle, then measures:

* average CPU over the window (from cumulative CPU time, not `ps %cpu`),
* peak sampled CPU,
* resident memory growth across the window,
* thread count.

Scenarios (synthetic ones are generated in a temp dir so runs are reproducible):

* repo     – this repository as the project (a normal git repo).
* large    – a large non-repo tree (default 60k files).
* churn    – the large tree plus a background writer that keeps touching files
             and periodically creates bursts larger than any watcher batch cap.
* home     – the real home directory (opt-in with --include-home; machine
             dependent, so it is reported but excluded from pass/fail unless
             --strict-home is given).

By default each launched window is sent to the background (focus returns to
whatever app was frontmost before), because that is how a terminal spends most
of its idle time. Pass --keep-focus to measure a focused but untouched window,
which also pays for cursor blinking.

The app opens real windows while it runs. This is a local developer check, not
a headless CI job.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import asdict, dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_BINARY = REPO_ROOT / "target" / "release" / "ultra-terminal-iced"


@dataclass
class Result:
    scenario: str
    avg_cpu: float
    max_cpu: float
    rss_start_mb: float
    rss_end_mb: float
    rss_growth_mb: float
    threads: int
    passed: bool | None = None


def parse_cputime(value: str) -> float:
    """Parse `ps -o time=` output ("[[dd-]hh:]mm:ss.ss") into seconds."""
    value = value.strip()
    days = 0
    if "-" in value:
        day_part, value = value.split("-", 1)
        days = int(day_part)
    parts = [float(part) for part in value.split(":")]
    seconds = 0.0
    for part in parts:
        seconds = seconds * 60 + part
    return days * 86400 + seconds


def ps_field(pid: int, field: str) -> str | None:
    completed = subprocess.run(
        ["ps", "-o", f"{field}=", "-p", str(pid)],
        capture_output=True,
        text=True,
        check=False,
    )
    output = completed.stdout.strip()
    return output or None


def thread_count(pid: int) -> int:
    completed = subprocess.run(
        ["ps", "-M", "-p", str(pid)], capture_output=True, text=True, check=False
    )
    lines = [line for line in completed.stdout.splitlines()[1:] if line.strip()]
    return len(lines)


def frontmost_bundle_id() -> str | None:
    """Bundle id of the frontmost app, via lsappinfo (needs no permissions)."""
    asn = subprocess.run(["lsappinfo", "front"], capture_output=True, text=True).stdout.strip()
    if not asn:
        return None
    info = subprocess.run(
        ["lsappinfo", "info", "-only", "bundleid", asn], capture_output=True, text=True
    ).stdout
    match = re.search(r'"CFBundleIdentifier"="([^"]+)"', info)
    return match.group(1) if match else None


def make_large_tree(root: Path, files: int) -> None:
    """Create `files` small files spread over a few thousand directories."""
    per_directory = 40
    root.mkdir(parents=True, exist_ok=True)
    for index in range(files):
        directory = root / f"group-{index // (per_directory * 50):03d}" / f"dir-{index // per_directory:05d}"
        if index % per_directory == 0:
            directory.mkdir(parents=True, exist_ok=True)
        (directory / f"file-{index:06d}.txt").write_text("x")


class ChurnWriter(threading.Thread):
    """Keeps touching files and periodically creates large bursts."""

    def __init__(self, root: Path, burst_size: int) -> None:
        super().__init__(daemon=True)
        self.root = root
        self.burst_size = burst_size
        self.stop_event = threading.Event()

    def run(self) -> None:
        touch_dir = self.root / "churn-touch"
        touch_dir.mkdir(exist_ok=True)
        burst_round = 0
        tick = 0
        while not self.stop_event.is_set():
            for index in range(50):
                (touch_dir / f"touch-{index:03d}.log").write_text(str(tick))
            tick += 1
            if tick % 20 == 0:
                burst_dir = self.root / f"churn-burst-{burst_round % 2}"
                shutil.rmtree(burst_dir, ignore_errors=True)
                burst_dir.mkdir()
                for index in range(self.burst_size):
                    (burst_dir / f"burst-{index:05d}.tmp").write_text("b")
                burst_round += 1
            self.stop_event.wait(0.1)

    def stop(self) -> None:
        self.stop_event.set()
        self.join(timeout=5)


def measure(
    binary: Path,
    scenario: str,
    project: Path,
    warmup: float,
    duration: float,
    work_dir: Path,
    keep_focus: bool,
) -> Result:
    config_home = work_dir / f"config-{scenario}"
    shutil.rmtree(config_home, ignore_errors=True)
    config_home.mkdir(parents=True)
    log_path = work_dir / f"{scenario}.log"
    environment = dict(os.environ)
    environment["ULTRA_TERMINAL_CONFIG_HOME"] = str(config_home)
    environment["ULTRA_REDUCED_MOTION"] = "1"
    previous_front = frontmost_bundle_id()
    with log_path.open("w") as log:
        process = subprocess.Popen(
            [str(binary), "--project", str(project)],
            stdout=log,
            stderr=subprocess.STDOUT,
            cwd=str(work_dir),
            env=environment,
            start_new_session=True,
        )
    try:
        if not keep_focus and previous_front:
            time.sleep(min(4.0, warmup / 2))
            subprocess.run(["open", "-b", previous_front], capture_output=True, check=False)
            time.sleep(max(0.0, warmup - min(4.0, warmup / 2)))
        else:
            time.sleep(warmup)
        if process.poll() is not None:
            raise RuntimeError(f"{scenario}: app exited early; see {log_path}")
        rss_start = float(ps_field(process.pid, "rss") or 0) / 1024
        cpu_start = parse_cputime(ps_field(process.pid, "time") or "0:0")
        wall_start = time.monotonic()
        peak = 0.0
        while time.monotonic() - wall_start < duration:
            time.sleep(1.0)
            sample = ps_field(process.pid, "pcpu")
            if sample is not None:
                peak = max(peak, float(sample))
        cpu_end = parse_cputime(ps_field(process.pid, "time") or "0:0")
        wall = time.monotonic() - wall_start
        rss_end = float(ps_field(process.pid, "rss") or 0) / 1024
        threads = thread_count(process.pid)
    finally:
        try:
            os.killpg(process.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()
    return Result(
        scenario=scenario,
        avg_cpu=round((cpu_end - cpu_start) / wall * 100, 2),
        max_cpu=round(peak, 1),
        rss_start_mb=round(rss_start, 1),
        rss_end_mb=round(rss_end, 1),
        rss_growth_mb=round(rss_end - rss_start, 1),
        threads=threads,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--binary", type=Path, default=DEFAULT_BINARY)
    parser.add_argument("--warmup", type=float, default=12.0)
    parser.add_argument("--duration", type=float, default=30.0)
    parser.add_argument("--large-files", type=int, default=60_000)
    parser.add_argument("--burst-size", type=int, default=6_000)
    parser.add_argument("--max-avg-cpu", type=float, default=2.0)
    parser.add_argument(
        "--max-churn-cpu",
        type=float,
        default=5.0,
        help="churn is active work (the app must keep up with changes), not idle",
    )
    parser.add_argument("--max-rss-growth-mb", type=float, default=50.0)
    parser.add_argument(
        "--scenarios", default="repo,large,churn", help="comma-separated subset"
    )
    parser.add_argument(
        "--keep-focus",
        action="store_true",
        help="leave the launched window focused (measures cursor blinking too)",
    )
    parser.add_argument("--include-home", action="store_true")
    parser.add_argument("--strict-home", action="store_true")
    parser.add_argument("--json", type=Path, help="write results as JSON")
    arguments = parser.parse_args()

    if sys.platform != "darwin":
        print("check_idle_resources: macOS only", file=sys.stderr)
        return 2
    if not arguments.binary.exists():
        print(
            f"missing binary {arguments.binary}; run `cargo build --release` first",
            file=sys.stderr,
        )
        return 2

    scenarios = [name.strip() for name in arguments.scenarios.split(",") if name.strip()]
    if arguments.include_home and "home" not in scenarios:
        scenarios.append("home")

    results: list[Result] = []
    with tempfile.TemporaryDirectory(prefix="ultra-idle-") as temp:
        work_dir = Path(temp)
        large_root = work_dir / "large-tree"
        if {"large", "churn"} & set(scenarios):
            print(f"generating {arguments.large_files} files…", flush=True)
            make_large_tree(large_root, arguments.large_files)
        for scenario in scenarios:
            churn = None
            if scenario == "repo":
                project = REPO_ROOT
            elif scenario == "large":
                project = large_root
            elif scenario == "churn":
                project = large_root
                churn = ChurnWriter(large_root, arguments.burst_size)
                churn.start()
            elif scenario == "home":
                project = Path.home()
            else:
                print(f"unknown scenario {scenario}", file=sys.stderr)
                return 2
            print(f"measuring {scenario}…", flush=True)
            try:
                result = measure(
                    arguments.binary,
                    scenario,
                    project,
                    arguments.warmup,
                    arguments.duration,
                    work_dir,
                    arguments.keep_focus,
                )
            finally:
                if churn is not None:
                    churn.stop()
            gated = scenario != "home" or arguments.strict_home
            if gated:
                cpu_limit = (
                    arguments.max_churn_cpu if scenario == "churn" else arguments.max_avg_cpu
                )
                result.passed = (
                    result.avg_cpu <= cpu_limit
                    and result.rss_growth_mb <= arguments.max_rss_growth_mb
                )
            results.append(result)

    header = f"{'scenario':<8} {'avg cpu':>8} {'max cpu':>8} {'rss start':>10} {'rss end':>9} {'growth':>8} {'threads':>8}  result"
    print()
    print(header)
    print("-" * len(header))
    for result in results:
        verdict = {True: "PASS", False: "FAIL", None: "info"}[result.passed]
        print(
            f"{result.scenario:<8} {result.avg_cpu:>7.2f}% {result.max_cpu:>7.1f}% "
            f"{result.rss_start_mb:>8.1f}MB {result.rss_end_mb:>7.1f}MB "
            f"{result.rss_growth_mb:>6.1f}MB {result.threads:>8}  {verdict}"
        )
    print(
        f"\nthresholds: avg cpu <= {arguments.max_avg_cpu}% "
        f"(churn <= {arguments.max_churn_cpu}%), "
        f"rss growth <= {arguments.max_rss_growth_mb}MB"
    )
    if arguments.json:
        arguments.json.write_text(json.dumps([asdict(result) for result in results], indent=2))
    return 0 if all(result.passed is not False for result in results) else 1


if __name__ == "__main__":
    sys.exit(main())
