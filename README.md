# DriveSync

**Cloud file synchronization for Linux — currently supporting Google Drive.**

DriveSync is a free and open-source desktop application built with Rust, GTK4 and Libadwaita. It follows GNOME design guidelines and can also be used on other Linux desktop environments.

Connect multiple Google accounts, configure synchronization folders and monitor file synchronization from a single application.

> DriveSync is under active development. Experimental builds are available for testing; they are not stable releases. Back up important files before testing.

## Features

| Feature | Description |
| --- | --- |
| Multiple accounts | Independent credentials, settings, inventory and synchronization state for each account. |
| Bidirectional synchronization | Upload and download supported files, synchronize content changes, create folders and propagate verified renames and moves within configured scopes. |
| Synchronization dashboard | Global status across accounts and individual account status, with operation progress and attention indicators. |
| Transfer monitoring | File transfer quantities, percentage and speed when measurable; indeterminate progress when a total is unavailable. |
| Recent activity | Toggleable sidebar showing recent confirmed file operations for the selected account. |
| Conflict management | Review conflicts and make assisted resolution choices while preserving evidence and checking revisions. |
| Google Workspace documents | Read-only local HTML links for supported native documents, opening the online documents rather than editing their contents offline. |
| Recoverable deletion | Optional trash propagation, subject to authorization and safety checks. Permanent deletion is prohibited. |
| Background operation | Synchronization can continue independently of the selected account page while the application is running, subject to desktop permissions and scope availability. |

## Synchronization and safety

DriveSync synchronizes explicitly configured folders. Each account currently supports one configured synchronization root. Scope identity checks, persistent inventory and verified operation receipts help prevent unintended changes.

- Accounts and synchronization scopes are isolated.
- Missing access or incomplete observations are not treated as proof of deletion.
- Trash propagation is disabled by default and requires explicit authorization and recoverable evidence.
- Unsupported operations or uncertain effects can be deferred or require intervention.
- A completed transfer or idle worker does not by itself establish that the entire scope is synchronized.

The inventory is stored in private application storage. A matching root identity proof and a marker in the reserved `.drivesync` directory protect the association with the configured local root. Do not manually modify this directory.

See [validation and known limitations](docs/VALIDATION.md) for acceptance gaps, including limitations of sandbox trash transport and real-account testing.

## Download and install the experimental Flatpak

Prebuilt packages are available for **x86_64 Linux systems** (64-bit Intel/AMD) through [Production Flatpak on GitHub Actions](https://github.com/rafatosta/drivesync/actions/workflows/production-flatpak.yml). Each successful build from `main` provides an experimental installer; these packages are not stable releases.

### Download

1. Sign in to GitHub. GitHub requires an account to download workflow artifacts.
2. Open [Production Flatpak](https://github.com/rafatosta/drivesync/actions/workflows/production-flatpak.yml) and select the newest successful run on `main` (green check mark).
3. Scroll to **Artifacts** and download `DriveSync-experimental-x86_64-<commit>`.
4. Extract the downloaded ZIP. It contains the `.flatpak` installer, a `.sha256` checksum, and `INSTALL.txt`.

The commit identifier in the filename identifies the source used to build the package. Artifacts are retained for 30 days and may expire. If the latest run failed or is still running, use an earlier successful run with an available artifact.

### Install and run

Install Flatpak using your Linux distribution's package manager, or follow the [Flatpak setup guide](https://flatpak.org/setup/). Then add Flathub for the required GNOME runtime:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
```

Open a terminal in the extracted folder, containing only one extracted build. The `*` in the commands below automatically matches the commit identifier in the filename:

```sh
sha256sum -c DriveSync-experimental-x86_64-*.flatpak.sha256
flatpak install --user ./DriveSync-experimental-x86_64-*.flatpak
flatpak run com.rtosta.DriveSync
```

Continue with installation only if the checksum reports `OK`. Flatpak may download the required runtime during installation. You can also launch **DriveSync** from your desktop's application menu.

Read the short setup guide and its links, then check **I have read the steps** to enable credential creation and import. Choose **Create personal credentials** and use the Google account you want to sync. Create a Personal Mode Desktop client and download its JSON. In that same project, confirm **Google Drive API** is enabled under **APIs & Services → Library**; automatic enablement can fail while credential creation still succeeds. Then choose **Import credentials**. Authorization opens automatically in your system browser. Each Google account needs its own credentials; the same account can reuse its JSON on another computer. Credentials and tokens remain in your system secret store. Do not share the JSON.

### Google sign-in status

Releases contain no shared OAuth client. Google Personal Mode authorizes only the account that created the client and is exempt from public OAuth verification; this does not mean DriveSync is publicly certified by Google. API quotas and institutional administrator restrictions still apply. If the setup URL changes, open Google Auth Platform, create a Personal project and Desktop client, and enable Google Drive API manually. If DriveSync detects a disabled Drive API while choosing folders, it opens the official activation page in your browser, selecting the project when Google supplies its identifier. Click **Enable**, wait for propagation and choose the folder again; the app never enables services or accepts Google terms for you.

Existing accounts using the old shared client must import personal credentials and authorize the same account again; synchronization configuration and inventory are preserved.

### Update or uninstall

These standalone bundles do not provide automatic updates. To update, download and extract a newer successful build, verify its checksum, and run the same `flatpak install --user ./...flatpak` command with the new filename. Accept the update prompt.

To uninstall:

```sh
flatpak uninstall --user com.rtosta.DriveSync
```

To report a problem, include the commit identifier from the installer filename and your Linux distribution and desktop environment. Do not attach OAuth tokens or private files.

## Install the local checkout

Build and install for the current user:

```sh
./scripts/install-user.sh normal
# Or install the development variant:
./scripts/install-user.sh devel
```

The script checks and installs missing dependencies: Flatpak (using apt-get, dnf,
pacman or zypper, with administrative privileges when needed), the user Flathub
remote, Flatpak Builder, and the runtime, SDK and extensions declared in the
selected manifest. Package managers may ask for confirmation. It uses the host
`flatpak-builder` when available; otherwise it installs `org.flatpak.Builder`
for the current user. On other distributions, install Flatpak before running it.
The normal variant requires personal credentials imported at runtime. Development
can use `data/oauth/development.json` or `DRIVESYNC_GOOGLE_OAUTH_FILE`; these
bootstrap overrides are ignored by the production app. Builds use separate
directories under `_build/`; repeating the command updates the selected variant.
The normal and development apps use separate application IDs and account storage.
Close an existing instance before launching the installed update:

```sh
flatpak run com.rtosta.DriveSync
# Development variant:
flatpak run com.rtosta.DriveSync.Devel
```

## Architecture and development

DriveSync separates the desktop interface from its Rust synchronization Engine. Local and remote observation, context and file analysis, orchestration, operations, persistent inventory and provider-specific behavior have distinct responsibilities.

The interface consumes public Engine-wide and account-scoped synchronization views. Selecting a different account does not stop other account workers.

Development and validation use the GNOME 50 Flatpak SDK and the Rust extension defined in the manifests. The production workflow runs formatting, Clippy, workspace tests and documentation checks before packaging. Controlled tests do not replace installed-app and real-provider acceptance.

Technical documentation:

- [Documentation index](docs/README.md)
- [Engine architecture](docs/engine/README.md)
- [Public synchronization API](docs/SYNCHRONIZATION_API.md)
- [Synchronization dashboard](docs/GUI_ARCHITECTURE.md)
- [Validation and known limitations](docs/VALIDATION.md)

## Support development

DriveSync is free and open source, developed and maintained in my spare time. If you find the project useful, you can support its development using the same donation channels as ZapZap:

| Method | Link |
| --- | --- |
| GitHub Sponsors | [Sponsor on GitHub](https://github.com/sponsors/rafatosta) |
| Ko-fi | [Support on Ko-fi](https://ko-fi.com/rafaeltosta) |
| PayPal | [Donate with PayPal](https://www.paypal.com/donate/?business=E7R4BVR45GRC2) |
| Wise | [Donate with Wise](https://wise.com/pay/me/rafaelt2487) |
| Pix (Brazil) | [Donate with Pix](https://nubank.com.br/pagar/3c3r2/LS2hiJJKzv) |

All contributions are voluntary. DriveSync remains free and open source.

## License and copyright

Copyright (C) 2026 Rafael Tosta Santos.

DriveSync is free software distributed under the **GNU General Public License, version 3.0 only (GPL-3.0-only)**. You may use, study, modify, and redistribute it under the terms of that license. See the [LICENSE](LICENSE) file for the full license text.

## Feedback

Found a problem or have a suggestion? [Open an issue](https://github.com/rafatosta/drivesync/issues).

DriveSync is an independent project and is not affiliated with Google.

## Build identification

About, Welcome, and the account sidebar display the package version and source
revision, for example `0.1.0 (a1b2c3d)`. About's troubleshooting information
contains the full revision. Both Flatpak application IDs use the same format.
`-modified` indicates changes to tracked files; untracked and ignored files are
not included in this check. The revision identifies source code, not a unique
build invocation.

The build detects Git metadata automatically, including the local directory
sources copied by the current Flatpak manifests. When packaging sources without
Git metadata, set `DRIVESYNC_BUILD_REVISION` in the build environment to the full
commit hash (optionally followed by `-modified`) before running Cargo. In a
Flatpak manifest, set it under the module's `build-options.env`. Without Git or
an explicit revision, the app displays `unknown`. No Git access is needed at
runtime.
