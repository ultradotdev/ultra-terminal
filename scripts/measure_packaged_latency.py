"""Exercise the packaged fixture, without sending input to the user's desktop."""
import argparse
import json
import math
import os
import pathlib
import subprocess
import tempfile
import time

parser = argparse.ArgumentParser()
parser.add_argument("--app", type=pathlib.Path, default=pathlib.Path("dist/review/Ultra Terminal.app"))
parser.add_argument("--samples", type=int, default=100)
parser.add_argument("--out", type=pathlib.Path, required=True)
parser.add_argument("--echo-only", action="store_true", help="Control run without GPU readback")
args = parser.parse_args()
if not 5 <= args.samples <= 12000:
    parser.error("use 5 to 12000 samples")
binary = args.app.resolve() / "Contents/MacOS/Ultra Terminal"
subprocess.run(["codesign", "--verify", "--deep", "--strict", args.app], check=True)
with tempfile.TemporaryDirectory(prefix="ultra-latency-") as tmp:
    root = pathlib.Path(tmp)
    fixture = root / "fixture"
    env = dict(os.environ, ULTRA_TERMINAL_CONFIG_HOME=str(root / "config"),
               ULTRA_LATENCY_SAMPLES=str(args.samples), ULTRA_ICED_WINDOW_WIDTH="1280",
               ULTRA_ICED_WINDOW_HEIGHT="800", HOME=tmp)
    env.pop("ULTRA_ICED_CAPTURE_PATH", None)
    if args.echo_only:
        env["ULTRA_ECHO_ONLY"] = "1"
    else:
        env.pop("ULTRA_ECHO_ONLY", None)
    stats = []
    with tempfile.TemporaryFile(mode='w+') as log:
        with subprocess.Popen([binary, "--ui-test-fixture", fixture,
                               "--ui-workbench-scenario", "terminal-performance"],
                              cwd=tmp, env=env, stdout=log, stderr=log) as app:
            start = time.monotonic()
            try:
                while app.poll() is None:
                    elapsed = time.monotonic() - start
                    if elapsed > 35 + args.samples * 1.2:
                        raise TimeoutError("latency fixture stopped responding")
                    if fixture.is_dir() and elapsed > 3:
                        (fixture / "workload.txt").write_text(str(elapsed))
                    row = subprocess.run(["ps", "-p", str(app.pid), "-o", "rss=,%cpu="],
                                         text=True, capture_output=True).stdout.split()
                    if len(row) == 2:
                        stats.append([round(elapsed, 2), int(row[0]), float(row[1])])
                    time.sleep(1)
            finally:
                if app.poll() is None:
                    app.kill()
        log.seek(0)
        lines = log.read().splitlines()
    result = next((json.loads(line.removeprefix("ULTRA_RESULT ")) for line in lines
                   if line.startswith("ULTRA_RESULT ")), None)
    if app.returncode or not result or len(result["samples_ms"]) != args.samples:
        raise SystemExit("\n".join(lines[-12:]) or "fixture failed")
    def summary(rows):
        return {name: [round(sorted(values)[math.ceil(len(rows)*p)-1], 2)
                       for p in (.50, .95, .99, 1)]
                for name, values in zip(("echo_ms", "readback_ms"), zip(*rows)) if values[0] is not None}
    samples = result["samples_ms"]
    result.update(echo_only=args.echo_only, ax_counts=[line for line in lines if line.startswith("ULTRA_AX ")][:10],
                  ordinary=summary([s for i,s in enumerate(samples,1) if i%5]),
                  burst_400=summary(samples[4::5]), percentiles=[50,95,99,100],
                  process_seconds_rss_kib_cpu_pct=stats)
    print({k:v for k,v in result.items() if k not in ("samples_ms","process_seconds_rss_kib_cpu_pct")})
    args.out.write_text(json.dumps(result, indent=2))
