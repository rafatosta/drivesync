#!/usr/bin/env python3
"""Derive local/CI production manifests without editing the Flathub manifest."""

import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import tomllib


ROOT = Path(__file__).resolve().parents[1]
CHECKS = [
    "cargo fmt --all --check",
    "cargo clippy --locked --offline --workspace --all-targets -- -D warnings",
    "cargo test --locked --offline --workspace",
    "cargo doc --locked --offline --workspace --no-deps --document-private-items",
    "cargo test --locked --offline --workspace --doc",
]


def check_cargo_sources(root):
    """Reject stale or missing registry archives before a build starts."""
    lock = tomllib.loads((root / "Cargo.lock").read_text())
    expected = {}
    for package in lock["package"]:
        source = package.get("source")
        if source is None:
            continue
        if source != "registry+https://github.com/rust-lang/crates.io-index":
            raise ValueError("Review the Cargo source checker before adding non-crates.io dependencies")
        name, version = package["name"], package["version"]
        expected[f"cargo/vendor/{name}-{version}"] = (
            f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
            package["checksum"],
        )
    sources = json.loads((root / "flatpak/cargo-sources.json").read_text())
    actual = {s["dest"]: (s["url"], s["sha256"]) for s in sources if s["type"] == "archive"}
    if actual != expected:
        raise ValueError("cargo-sources.json differs from Cargo.lock; regenerate with flatpak-cargo-generator")


def prepare(manifest, root, *, local, tag=None, commit=None, validate=False):
    module = next(m for m in manifest["modules"] if m["name"] == "drivesync")
    source = module["sources"][0]
    if source["type"] != "git" or source["url"] != "https://github.com/drivesync-org/drivesync.git":
        raise ValueError("Expected the official production Git source")
    if local:
        module["sources"][0] = {
            "type": "dir",
            "path": str(root),
            "skip": [".git", "data/oauth", "target", "_build", ".flatpak-builder", "__pycache__"],
        }
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
        if subprocess.check_output(["git", "status", "--porcelain", "--untracked-files=no"], cwd=root):
            revision += "-modified"
        module["build-options"]["env"]["DRIVESYNC_BUILD_REVISION"] = revision
    else:
        if not re.fullmatch(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-(alpha|beta|rc)\.(0|[1-9][0-9]*))?", tag or ""):
            raise ValueError("Invalid release tag")
        if not re.fullmatch(r"[0-9a-f]{40}", commit or ""):
            raise ValueError("A release requires its full Git commit")
        source.update(tag=tag, commit=commit)
        module["build-options"]["env"]["DRIVESYNC_BUILD_REVISION"] = commit
    if validate:
        module["build-commands"] = CHECKS + module["build-commands"]
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--local", action="store_true", help="Build the current checkout")
    mode.add_argument("--tag", help="Build a published release tag")
    parser.add_argument("--commit", help="Commit resolved from the release tag")
    parser.add_argument("--validate", action="store_true", help="Include SDK tests and lint checks")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.local and args.commit:
        parser.error("--commit is only valid with --tag")
    try:
        check_cargo_sources(ROOT)
        builder = ["flatpak-builder"] if shutil.which("flatpak-builder") else ["flatpak", "run", "org.flatpak.Builder"]
        manifest = json.loads(subprocess.check_output(
            builder + ["--show-manifest", str(ROOT / "flatpak/com.rtosta.DriveSync.yml")], text=True
        ))
        manifest = prepare(manifest, ROOT, local=args.local, tag=args.tag, commit=args.commit, validate=args.validate)
    except (ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Manifest preparation failed: {error}\n")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    main()
