# GUI architecture

## Purpose

The desktop interface provides account configuration, synchronization monitoring and user interaction with DriveSync. The Engine owns synchronization decisions and execution.

## Technologies

Rust, GTK4, Libadwaita and GLib. Follow the GNOME Human Interface Guidelines, accessibility and internationalization requirements.

## Responsibilities and boundaries

- Application composition owns startup, shutdown and nonvisual service integration.
- Navigation owns page selection and account context.
- Pages compose components, subscribe to public Engine views and route user actions.
- Autonomous components own their widgets, presentation state and visual lifecycle. They receive explicit input data and expose actions or callbacks; they do not independently access providers, persistence or private Engine internals.
- Shared presentation adapters translate public contracts into visual models without implementing synchronization policy.
- Keep reusable components independent of their consumers. Keep page-specific elements private to their owner and avoid speculative abstractions.

## Google account authorization

Production accounts use user-provided Desktop OAuth credentials created through Google Personal Mode. Shared bootstrap credentials are available only in the development application profile and are never included in release artifacts. The GUI opens the system browser and selects the JSON through the file portal; it does not interpret credentials or handle tokens. Import automatically starts authorization. A session-only acknowledgement of the linked setup guide gates personal credential actions. When a user-initiated folder read detects a disabled API, the application opens the fixed-origin recovery page provided by the Engine; enabling services and accepting Google terms remain user actions.

The GUI presents only progress, safe errors and opaque authorization handles. Account identity and credential replacement remain in account management; the GUI does not infer identity from the JSON or inspect Google browser pages.

## Synchronization presentation

Home represents all accounts; account pages represent the selected account. Functional synchronization health is distinct from ongoing activities. Idle workers do not establish convergence. Present confirmed results, pending problems and uncertainty according to public Engine evidence.

User decisions about conflicts are routed through public Engine contracts. The GUI does not independently resolve conflicts or infer destructive actions.

Remote file-name collisions are resolved by the Engine and do not offer a manual choice in the diagnostic page. The page reports operational failures and continues to expose explicit review for content conflicts.

## Technical references

Use Rustdoc and source modules for component contracts and implementation details. See [public synchronization views](SYNCHRONIZATION_API.md) and [desktop integration](DESKTOP_INTEGRATION.md) for consumer contracts.

Update this document only when architectural responsibilities, technologies or principles change.
