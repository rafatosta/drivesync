#!/usr/bin/env python3
"""Run after cargo test --no-run, inside the SDK with an isolated GTK display.

Exercise DesktopAppInfo -> private D-Bus service -> existing setup window.
No production application, credentials or account data are accessed.
"""
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import time


def launch(desktop):
    import gi
    gi.require_version('GioUnix', '2.0')
    from gi.repository import GioUnix, GLib

    # Keep the launching connection alive until asynchronous activation completes.
    GioUnix.DesktopAppInfo.new_from_filename(desktop).launch_uris(
        ['drivesync://return'], None)
    report = Path(os.environ['XDG_DATA_HOME']) / 'activated'
    deadline = time.monotonic() + 5
    while not report.exists() and time.monotonic() < deadline:
        while GLib.MainContext.default().pending():
            GLib.MainContext.default().iteration(False)
        time.sleep(0.05)
    assert report.read_text() == 'existing-setup-presented'
    print('DesktopAppInfo -> D-Bus service -> existing setup window: passed')


def main():
    repo = Path(__file__).resolve().parents[2]
    binary = max((p for p in (repo / 'target/debug/deps').glob('drivesync-*')
                  if p.is_file() and os.access(p, os.X_OK)),
                 key=lambda p: p.stat().st_mtime)
    with tempfile.TemporaryDirectory(prefix='drivesync-return-service-') as temporary:
        profile = Path(temporary)
        data = profile / 'share'
        app_id = 'com.rtosta.DriveSync.ReturnServiceFixture'
        service = data / 'dbus-1/services' / (app_id + '.service')
        service.parent.mkdir(parents=True)
        command = shlex.join([
            str(binary), '--exact',
            'application::background::tests::oauth_return_service_fixture',
            '--ignored', '--nocapture'])
        service.write_text(f'[D-BUS Service]\nName={app_id}\nExec={command}\n')
        desktop = data / 'applications' / (app_id + '.desktop')
        desktop.parent.mkdir(parents=True)
        # A successful test must use D-Bus, not the desktop Exec fallback.
        desktop.write_text('[Desktop Entry]\nType=Application\nName=Return fixture\n'
                           'Exec=/bin/false %U\nDBusActivatable=true\n')
        environment = dict(os.environ, XDG_DATA_HOME=str(data),
                           XDG_CONFIG_HOME=str(profile / 'config'),
                           DRIVESYNC_RETURN_SERVICE_TEST='1')
        subprocess.run(['dbus-run-session', '--', sys.executable, __file__,
                        '--launch', str(desktop)], check=True,
                       env=environment, timeout=15)


if __name__ == '__main__':
    if '--launch' in sys.argv:
        launch(sys.argv[-1])
    else:
        main()
