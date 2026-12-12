#!/usr/bin/env python3
"""Run synthetic GTK fixtures in GNOME SDK 50 with an actual desktop frame clock."""

import argparse
import json
import os
import shutil
import signal
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = (
    "account_only_layout_and_initial_name_editor",
    "account_switch_fades_out_and_in",
    "native_picker_selection_cancel_and_preview",
    "account_health_list_visual_fixture",
    "rows_preserve_literal_names_and_clear_when_the_account_changes",
    "activities_rows_remain_allocated_across_states",
    "row_preserves_identity_and_only_animates_when_mapped",
    "only_the_first_operation_is_presented_and_empty_state_is_explicit",
    "sync_health_card_visual_fixture",
    "activity_sidebar_toggle_and_preference",
    "home_and_account_navigation",
    "conflict_choice_requires_confirmation_for_each_revision",
    "duplicate_rename_page_contract_and_states",
    "duplicate_problem_rows_open_their_own_occurrence",
    "problem_indicator_remains_independent_of_operations",
    "public_dashboard_two_profiles",
)


def run_inside_sdk(output):
    # A runtime-only `flatpak run org.gnome.Sdk` lacks an Application identity:
    # the Flatpak portal then refuses Glycin's nested SVG loader sandbox.
    if not Path("/.flatpak-info").exists():
        raise RuntimeError("GTK fixtures must run in the Flatpak SDK")
    if os.environ.get("WAYLAND_DISPLAY"):
        backend = "wayland"
    elif os.environ.get("DISPLAY"):
        backend = "x11"
    else:
        raise RuntimeError("A desktop display with a frame clock is required")
    if not Path("/usr/lib/sdk/rust-stable/bin/cargo").is_file():
        raise RuntimeError("The configured Rust SDK extension is unavailable")
    env = os.environ.copy()
    env["PATH"] = "/usr/lib/sdk/rust-stable/bin:" + env["PATH"]
    build = subprocess.run(
        ["cargo", "test", "--bin", "drivesync", "--no-run", "--offline",
         "--message-format=json"],
        cwd=ROOT, env=env, text=True, stdout=subprocess.PIPE, check=True,
    )
    executable = None
    for line in build.stdout.splitlines():
        event = json.loads(line)
        if (event.get("reason") == "compiler-artifact"
                and event.get("target", {}).get("name") == "drivesync"
                and event.get("profile", {}).get("test") and event.get("executable")):
            executable = event["executable"]
    if executable is None:
        raise RuntimeError("Cargo did not report the application test executable")
    listing = subprocess.check_output(
        [executable, "--ignored", "--list"], env=env, text=True,
    )
    names = [line.removesuffix(": test") for line in listing.splitlines()
             if line.endswith(": test")]
    failed = []
    for fixture in FIXTURES:
        matches = [name for name in names if name.endswith("::" + fixture)]
        if len(matches) != 1:
            raise RuntimeError(f"Expected exactly one fixture named {fixture}: {matches}")
        profile = Path(tempfile.mkdtemp(prefix="drivesync-ui-test-gtk-"))
        isolated = env.copy()
        for variable, child in (("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"),
                                ("XDG_CACHE_HOME", "cache")):
            path = profile / child
            path.mkdir(mode=0o700)
            isolated[variable] = str(path)
        isolated.update(GDK_BACKEND=backend, GSK_RENDERER="cairo", DRIVESYNC_UI_PREVIEW_DIR=str(output))
        with (output / (fixture + ".log")).open("w") as log:
            try:
                result = subprocess.run(
                    [executable, matches[0], "--exact", "--ignored", "--nocapture"],
                    env=isolated, stdout=log, stderr=subprocess.STDOUT, timeout=60,
                ).returncode
            except subprocess.TimeoutExpired:
                result = 124
        print(f"{'PASS' if result == 0 else 'FAIL'} {fixture}", flush=True)
        if result:
            failed.append(fixture)
    print(f"{len(FIXTURES) - len(failed)}/{len(FIXTURES)} passed; logs: {output}", flush=True)
    return bool(failed)


def run_headless(command, output, monitor="1280x960"):
    """Supply real compositor frames without borrowing the user's visible desktop."""
    for executable in ("dbus-run-session", "mutter"):
        if shutil.which(executable) is None:
            raise RuntimeError(f"--headless requires an installed {executable}")
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    if not runtime:
        raise RuntimeError("--headless requires XDG_RUNTIME_DIR")
    display = "drivesync-gtk-" + uuid.uuid4().hex
    socket = Path(runtime) / display
    log_path = output / "compositor.log"
    with log_path.open("w") as log:
        compositor = subprocess.Popen(
            ["dbus-run-session", "--", "mutter", "--headless", "--no-x11",
             f"--wayland-display={display}", f"--virtual-monitor={monitor}"],
            stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
        )
        try:
            deadline = time.monotonic() + 15
            while not socket.exists():
                if compositor.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError(f"Isolated compositor did not start; see {log_path}")
                time.sleep(0.05)
            env = os.environ.copy()
            env["WAYLAND_DISPLAY"] = display
            return subprocess.run(command, env=env).returncode
        finally:
            # Only the process group created above belongs to this test run.
            try:
                os.killpg(compositor.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                compositor.wait(timeout=10)
            except subprocess.TimeoutExpired:
                os.killpg(compositor.pid, signal.SIGKILL)
                compositor.wait()
            socket.unlink(missing_ok=True)
            Path(str(socket) + ".lock").unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fixture", action="append", help="Run only this named fixture; repeat for several")
    parser.add_argument("--headless", action="store_true",
                        help="Use an isolated Mutter Wayland compositor with a virtual monitor")
    parser.add_argument("--app", help="Installed DriveSync app supplying the SDK/portal identity")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--inside-sdk", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.inside_sdk:
        if args.fixture:
            global FIXTURES
            FIXTURES = tuple(args.fixture)
        return run_inside_sdk(args.output)
    app = args.app
    for candidate in ([app] if app else ["com.rtosta.DriveSync.Devel", "com.rtosta.DriveSync"]):
        metadata = subprocess.run(
            ["flatpak", "info", "--show-metadata", candidate],
            capture_output=True, text=True,
        )
        if metadata.returncode == 0 and any(
                line.startswith("sdk=org.gnome.Sdk/") and line.endswith("/50")
                for line in metadata.stdout.splitlines()
        ):
            app = candidate
            break
    else:
        raise RuntimeError("An installed DriveSync app configured with GNOME SDK 50 is required")
    output = args.output.expanduser().resolve() if args.output else Path(tempfile.mkdtemp(
        prefix="drivesync-gtk-checks-", dir=Path.home() / ".cache",
    ))
    output.mkdir(parents=True, exist_ok=True)
    cargo_home = Path.home() / ".cargo"
    command = [
        "flatpak", "run", "--devel", "--command=python3",
        f"--filesystem={ROOT}", f"--filesystem={cargo_home}", f"--filesystem={output}",
        f"--env=CARGO_HOME={cargo_home}", app, str(Path(__file__).resolve()),
        "--inside-sdk", "--output", str(output),
    ]
    for fixture in args.fixture or []:
        command.extend(["--fixture", fixture])
    if args.headless:
        return run_headless(command, output)
    return subprocess.run(command).returncode


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (RuntimeError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
