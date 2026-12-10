#!/usr/bin/env python3
"""Record comparable login samples without changing application or session state."""

import argparse
import ast
import json
import os
from pathlib import Path
import subprocess
import time


def command(args, timeout=3):
    start = time.monotonic()
    try:
        result = subprocess.run(args, capture_output=True, text=True, timeout=timeout)
        return {"seconds": time.monotonic() - start, "returncode": result.returncode,
                "stdout": result.stdout, "stderr": result.stderr}
    except subprocess.TimeoutExpired:
        return {"seconds": time.monotonic() - start, "timeout": True}


def processes():
    result = []
    for directory in Path("/proc").iterdir():
        if not directory.name.isdigit():
            continue
        try:
            name = (directory / "comm").read_text().strip()
            if name.startswith("drivesync"):
                name = "drivesync"
            if name not in {"drivesync", "gnome-shell", "nautilus", "xdg-document-po",
                            "xdg-desktop-por"}:
                continue
            stat = (directory / "stat").read_text().rsplit(")", 1)[1].split()
            io = {}
            try:
                io = dict((key, int(value)) for key, value in
                          (line.split(":") for line in (directory / "io").read_text().splitlines()))
            except PermissionError:
                pass
            maps = (directory / "maps").read_text() if name == "nautilus" else ""
            result.append({"pid": int(directory.name), "name": name,
                           "cpu_ticks": int(stat[11]) + int(stat[12]),
                           "start_ticks": int(stat[19]), "rss_bytes": int(stat[21]) * os.sysconf("SC_PAGE_SIZE"),
                           "threads": int(stat[17]), "io": io,
                           "nautilus_extension_loaded": "libdrivesync-nautilus.so" in maps})
        except (OSError, ValueError, IndexError):
            continue
    return result


def bus_call(name, path, method, *args):
    # Probe ownership first so measurement cannot auto-start either application.
    owner = command(["gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
                     "--object-path", "/org/freedesktop/DBus", "--method",
                     "org.freedesktop.DBus.GetNameOwner", name], timeout=1)
    if owner.get("returncode") != 0:
        return {"absent": True, "probe": owner}
    unique = ast.literal_eval(owner["stdout"])[0]
    return command(["gdbus", "call", "--session", "--dest", unique,
                    "--object-path", path, "--method", method, *args], timeout=1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--scenario", required=True)
    parser.add_argument("--seconds", type=int, default=120)
    args = parser.parse_args()
    if not 1 <= args.seconds <= 600:
        parser.error("--seconds must be between 1 and 600")
    boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
    output = args.output / args.scenario / boot
    output.mkdir(parents=True, exist_ok=True)
    with (output / f"samples-{time.time_ns()}.jsonl").open("x") as stream:
        def write(value):
            stream.write(json.dumps(value) + "\n")
            stream.flush()

        write({"kind": "metadata", "boot_id": boot, "scenario": args.scenario,
               "clock_ticks": os.sysconf("SC_CLK_TCK"),
               "extensions": command(["gsettings", "get", "org.gnome.shell", "enabled-extensions"]),
               "disabled_extensions": command(["gsettings", "get", "org.gnome.shell", "disabled-extensions"]),
               "flatpak": command(["flatpak", "info", "com.rtosta.DriveSync"])})
        end = time.monotonic() + args.seconds
        while time.monotonic() < end:
            start = time.monotonic()
            write({"kind": "sample", "wall_time": time.time(),
                   "uptime": Path("/proc/uptime").read_text().strip(),
                   "processes": processes(),
                   "shell_ping": bus_call("org.gnome.Shell", "/org/gnome/Shell", "org.freedesktop.DBus.Peer.Ping"),
                   "desktop": bus_call("com.rtosta.DriveSync.Desktop", "/com/rtosta/DriveSync/Desktop",
                                       "org.freedesktop.DBus.Properties.Get", "com.rtosta.DriveSync.Desktop1", "Snapshot")})
            time.sleep(max(0, 1 - (time.monotonic() - start)))
        write({"kind": "session", "blame": command(["systemd-analyze", "--user", "blame"]),
               "indicator": command(["gnome-extensions", "info", "drivesync@drivesync-org.github.io"]),
               "journal": command(["journalctl", "--user", "-b", "--no-pager", "-o", "short-monotonic",
                                   "_COMM=gnome-shell", "+", "_COMM=drivesync", "+", "_COMM=xdg-document-po"])})


if __name__ == "__main__":
    main()
