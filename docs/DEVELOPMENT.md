# Development and packaging

DriveSync is built with Rust, GTK4 and Libadwaita. This guide covers local builds,
Flatpak packaging and maintainer release procedures. For third-party applications
using the public session-bus API, start with the [D-Bus contract](DESKTOP_INTEGRATION.md)
instead. See [Contributing](../CONTRIBUTING.md) for contribution guidelines.

Run the commands below from the repository root. Rust tools run inside the
Flatpak SDK specified by `flatpak/com.rtosta.DriveSync.Devel.yml`; do not use host
Rust tools as a fallback. See [Validation](VALIDATION.md) for checks and test selection.

## Local builds

Build and install from a local checkout:

```sh
./scripts/install-user.sh normal
# Separate development installation:
./scripts/install-user.sh devel
```

The script prepares the required Flatpak build environment. Production and development variants use separate application IDs and account storage.

## Production Flatpak dependencies

Local production builds require Python 3.11 or later and Flatpak Builder.
Production dependencies are generated from the committed `Cargo.lock`:

```sh
flatpak run --command=flatpak-cargo-generator org.flatpak.Builder \
  Cargo.lock -o flatpak/cargo-sources.json
```

Regenerate and commit `flatpak/cargo-sources.json` whenever the lockfile changes.
Flatpak Builder downloads and verifies these archives before entering the build
sandbox; Cargo then builds with `--release --locked --offline` and no build-time
network permission. The application retains network access at runtime and
accesses synchronization folders through the Document Portal.

## Production source identity

The production manifest targets `v0.1.0-alpha.1`; that tag must be published
before building it directly for Flathub. Once published, pin its resolved commit
alongside `tag` in the Git source. Align both Cargo versions and the lockfile
with the MetaInfo release before tagging. The release workflow pins its source
to the event's tag and commit. Local production installation uses
`scripts/prepare-flatpak-manifest.py --local` internally to build the current
checkout with the same offline dependencies; the Devel manifest keeps its
separate development build method.

## Flathub checks

Strict Flathub package linting is also available on manual workflow runs through
`flathub_checks`; these submission checks are separate from automatic GitHub
bundle publication. The current MetaInfo still needs real screenshot URLs.
The exported repository must also contain the screenshots mirrored by the
Flathub build infrastructure (`--mirror-screenshots-url`). Until that media is
prepared, package linting reports `metainfo-missing-screenshots` and
`appstream-screenshots-not-mirrored-in-ostree`; do not treat a successful offline
build as a completed Flathub submission check.

For local packaging checks without installation:

```sh
python3 scripts/prepare-flatpak-manifest.py --local --validate \
  --output _build/manifests/production-validation.json
flatpak run org.flatpak.Builder --user --force-clean \
  --repo=_build/production-repo _build/production-validation \
  _build/manifests/production-validation.json
flatpak run --command=flatpak-builder-lint org.flatpak.Builder \
  manifest flatpak/com.rtosta.DriveSync.yml
flatpak run --command=flatpak-builder-lint org.flatpak.Builder \
  builddir _build/production-validation
flatpak run --command=flatpak-builder-lint org.flatpak.Builder \
  repo _build/production-repo
```

See the [technical documentation index](README.md) for Engine architecture, development requirements, desktop integration and the test Harness.

## GitHub Releases

Release publication runs only when a `v*` tag is pushed. Supported tags are
`vMAJOR.MINOR.PATCH`, `vMAJOR.MINOR.PATCH-alpha.N`,
`vMAJOR.MINOR.PATCH-beta.N` and `vMAJOR.MINOR.PATCH-rc.N`, without leading
zeros in numeric components. Before tagging, set the exact version (without
`v`, including any pre-release suffix) in both Cargo manifests and `Cargo.lock`,
and add the matching release as the first entry in
both Production and Devel MetaInfo files in `data/`, with its date and release
notes. Keep their descriptions, developer, license and official links aligned.
The release validator rejects inconsistent metadata and missing notes; run it
locally with `python3 .github/scripts/release_metadata.py v0.1.0-alpha.1 --notes /tmp/release-notes.md`
using the intended tag.

After validation, the release workflow runs the production Flatpak build,
formatting checks, Clippy, workspace tests and documentation checks in the SDK.
It publishes `DriveSync-{version}-x86_64.flatpak` and its `.sha256` file, with
notes extracted from the matching MetaInfo entry. Alpha, Beta and RC versions
are GitHub pre-releases; stable versions are regular releases. Validation on
`main`, pull requests to `main` and manual validation runs never publish a release.
