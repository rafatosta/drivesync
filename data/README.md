# Desktop integration assets

Development and production use distinct application IDs, desktop entries, AppStream metadata and Flatpak manifests. Use the matching manifest and installed application identity for desktop integration tests.

Interface artwork lives in `icons/` and `illustrations/`; editable icon masters live in `icons/source/`. Provider branding belongs to the provider.

Use GNOME Builder with the development manifest. Production desktop integration requires installing the Flatpak; running an uninstalled build does not establish portal, launcher or notification behavior.

Background execution and login startup use the desktop Background portal. Permission denial leaves manual operation available. The application does not write host autostart files. Closing the window is distinct from quitting the process.

See [validation](../docs/VALIDATION.md) and the [installation guide](../README.md).

The [screenshot gallery](screenshots/README.md) contains English and Portuguese
images for Flathub and the website, generated with fictional data using
`scripts/screenshots.sh`.
