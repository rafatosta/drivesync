# Installation and user guide

This guide covers downloads, installation, account setup, optional desktop
extensions and synchronization behavior. For a short overview, see the
[main README](../README.md). Build and release procedures are in the
[development guide](DEVELOPMENT.md).

## Download and installation

Experimental Flatpak builds are intended for **x86_64 Linux** (64-bit Intel and AMD).

Check [GitHub Releases](https://github.com/drivesync-org/drivesync/releases) for published versions. Experimental builds can also be downloaded from successful [Production Flatpak workflow runs](https://github.com/drivesync-org/drivesync/actions/workflows/production-flatpak.yml) when available.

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

Follow the installation instructions in each integration repository. GNOME Shell can show basic status without sharing details. Enable **Share Synchronization Details** under **Preferences → Desktop Integration** for account display names and Nautilus file and folder states. This makes names and local folder paths available to other applications in your session. KDE/Dolphin integration is not included in this Alpha.

## System requirements

- A Linux desktop with Flatpak support on x86_64.
- GNOME 50 Flatpak runtime, installed automatically as needed.
- A working desktop Secret Service and XDG Desktop Portal for credential storage, folder access and desktop integration.
- A Google account, internet access and a web browser for authorization and online documents.

GNOME is the primary desktop target. Compatibility with other desktop environments depends on their system services and has not been comprehensively validated.

## Synchronization and safety

DriveSync only synchronizes configured folders. Each account supports one local and remote synchronization root pair.

Deletion propagation is enabled by default, with explicit confirmation for each proposed deletion. Missing folder access is not treated as evidence of deletion. Unsupported operations and uncertain changes may require user attention. Do not modify the reserved `.drivesync` directory inside a synchronization root.

On-demand files require a connection to download their contents, and native Google documents require online access for editing. Some Google file types and shortcuts are unsupported. Google Drive is the only supported cloud provider; other providers are not included.

See [validation and known limitations](VALIDATION.md) for technical acceptance requirements and remaining validation gaps.
