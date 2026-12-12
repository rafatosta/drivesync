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

DriveSync follows GNOME design guidelines and can also be used on other Linux desktops with compatible system services.

> **Experimental Alpha:** DriveSync is under active development. Back up important files and start with a dedicated test folder before synchronizing valuable data.

## Features

- Synchronize multiple Google accounts independently.
- Choose local and remote folders, with bidirectional, download-only or upload-only synchronization.
- Save disk space with on-demand files and open Google Workspace documents in your browser.
- Review conflicts and send supported deletions to the trash.
- Monitor synchronization status, transfers and recent activity.
- Keep synchronization running in the background, subject to desktop permissions.
- Add optional [GNOME Shell](https://github.com/drivesync-org/gnome-shell) and [Nautilus](https://github.com/drivesync-org/nautilus) extensions. DriveSync works without them.

## Install and get started

Download a Flatpak for **x86_64 Linux** from [GitHub Releases](https://github.com/drivesync-org/drivesync/releases) when available.
Follow the [installation and user guide](docs/USER_GUIDE.md) for installation, updates and account setup.

You need a Google account and your own Google OAuth credentials; the application guides you through setup. DriveSync is not currently distributed through Flathub.

## Current limitations

Google Drive is the only supported cloud provider. Each account uses one local and remote folder pair. On-demand downloads and Google Workspace documents require internet access. GNOME is the primary desktop target; KDE/Dolphin integration is not included in this Alpha.

See the [user guide](docs/USER_GUIDE.md) for requirements and synchronization behavior.

## Developers and contributing

Third-party applications and extensions can communicate with DriveSync through its **public D-Bus API** to read synchronization status and shared file information. See the [API documentation](docs/DESKTOP_INTEGRATION.md).

For builds, see [Development](docs/DEVELOPMENT.md). To contribute feedback, translations, documentation or code, see [Contributing](CONTRIBUTING.md) and the [documentation index](docs/README.md).

## Feedback

[Report a problem or suggest an improvement](https://github.com/drivesync-org/drivesync/issues). Include your DriveSync version and reproduction steps; do not share credentials or private files.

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
