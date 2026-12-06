"""Aurora #5749 offline A/B runner and guided profiling on Python 3.9+."""

import argparse
import csv
from datetime import datetime, timedelta, timezone
import hashlib
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import time
import uuid


COUNTERS = ("fps", "frame", "p95", "max", "ui", "u_bars", "u_places", "u_inventory")
SCENARIOS = (
    ("history", "AURORA_DEMO_PLACES", "history:n=2385"),
    ("landmarks", "AURORA_DEMO_PLACES", "landmarks:wide"),
    ("favorites", "AURORA_DEMO_PLACES", "favorites:wide"),
    ("inventory", "AURORA_DEMO_INVENTORY", "big:222678"),
)
FIXTURE_MARKER = "Places A/B fixture active:"
PROFILE = re.compile(r"^\[([^ ]+) .*?perf summary: (.*)")
NUMBERS = re.compile(r"(?:^|[ |])([a-z0-9_]+)=([0-9.]+)(?= |$)")
NON_AVERAGE_SECTIONS = re.compile(r"\| (?:max|off_cpu):[^|]*")


def logs_dir():
    home = Path.home()
    if sys.platform == "darwin":
        return home / "Library/Application Support/org.Aurora.AuroraViewer/logs"
    if sys.platform == "win32":
        return Path(os.environ.get("LOCALAPPDATA", home / "AppData/Local")) / "Aurora/AuroraViewer/data/logs"
    data = Path(os.environ.get("XDG_DATA_HOME", ""))
    if not data.is_absolute():
        data = home / ".local/share"
    return data / "auroraviewer/logs"


def utc_now():
    return datetime.now(timezone.utc)


def executable(value):
    candidate = Path(value).expanduser().resolve()
    if not candidate.is_file() or not os.access(candidate, os.X_OK):
        raise argparse.ArgumentTypeError(f"Supply the executable file, not a directory: {candidate}")
    return candidate


def sha256(path):
    with path.open("rb") as stream:
        digest = hashlib.sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def write_csv(path, rows, fields):
    with path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=fields)
        writer.writeheader()
        writer.writerows(rows)


def read_profile(path):
    rows = []
    fixture = False
    if not path.is_file():
        return rows, fixture
    with path.open(encoding="utf-8", errors="replace") as stream:
        for line in stream:
            fixture = fixture or FIXTURE_MARKER in line
            match = PROFILE.match(line)
            if not match:
                continue
            timestamp, profile = match.groups()
            try:
                utc = datetime.fromisoformat(timestamp.replace("Z", "+00:00"))
            except ValueError:
                continue
            metrics = dict(NUMBERS.findall(NON_AVERAGE_SECTIONS.sub("", profile)))
            if "fps" in metrics and "u_places" in metrics:
                rows.append({"utc": utc, **{key: float(metrics[key]) for key in COUNTERS if key in metrics}})
    return rows, fixture


def start_viewer(exe, title, log_name, offline, fixture=False, overrides=None):
    env = {key: value for key, value in os.environ.items() if not key.startswith("AURORA_")}
    env.update(AURORA_PROFILE="1", AURORA_LOG_NAME=log_name, RUST_LOG="info")
    command = [str(exe), "--title", title]
    if offline:
        env["AURORA_DEMO"] = "1"
        if fixture:
            env["AURORA_DEMO_PLACES_AB"] = "1"
    else:
        command.extend(("--grid", "agni"))
    env.update(overrides or {})
    return subprocess.Popen(command, cwd=exe.parent, env=env)


def aggregate(rows, metric, reduce):
    values = [row[metric] for row in rows if metric in row]
    return reduce(values) if values else None


def offline_case(args, run_dir, run_id, pair, side, scenario):
    exe = args.baseline if side == "A" else args.patched
    label, scenario_key, value = scenario
    tag = f"aurora-5749-{run_id}-{pair}-{side}-{label}"
    log = args.log_dir / f"{tag}.log"
    capture = run_dir / f"{pair}-{side}-{label}.png"
    needs_fixture = not args.stock_demo and scenario_key == "AURORA_DEMO_PLACES"
    print(f"Pair {pair}  {side}  {label}", flush=True)
    process = start_viewer(exe, f"Test Places A-B {side} {label}", tag, True, needs_fixture, {
        scenario_key: value, "AURORA_DLSS": "0", "AURORA_FPS_LIMIT": "120",
        "AURORA_CAPTURE": str(capture), "AURORA_CAPTURE_EXIT": "1",
        "AURORA_CAPTURE_FRAMES": str(args.capture_frame),
    })
    try:
        code = process.wait(timeout=args.timeout)
        status = "completed" if code == 0 else f"exit-{code}"
    except (subprocess.TimeoutExpired, KeyboardInterrupt) as error:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        if isinstance(error, KeyboardInterrupt):
            raise
        status = "timeout"
    rows, fixture = read_profile(log)
    if status == "completed":
        if not log.is_file():
            status = "log-missing"
        elif needs_fixture and not fixture:
            status = "fixture-marker-missing"
        elif not capture.is_file():
            status = "capture-missing"
        elif len(rows) < 8:
            status = "insufficient-samples"
    write_csv(run_dir / f"{pair}-{side}-{label}-samples.csv", rows, ("utc", *COUNTERS))
    return {
        "pair": pair, "build": side, "scenario": label, "status": status, "sample_count": len(rows),
        **{f"median_{key}": aggregate(rows[-8:], key, statistics.median)
           for key in ("fps", "frame", "ui", "u_places", "u_bars", "u_inventory")},
        "highest_window_p95": aggregate(rows, "p95", max),
        "highest_frame_ms": aggregate(rows, "max", max),
        "highest_window_places_ms": aggregate(rows, "u_places", max),
        "log": log.name,
    }


def run_offline(args, run_dir, run_id):
    a_hash, b_hash = sha256(args.baseline), sha256(args.patched)
    if a_hash == b_hash:
        raise SystemExit("The two executable files are byte-identical.")
    (run_dir / "run-info.txt").write_text(
        f"A SHA256 {a_hash}\nB SHA256 {b_hash}\nStock demo {args.stock_demo}\n"
        f"FPS cap 120, capture frame {args.capture_frame}, timeout {args.timeout}s\n",
        encoding="utf-8",
    )
    results = []
    comparisons = []
    for pair in range(1, args.pairs + 1):
        sides, scenarios = (("A", "B"), SCENARIOS) if pair % 2 else (("B", "A"), SCENARIOS[::-1])
        for scenario in scenarios:
            pair_rows = {}
            for side in sides:
                row = offline_case(args, run_dir, run_id, pair, side, scenario)
                pair_rows[side] = row
                results.append(row)
                write_csv(run_dir / "summary.csv", results, row.keys())
            a, b = pair_rows["A"], pair_rows["B"]
            if a["status"] != "completed" or b["status"] != "completed":
                continue
            for metric in ("median_fps", "median_frame", "median_ui", "median_u_places", "median_u_bars", "median_u_inventory"):
                if a[metric] is not None and b[metric] is not None:
                    delta = b[metric] - a[metric]
                    comparisons.append({
                        "pair": pair, "scenario": scenario[0], "metric": metric,
                        "baseline": a[metric], "patched": b[metric], "delta": delta,
                        "percent_change": round(100 * delta / a[metric], 2) if a[metric] > 0 else None,
                    })
            if comparisons:
                write_csv(run_dir / "comparison.csv", comparisons, comparisons[0].keys())


def phases(args):
    yield "closed", args.seconds, "Close Places and Inventory. Keep the camera and monitor state fixed."
    places = ("History", "Landmarks", "Favorites")
    inventory = ("All", "Recent", "Worn", "Favorites", "Received")
    if args.reverse:
        places, inventory = places[::-1], inventory[::-1]
    for tab in places:
        yield f"places-{tab}-idle", args.seconds, (
            "Use World > Teleport history (Alt+H where available), then choose "
            f"{tab}. Keep Inventory closed and hold the view still."
        )
        yield f"places-{tab}-scroll", args.seconds, f"Stay on {tab}. When recording starts, scroll once toward the far end."
        yield f"after-{tab}", args.recovery, "Close Places completely and keep Inventory closed."
    for tab in inventory:
        yield f"inventory-{tab}", args.seconds, f"Open Inventory > {tab} with Places closed and hold the view still."
        yield f"after-inventory-{tab}", args.seconds, "Close Inventory. Keep Places closed."


def run_manual(args, run_dir, run_id):
    tag = f"aurora-5749-manual-{run_id}-{args.build}"
    log = args.log_dir / f"{tag}.log"
    (run_dir / "run-info.txt").write_text(
        f"Build {args.build} SHA256 {sha256(args.viewer)}\nMode {args.mode}, reverse {args.reverse}\nLog {log.name}\n",
        encoding="utf-8",
    )
    print("Use one Viewer. Match camera, settings and monitor visibility. Do not transfer inventory during this pass.")
    offline = args.mode == "offline"
    process = start_viewer(args.viewer, f"Test Places {args.build} {args.mode}", tag, offline, not args.stock_demo)
    fields = ("phase", "transition", "steady", "end")
    markers = []
    try:
        input("Once the scene and inventory are ready, press Enter. ")
        for name, duration, instruction in phases(args):
            if process.poll() is not None:
                print("Viewer exited. Recording ends here.")
                break
            print(f"\n{name}: {instruction}")
            reply = input(f"Enter, then switch to the Viewer within {args.focus}s. Type skip or stop if needed. ").strip().lower()
            if reply == "stop":
                break
            if reply == "skip":
                continue
            transition = utc_now()
            time.sleep(args.focus)
            steady = utc_now()
            print(f"Recording for {duration}s.", flush=True)
            time.sleep(duration)
            if process.poll() is not None:
                print("Viewer exited during this phase. This phase is incomplete.")
                break
            markers.append(dict(zip(fields, (name, transition, steady, utc_now()))))
            write_csv(run_dir / "phases.csv", markers, fields)
    except (KeyboardInterrupt, EOFError):
        print("\nSaving completed phases.")
    logs, fixture = read_profile(log)
    if offline and not args.stock_demo and not fixture:
        print("Large fixture marker missing. Check the build and the visible counts.")
    samples = []
    for row in logs:
        for phase in markers:
            if phase["transition"] <= row["utc"] <= phase["end"]:
                window = "steady" if row["utc"] >= phase["steady"] + timedelta(seconds=2) else "transition"
                samples.append({"phase": phase["phase"], "window": window, **row})
                break
    write_csv(run_dir / "phase-samples.csv", samples, ("phase", "window", "utc", *COUNTERS))
    print(f"Saved {len(samples)} numeric samples. Close the Viewer yourself before switching builds.")
    print("Keep raw Agni logs private.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="command", required=True)
    offline = modes.add_parser("offline", help="run matched automated offline pairs")
    offline.add_argument("--baseline", type=executable, required=True)
    offline.add_argument("--patched", type=executable, required=True)
    offline.add_argument("--pairs", type=int, choices=range(1, 6), default=2, metavar="1..5")
    offline.add_argument("--timeout", type=int, default=150)
    offline.add_argument("--capture-frame", type=int, default=1800)
    manual = modes.add_parser("manual", help="guide an Agni or offline run")
    manual.add_argument("--viewer", type=executable, required=True)
    manual.add_argument("--build", choices=("A", "B"), required=True)
    manual.add_argument("--mode", choices=("agni", "offline"), default="agni")
    manual.add_argument("--reverse", action="store_true")
    manual.add_argument("--seconds", type=int, default=15)
    manual.add_argument("--recovery", type=int, default=30)
    manual.add_argument("--focus", type=int, default=7)
    for mode in (offline, manual):
        mode.add_argument("--stock-demo", action="store_true")
        mode.add_argument("--log-dir", type=Path, default=logs_dir())
        mode.add_argument("--out", type=Path, default=Path("aurora-5749-results"))
    args = parser.parse_args()
    if args.command == "offline" and (args.timeout < 30 or args.capture_frame < 800):
        parser.error("Use a timeout of at least 30 seconds and a capture frame of at least 800.")
    if args.command == "manual" and min(args.seconds, args.recovery, args.focus) < 4:
        parser.error("Use at least four seconds for every guided interval.")
    args.log_dir = args.log_dir.expanduser().resolve()
    run_id = utc_now().strftime("%Y%m%d-%H%M%S") + "-" + uuid.uuid4().hex[:5]
    run_dir = args.out.expanduser().resolve() / f"{args.command}-{run_id}"
    run_dir.mkdir(parents=True)
    runner = run_offline if args.command == "offline" else run_manual
    runner(args, run_dir, run_id)
    print(f"Results: {run_dir}")


if __name__ == "__main__":
    main()
