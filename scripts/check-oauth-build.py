#!/usr/bin/env python3
"""Ensure release packaging never provisions shared OAuth credentials."""
import json
import sys
from pathlib import Path
root = Path(__file__).resolve().parents[1]
manifest = (root / "flatpak/com.rtosta.DriveSync.yml").read_text()
workflow = (root / ".github/workflows/production-flatpak.yml").read_text()
for forbidden in ("production.json", "GOOGLE_OAUTH_PRODUCTION_JSON", "DRIVESYNC_BUILD_GOOGLE_OAUTH_FILE", "DRIVESYNC_REQUIRE_GOOGLE_OAUTH"):
    assert forbidden not in manifest + workflow, f"Shared OAuth provisioning found: {forbidden}"
assert "install -Dm644 data/oauth/" not in manifest
local_builder = (root / "scripts/prepare-flatpak-manifest.py").read_text()
assert '"data/oauth"' in local_builder
assert "CARGO_NET_OFFLINE: 'true'" in manifest
assert "cargo build --release --locked --offline" in manifest
assert "build-args:" not in manifest
assert 'test ! -e "$RUNNER_TEMP/flatpak-build/files/share/drivesync/oauth.json"' in workflow
if len(sys.argv) > 1:
    artifact = Path(sys.argv[1])
    assert artifact.is_dir(), "Expected built application files directory"
    assert not list(artifact.rglob("*oauth*.json")), "OAuth JSON found in release artifact"
    for path in artifact.rglob("*.json"):
        try:
            value = json.loads(path.read_text())
        except (ValueError, UnicodeError):
            continue
        if isinstance(value, dict):
            assert "client_id" not in value, "OAuth client found in release JSON"
            for kind in ("installed", "web"):
                client = value.get(kind)
                assert not isinstance(client, dict) or "client_id" not in client, "OAuth client found in release JSON"
print("Release packaging contains no shared OAuth provisioning.")
