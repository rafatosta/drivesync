<p align="center">
  <img src="data/icons/hicolor/scalable/apps/com.rtosta.DriveSync.svg" width="128" alt="DriveSync icon">
</p>

<h1 align="center">DriveSync</h1>

<p align="center"><strong>Cloud file synchronization for Linux.</strong></p>

<p align="center">
  <a href="https://drivesync-org.github.io/">Website</a> ·
  <a href="https://github.com/drivesync-org/drivesync/releases">Releases</a> ·
  <a href="https://github.com/drivesync-org/drivesync/issues">Feedback</a>
</p>

DriveSync is a free and open-source desktop application for keeping your local files and Google Drive in sync. Connect multiple accounts, choose which folders to synchronize and monitor their status from a single application.

Built with Rust, GTK4 and Libadwaita, DriveSync follows GNOME design guidelines and can also be used on other Linux desktops with compatible system services.

> **Experimental software:** DriveSync is under active development. Back up important files and start with a dedicated test folder before synchronizing valuable data.

## Features

| Feature | Description |
| --- | --- |
| Multiple accounts | Connect and synchronize multiple Google accounts independently. |
| Folder selection | Choose a local folder and a Google Drive folder for each account. |
| Synchronization direction | Choose bidirectional synchronization, download only or upload only. |
| On-demand files | Save disk space by keeping remote files as lightweight placeholders and downloading them when opened. |
| Google Workspace documents | Open native Docs, Sheets, Slides, Forms and Drawings in your browser through local document references. |
| File synchronization | Synchronize supported file changes, folder creation, renames and moves within the selected folders. |
| Conflict management | Automatically rename incoming files with conflicting names and review content conflicts with options to keep the local version, remote version or both. |
| Recoverable deletion | Propagate supported deletions through the trash, with confirmation by default. DriveSync does not permanently delete synchronized items. |
| Concurrent transfers | Process independent synchronization operations concurrently. |
| Synchronization dashboard | Monitor overall synchronization health, individual accounts, pending operations and items requiring attention. |
| Transfer progress | View transfer progress and speed when available. |
| Recent activity | Review recent confirmed file operations for each account. |
| Background synchronization | Keep synchronization running while using other applications, subject to desktop permissions. |
| Personal Google authorization | Connect using your own Google OAuth credentials, stored with the desktop secret service. |
| Desktop integration | Optional GNOME Shell and Nautilus extensions provide synchronization status outside the application. |

## Download and installation

Experimental Flatpak builds are intended for **x86_64 Linux** (64-bit Intel and AMD).

Check [GitHub Releases](https://github.com/drivesync-org/drivesync/releases) for published versions. Experimental builds can also be downloaded from successful [Production Flatpak workflow runs](https://github.com/drivesync-org/drivesync/actions/workflows/production-flatpak.yml) when available.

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

To download a workflow build, sign in to GitHub, select a successful run on `main` and download its `DriveSync-<commit>-x86_64` artifact. Extract the ZIP containing the Flatpak bundle and checksum. Workflow artifacts expire after 30 days.

Install Flatpak using your distribution's package manager or the [Flatpak setup guide](https://flatpak.org/setup/), then add Flathub for the required runtime:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
```

Open a terminal in the directory containing a single downloaded bundle and its checksum:

```sh
sha256sum -c DriveSync-*.flatpak.sha256
```

Continue only if the checksum reports `OK`:

```sh
flatpak install --user ./DriveSync-*.flatpak
flatpak run com.rtosta.DriveSync
```

You can also launch DriveSync from your desktop's application menu. The Flathub remote is used for runtime dependencies; DriveSync itself is not advertised as available on Flathub.

### Update or uninstall

Standalone Flatpak bundles do not update automatically. To update, close DriveSync, download a newer bundle, verify its checksum and repeat the installation command.

To uninstall:

```sh
flatpak uninstall --user com.rtosta.DriveSync
```

## Getting started

1. Open DriveSync and start adding a Google account.
2. Read the in-app setup guide and check **I have read the steps**.
3. Select **Create personal credentials**, sign in to the Google account you want to synchronize and create a Personal Mode Desktop OAuth client.
4. Download its JSON credentials and confirm that the Google Drive API is enabled in the same project under **APIs & Services → Library**.
5. Select **Import credentials** in DriveSync and authorize access in your browser.
6. Choose your local and remote folders, review synchronization preferences and complete setup.

Each Google account needs its own personal credentials. The same account can reuse its credentials on another computer. Keep the JSON private.

DriveSync does not ship a shared OAuth client. Google Personal Mode is intended for the account that created the client; it is not public certification of DriveSync by Google. Google API quotas and institutional account restrictions may apply.

If the credential creation link changes, use [Google Auth Platform](https://console.cloud.google.com/auth/overview) to create a Personal project and Desktop client. If the Drive API is disabled, enable it in the browser and retry folder selection. Existing users of the former shared client must import personal credentials and authorize the same account again; their synchronization configuration and inventory are preserved.

### On-demand files

Enable on-demand synchronization in the account preferences to keep supported remote files as local `.dsync` placeholders. Open a placeholder to download the file and launch it with your default application.

Native Google Workspace documents are represented by local DriveSync references and open in your browser. They are not offline copies or exported Office documents.

## Desktop integration

DriveSync works without extensions. Optional integrations provide additional desktop feedback:

| Integration | Description |
| --- | --- |
| [GNOME Shell](https://github.com/drivesync-org/gnome-shell) | Monitor global and per-account synchronization status from GNOME Quick Settings. |
| [Nautilus](https://github.com/drivesync-org/nautilus) | Identify managed folders and synchronization states through file-manager emblems and access DriveSync from context actions. |

Follow the installation instructions in each integration repository. Enable **Share Synchronization Details** in DriveSync preferences under **Desktop Integration** to share live synchronization details with compatible extensions.

## System requirements

- A Linux desktop with Flatpak support on x86_64.
- GNOME 50 Flatpak runtime, installed automatically as needed.
- A working desktop Secret Service and XDG Desktop Portal for credential storage, folder access and desktop integration.
- A Google account, internet access and a web browser for authorization and online documents.

GNOME is the primary desktop target. Compatibility with other desktop environments depends on their system services and has not been comprehensively validated.

## Synchronization and safety

DriveSync only synchronizes configured folders. Each account supports one local and remote synchronization root pair.

Deletion propagation is enabled by default, with explicit confirmation for each proposed deletion. Missing folder access is not treated as evidence of deletion. Unsupported operations and uncertain changes may require user attention. Do not modify the reserved `.drivesync` directory inside a synchronization root.

On-demand files require a connection to download their contents, and native Google documents require online access for editing. Some Google file types and shortcuts are unsupported.

See [validation and known limitations](docs/VALIDATION.md) for technical acceptance requirements and remaining validation gaps.

## Development

Build and install from a local checkout:

```sh
./scripts/install-user.sh normal
# Separate development installation:
./scripts/install-user.sh devel
```

The script prepares the required Flatpak build environment. Production and development variants use separate application IDs and account storage.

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

The production manifest targets `v0.1.0-alpha.1`; that tag must be published
before building it directly for Flathub. Once published, pin its resolved commit
alongside `tag` in the Git source. Align both Cargo versions and the lockfile
with the MetaInfo release before tagging. The release workflow pins its source
to the event's tag and commit. Local production installation uses
`scripts/prepare-flatpak-manifest.py --local` internally to build the current
checkout with the same offline dependencies; the Devel manifest keeps its
separate development build method.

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

See the [technical documentation index](docs/README.md) for Engine architecture, development requirements, desktop integration and the test Harness.

## Feedback

[Report a problem or suggest an improvement](https://github.com/drivesync-org/drivesync/issues).

Include your Linux distribution, desktop environment, DriveSync version and source revision (available in **About**), steps to reproduce and relevant error messages. Do not share credentials, tokens or private files.

## Support development

DriveSync is free and open source, developed and maintained in my spare time. You can support its development through:

| Method | Link |
| --- | --- |
| GitHub Sponsors | [Sponsor on GitHub](https://github.com/sponsors/rafatosta) |
| Ko-fi | [Support on Ko-fi](https://ko-fi.com/rafaeltosta) |
| PayPal | [Donate with PayPal](https://www.paypal.com/donate/?business=E7R4BVR45GRC2) |
| Wise | [Donate with Wise](https://wise.com/pay/me/rafaelt2487) |
| Pix (Brazil) | [Donate with Pix](https://nubank.com.br/pagar/3c3r2/LS2hiJJKzv) |

All contributions are voluntary.

## License

Copyright (C) 2026 Rafael Tosta Santos.

DriveSync is distributed under the [GNU General Public License, version 3.0 only (GPL-3.0-only)](LICENSE).

DriveSync is an independent project and is not affiliated with Google.
