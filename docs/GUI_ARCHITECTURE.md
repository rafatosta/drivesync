# GUI architecture


## Module ownership

`src/ui/mod.rs` is the crate's GUI entry point. Engine contracts and synchronization decisions
remain in the Engine. GUI modules invoke existing services and public Engine interfaces; their
organization does not introduce another crate, dependencies, persistence or synchronization rules.

| Directory | Responsibility and boundaries |
| --- | --- |
| `components/` | Widgets reusable outside the dashboard: confirmation, connection, folder shortcuts, remote folder picker, application menu and layout primitives |
| `dashboard/navigation/` | Dashboard shell composition, Home/account routing, account sidebar, contextual account menu and their lifecycle tests |
| `dashboard/pages/` | Complete destinations: Home, selected-account synchronization, problems/diagnostic, conflicts and duplicate names; page-private controls stay inside the owning page |
| `dashboard/components/` | Independent status card, activities group, operations group, account summaries and recent activity; each owns its widgets and rendering lifecycle |
| `dashboard/presentation/health/` | Functional-health visual vocabulary, shared presentation models and projections of public account/global views and the linked-account roster |
| `dashboard/presentation/activities/` | Account-scoped activity samples, counters and retention projected for Home and account widgets |
| `dashboard/presentation/operations/` | Shared operation projections and formatting consumed by current operations, recent activity and activity count labels |
| `dashboard/restoration/` | Startup loading presentation and its existing account-loading coordination |
| `dashboard/subscription.rs` | Existing GLib task cancellation guard shared by Home and the account page |
| `dashboard/window.rs` | Main application window construction |
| `preferences/` | Preferences presentation; `configuration/` separates account roster composition, folder editing and account management |
| `setup/` | Existing wizard pages, private components, state models and dialog; controller modules separate connection/closing, folder selection and completion |

`AccountsGroup` is an autonomous component used only by Home. Its location does not imply
additional consumers. `SyncStatusCard`, `SyncActivitiesGroup` and `SyncOperationsGroup` remain
independent widgets shared by Home and selected-account synchronization. Recent activity owns
its own list; it reuses the existing operation row for consistent progress rendering.

`widgets.rs` remains a coherent set of generic presentation primitives: an action row, a content
box, a constrained scroller and an SVG image. It has no Engine or storage access. The main menu
remains global because preferences and restoration also use it. The remote picker separates
widget construction (`browser/mod.rs`) from its asynchronous navigation state (`browser/state.rs`).

### Organization and encapsulation

Use a single `name.rs` for a simple module and `name/mod.rs` for a module with private children.
Do not create a sibling `name.rs` and `name/` pair. Keep substantial tests in the owning module's
`tests.rs`; preserve fixture names, assertions and opt-in requirements when moving tests.

Modules are private by default. Dashboard implementation interfaces are bounded by the dashboard
subtree, with narrower parent visibility for private rows, menus and controller methods. Only the
existing application-facing dashboard build/fixture, window and restoration entry points escape
that subtree. Global GUI contracts are bounded by the crate. Reexports at entry points expose
actual component contracts; no facade preserves the removed internal import paths.

For a new component, first identify all actual consumers. Put reusable GUI elements in global
`components/`, dashboard-owned autonomous visuals in `dashboard/components/`, and exclusive
page elements under their page. Keep component-private adapters beside the component. Only
shared projections belong in `presentation/`; they must not decide synchronization, resolve
conflicts, access providers directly or persist data. Prefer responsibility-based subdivisions
with concrete names, without empty directories, speculative components or trivial helper files.

### Differences from the reference layout

- The former `overview.rs` owns the whole dashboard shell, not an individual account page. It
  becomes `navigation/mod.rs`; its account/sidebar menus are private children. There is no
  artificial `account/` wrapper: the existing selected-account page remains `synchronization/`.
- Home and diagnostic remain simple files because their current responsibilities do not require
  private child modules. Other complete pages with children or substantial tests use directories.
- The main menu stays global because it is shared outside the dashboard.
- The setup controller becomes a directory rather than keeping a same-named file beside children.
- The reusable task guard has an explicit dashboard module. Its cancellation behavior is unchanged.

## Synchronization dashboard

The sidebar, account menu, window title and shared account navigation remain the owners of account identity. The synchronization widgets accept public view data without an account selector. See the [public synchronization contract](SYNCHRONIZATION_API.md) for sampling, identities, convergence evidence and retention.

## Data flow

The dashboard opens on Home. Its left sidebar retains Home and account selection. Add Account
remains available in the sidebar header. When the left sidebar is hidden, Add Account and
Preferences shortcuts appear beside its toggle in the content header; they hide when the sidebar
is shown. Both Add Account and Preferences remain in the application
menu. Home and the selected-account dashboard share the
existing responsive split view and independent, persisted recent-activity sidebar. On Home the
sidebar presents active operations and durable confirmed activity from every known account,
labelled by source account. Selecting an account replaces that global history with the selected
account's history. Home places the on-demand operations list above the account summaries.

`SyncStatusCard` is a native action row shared by Home and the account dashboard. It consumes
only `SyncHealth`; its owner supplies navigation for Pending and NeedsAttention. Home owns a
global public-view subscription and the account page retains its account subscription. A
separate adapter interprets the views and ignores operational summary, routine pending work
and transient unconfirmed effects. Unavailability and failures take precedence over actionable
conflicts and intervention. A live, available account needs a prior complete successful audit
in its current worker session before it can be shown as healthy. The audit need not remain
current during normal work: this card describes functional health, not present convergence.
Missing roots, inactive workers, failed confirmation and absent evidence are presented as
NeedsAttention. The global adapter considers all known accounts, and an empty roster cannot
establish health. Because the Engine view does not identify saved configuration separately,
linked but unconfigured accounts are conservatively included as unknown rather than silently
excluded. The GUI's saved-configuration service is not currently joined to this subscription;
its asynchronous lifecycle would need to be integrated to distinguish those accounts. The global problems action lists affected accounts and opens the existing
account-scoped problems page. A closed subscription is not presented as healthy.

Home joins the sidebar's linked-account snapshot to its existing global view by account ID.
Roster changes refresh the shared snapshot; normal publications update existing rows in place.
The list follows sidebar order, preserves row instances and delegates activation to sidebar
selection. A missing view is NeedsAttention, not healthy. Provider metadata comes from the
public catalog. Loading or failure to load the first roster is not shown as an empty roster;
a later refresh failure preserves the last successful snapshot. Remote storage has an optional
presentation contract, but is hidden in production: the public Engine does not expose remote
quota or usage. A zero total cannot define a fraction,
so even if supplied by a future source it is shown as text without a progress bar.

The public view does not identify an account's historical first synchronization. InitialSync
is available for the reusable card and its visual fixture, but the adapter never emits it in
production; startup, worker restart and missing audit are not evidence of a first sync. A future
Engine contract must expose durable first-sync evidence. Distinguishing configured accounts
from linked-only accounts also requires joining the saved GUI configuration or extending the
public Engine view. No Engine API is changed.

The shared synchronization page owns one account cursor. Selection cancels the preceding cursor and its history and detail requests. A generation check rejects callbacks from the previous selection. It subscribes before consuming the initial value. The synchronous initial render and subsequent GLib updates use that cursor, so intervening publications coalesce. The existing account-switch transition surrounds the page change. The Engine handles session replacement and rejects publications from superseded workers. Channel closure hides the removed scope. Dropping a UI subscription leaves the worker running.

## Components

| Component | Public input and presentation |
| --- | --- |
| Folder shortcuts | Two account-bound cards immediately below the health card on the selected-account page. They open the saved local grant or the provider folder URL, present the saved paths, and stay hidden until a completed configuration is available |
| Sync activities | One reusable group immediately below the health card on Home and the account page. Three persistent rows display local observation, remote observation and analysis, with fixed titles, independent counters and accessible status indicators |
| Sync operations | One group presenting only the current file effect for the selected account, with a stable row per account and activity identity and progress for the active work. Home includes the account name; the selected-account page does not. An explicit empty state appears when no operation is active |
| Recent activity sidebar | On Home, active file operations and up to 50 durable confirmed operations from all accounts, naming the source account. On an account page, the same presentation scoped to the selected account with progress, name, operation, size when available and relative time |

The presenter lives in `src/ui/dashboard/presentation/operations`. The pages adapt their existing Engine
subscriptions to operation data; the list does not query the Engine. The adapter orders the
Engine's featured action first, followed by the remaining active file effects. The operations
group presents only the first result, so one current operation is shown instead of a list. The
activity sidebar reuses every active row, so progress, row identity and animation stay consistent
between the page and the sidebar. Rows are reconciled by account and opaque activity key and
retain their widget while the same operation remains current. A missing action removes its row
without implying success. Only file-effect actions are shown; related steps contribute to their
parent, not independent rows. Published recent results are not presented in the operations group;
durable confirmed history remains in the activity sidebar. The group stays visible with an empty
state when no operation is active, and the account page clears its row on selection changes and
subscription closure. The account roster supplies Home labels without provider queries, falling
back to the account ID while the roster is unavailable.

Only compatible live transfer bytes and a positive, valid total define a fraction; the percentage
describes transfer, not the whole operation. Missing totals and non-transfer stages use native
indeterminate progress. The most recent byte quantity can remain visible during later stages, but
not its speed or fraction. Speed is shown only when published for a running transfer. Animation
uses the widget frame clock only while mapped, indeterminate and system animations are enabled.
Names are ellipsized with full-text tooltips. Published snapshots can coalesce very short actions,
and unattached steps are not promoted to operations. No future queue is inferred.

The activities adapter reads account actions and matching attached or unattached steps, retaining the latest observed quantity per activity and account. Because operation reads and detector phases share step kinds, a step outside its matching activity is admitted only when it carries a compatible activity counter; an unmeasured ambiguous step cannot establish activity. When the selected sample has no quantity, another sample of the same action can supply its latest compatible quantity. It uses the Engine's already-consolidated root analysis count in preference to action measurements and never sums related action and step samples. A new worker session clears activity evidence but retains the last count until a new sample replaces it; counts from different sessions are never added. A successful observed outcome, or a newly observed completed-analysis count without a conflicting sample, establishes completion; disappearing work and routine next-observation waits alone do not establish success. Publications may coalesce rapid stages or omit the corresponding outcome, so a completed check can remain unknown. Home consumes only `EngineView.accounts`, removes departed accounts, and sums matching units once per account. Unknown or incompatible units produce a labeled partial value; an empty roster cannot establish completion. Because the Engine does not distinguish linked-only accounts from configured scopes, all known accounts are conservatively included. Values are observation counters, not file totals. The account and Home trackers remain independent and use their existing subscriptions. The selected-account tracker can use a newer quantity observed by the global subscriber for the same account and worker session, without copying status or modifying global data. The public view does not retain completed source counters, so scans completed before either subscriber observes them remain unavailable.

A clickable warning icon beside the recent activity toggle and the health card's action open the selected account problems page. The icon appears only for conflicts, failures or required intervention; routine pending verification and unconfirmed effects alone do not show it. It is hidden when issues clear, selection changes or the account subscription closes.

The selected page only consumes Engine-published convergence. It owns no audit request task, idle-episode trigger or audit cancellation. Switching accounts, dropping subscriptions or closing the window does not schedule or cancel verification while the Engine remains active. The application background-execution policy is unchanged.

## Details and interaction

Synchronization problems shows actionable published issues and all persisted conflicts in one page. The problems page filters routine observation and verification waits. Conflict review uses an internal NavigationPage and preserves revision-bound Engine choices. Unsupported remedies are not executed; the current status contract exposes a current blocker rather than a complete durable problem catalog. Folder configuration is available under Preferences > Accounts for the corresponding account. Folder shortcuts are presented on the selected-account page instead of the sidebar account menu. The sidebar account menu opens that same account page through Preferences, preserving the list in the Back stack and using the menu owner rather than the selected sidebar account. The detail page can query the older public status for item-specific diagnostic guidance absent from the view. It contains no recent activity component or history query. The dashboard itself receives operational updates through subscriptions. A right-hand `OverlaySplitView` presents active operations with progress followed by durable confirmed activity, independently of the operations list. Its header toggle controls a persisted visibility preference; a breakpoint overlays the panel when the account area is narrow. On Home, an independent global cursor supplies operations from every account and triggers a per-account durable history read when that account's recent results change. Selecting an account replaces the global data with the selected account cursor and its history read. The GUI timer updates relative ages and also redraws while visible. Rows retain their widgets across unchanged entries and the scroller remains mounted; switching accounts cancels pending work and clears the old history and active rows. The sidebar uses a plain list without completion checks; the problems page groups current impediments and conflict review. The shared account page owns the GLib tasks for the selected account and aborts them on selection changes or destruction.

The duplicate-name section projects the existing `RootView.pending` items with `NameCollision`. It groups equal known local paths, never joins equal display names whose parent is unknown, and keeps unavailable metadata explicit. The pending detail stream is bounded and is not a complete remote sibling catalog. Other problem types and revision-bound conflict resolution retain their existing components.

`pages::duplicate_names::rename::RenamePage` is an independent `AdwNavigationPage` presentation component. Resolve pushes it onto the existing NavigationView, occupying the full page with native Back navigation rather than an overlay dialog. Its owner retains the returned `Rc` while displayed. `DuplicateOccurrence` supplies member identities and optional size/modification metadata. `RenameRequest` identifies the occurrence, selected file and automatic/custom mode. Selection and entry changes emit preview requests; `RenamePreview` must echo the current request and include each displayed file once. Automatic suffix allocation, occupied-name checks and all effects remain backend responsibilities. The automatic mode is intended to request `(1)` before the extension, or the next available number; the GUI does not calculate this. Until integration, production shows an unavailable-preview message and disables submission. Fixture previews are controlled presentation data only.

Future integration binds preview and rename callbacks and reports `RenameState`: running prevents Back navigation and repeat submission, failure stays visible on the page, and success returns to the preceding page. Cancel also returns without changes. No Engine API or operation is implemented for this UI stage. Refreshing the problem occurrence after a successful operation, including remaining duplicates in larger groups, belongs to that future integration.

The public recent results have bounded retention. A conflict registration result describes recording the conflict. Resolution and revision-bound user choices belong to the conflict dialog. The public result stream has no distinct conflict-resolved event.

## Localization and accessibility

Gettext supplies action, stage, outcome, wait, convergence and unit labels and plural forms. GLib formats sizes and locale-grouped counts. File names are plain text. Wrapped labels, native action rows, a keyboard-operable details button, textual states and named progress indicators use GTK and libadwaita styles. Progress uses no live announcement per byte update. Account switches retain their existing page transition; the activity panel uses native split-view transitions.

## Validation and limits

The ignored `sync_health_card_visual_fixture` exercises all four health states, transitions,
available icons, activation, consistent measured row height and light/dark styles in an isolated
GTK display. `home_and_account_navigation` covers the Home/account selection boundary. Pure
adapter tests cover normal work, actionable issues, failure, recovery, aggregation and missing
evidence. The visual fixture does not establish screen-reader behavior, installed-package
integration or real-provider behavior.
The ignored `account_health_list_visual_fixture` covers all health states, storage variants,
stable row identity, reorder, removal, activation and both themes; `home_and_account_navigation`
also exercises the list's row-activated signal through to sidebar selection. These fixtures
emit activation programmatically and do not replace a real pointer or keyboard interaction test.

The operations presentation has pure tests for action eligibility and compatible transfer quantities,
and isolated-display fixtures for reconciliation and the progress row lifecycle. The
`public_dashboard_two_profiles` fixture renders the integrated page with controlled accounts and
switches scopes. The optional `public_dashboard_account_selection` test takes an explicitly
isolated roster copy under /tmp and probes read-only Drive access without restoring workers.

Live transfer responsiveness, screen-reader announcements, production CPU and memory use still need interactive acceptance. The isolated graphical account-layout test reaches the setup-close persistence assertion in `src/ui/setup/tests.rs` and fails there on both the integration revision and its baseline.

Account preferences use a compact provider/name/email list with an add-account action in the group header. Activating a row constructs only that account’s navigation page; returning releases its editor. Nickname updates refresh the list and detail identity after persistence succeeds. Folder Save/Cancel controls appear only for pending folder changes, retaining checked saves and the existing disconnection confirmation. Global appearance and background preferences remain separate; future categories are not exposed before implementation.

The public view does not identify a network-offline condition or distinguish an explicit user pause from a closed worker. Provider waits must not be labeled offline, nor closed lifecycle labeled paused. Command queue depth is folded into pending convergence by the Engine and is not exposed separately; pending convergence can support a waiting presentation, not a fabricated running operation or queue count.

## Complete GUI tree

```text
src/ui/
├── components/
│   ├── connection/
│   │   ├── controller.rs
│   │   ├── dialog.rs
│   │   └── mod.rs
│   ├── remote_folder_picker/
│   │   ├── browser/
│   │   │   ├── mod.rs
│   │   │   └── state.rs
│   │   ├── README.md
│   │   ├── dialog.rs
│   │   ├── engine_source.rs
│   │   ├── folder_item.rs
│   │   ├── mock.rs
│   │   ├── mod.rs
│   │   ├── model.rs
│   │   ├── navigation.rs
│   │   ├── source.rs
│   │   ├── style.css
│   │   └── tests.rs
│   ├── confirmation.rs
│   ├── folder_shortcuts.rs
│   ├── main_menu.rs
│   ├── mod.rs
│   └── widgets.rs
├── dashboard/
│   ├── components/
│   │   ├── accounts_group/
│   │   │   ├── mod.rs
│   │   │   ├── row.rs
│   │   │   └── tests.rs
│   │   ├── recent_activity/
│   │   │   ├── mod.rs
│   │   │   └── tests.rs
│   │   ├── sync_activities_group/
│   │   │   ├── mod.rs
│   │   │   └── tests.rs
│   │   ├── sync_operations_group/
│   │   │   ├── mod.rs
│   │   │   ├── row.rs
│   │   │   └── tests.rs
│   │   ├── sync_status_card/
│   │   │   ├── mod.rs
│   │   │   └── tests.rs
│   │   └── mod.rs
│   ├── navigation/
│   │   ├── account_menu.rs
│   │   ├── mod.rs
│   │   ├── sidebar.rs
│   │   └── tests.rs
│   ├── pages/
│   │   ├── conflicts/
│   │   │   ├── mod.rs
│   │   │   ├── resolver.rs
│   │   │   └── tests.rs
│   │   ├── duplicate_names/
│   │   │   ├── rename/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── models.rs
│   │   │   │   └── tests.rs
│   │   │   ├── mod.rs
│   │   │   └── tests.rs
│   │   ├── synchronization/
│   │   │   ├── history.rs
│   │   │   ├── mod.rs
│   │   │   └── tests.rs
│   │   ├── diagnostic.rs
│   │   ├── home.rs
│   │   └── mod.rs
│   ├── presentation/
│   │   ├── activities/
│   │   │   ├── mod.rs
│   │   │   └── tests.rs
│   │   ├── health/
│   │   │   ├── mod.rs
│   │   │   ├── models.rs
│   │   │   └── tests.rs
│   │   ├── operations/
│   │   │   ├── format.rs
│   │   │   ├── labels.rs
│   │   │   ├── mod.rs
│   │   │   └── tests.rs
│   │   ├── synchronization/
│   │   │   ├── mod.rs
│   │   │   └── tests.rs
│   │   └── mod.rs
│   ├── restoration/
│   │   ├── mod.rs
│   │   └── view.rs
│   ├── mod.rs
│   ├── subscription.rs
│   └── window.rs
├── preferences/
│   ├── configuration/
│   │   ├── account.rs
│   │   ├── folders.rs
│   │   └── mod.rs
│   ├── dialog.rs
│   └── mod.rs
├── setup/
│   ├── components/
│   │   ├── folder_choice.rs
│   │   ├── mod.rs
│   │   ├── provider_choice.rs
│   │   └── summary.rs
│   ├── controller/
│   │   ├── completion.rs
│   │   ├── connection.rs
│   │   ├── folders.rs
│   │   └── mod.rs
│   ├── pages/
│   │   ├── connection.rs
│   │   ├── folders.rs
│   │   ├── mod.rs
│   │   ├── provider.rs
│   │   └── review.rs
│   ├── dialog.rs
│   ├── mod.rs
│   ├── models.rs
│   ├── style.css
│   └── tests.rs
└── mod.rs
```

## Structural refactoring record — 2026-12-02

The original checkout was clean on `main`. The audit classified all GUI files by their current
consumers and retained all existing functionality. No obsolete production implementation was
proven unused, so none was deleted. Only the superseded module declarations/facade were removed.

### Moved and renamed modules

Paths below are relative to `src/ui/`. A destination denotes the main entry after extraction;
additional private files are listed in the subdivision table.

| Original path | Destination |
| --- | --- |
| `dashboard/pages/overview.rs` | `dashboard/navigation/mod.rs` |
| `dashboard/pages/sidebar.rs` | `dashboard/navigation/sidebar.rs` |
| `dashboard/pages/account_menu.rs` | `dashboard/navigation/account_menu.rs` |
| `dashboard/pages/synchronization.rs` | `dashboard/pages/synchronization/mod.rs` |
| `dashboard/pages/conflicts.rs` | `dashboard/pages/conflicts/mod.rs` |
| `dashboard/pages/duplicate_names.rs` | `dashboard/pages/duplicate_names/mod.rs` |
| `dashboard/sync/duplicate_names/mod.rs` | `dashboard/pages/duplicate_names/rename/mod.rs` |
| `dashboard/sync/duplicate_names/models.rs` | `dashboard/pages/duplicate_names/rename/models.rs` |
| `dashboard/sync/account_health.rs` | `dashboard/components/accounts_group/mod.rs` |
| `dashboard/sync/health.rs` | `dashboard/components/sync_status_card/mod.rs` |
| `dashboard/sync/health_adapter.rs` | `dashboard/presentation/health/mod.rs` |
| `dashboard/sync/recent_activity.rs` | `dashboard/components/recent_activity/mod.rs` |
| `dashboard/sync/public/activities.rs` | `dashboard/components/sync_activities_group/mod.rs` |
| `dashboard/sync/public/activities_data.rs` | `dashboard/presentation/activities/mod.rs` |
| `dashboard/sync/public/activities_data_tests.rs` | `dashboard/presentation/activities/tests.rs` |
| `dashboard/sync/public/labels.rs` | `dashboard/presentation/operations/labels.rs` |
| `dashboard/sync/public/presentation.rs` | `dashboard/presentation/operations/format.rs` |
| `dashboard/sync/public/sync_operations/mod.rs` | `dashboard/components/sync_operations_group/mod.rs` |
| `dashboard/sync/public/sync_operations/row.rs` | `dashboard/components/sync_operations_group/row.rs` |
| `dashboard/sync/public/sync_operations/presentation.rs` | `dashboard/presentation/operations/mod.rs` |
| `preferences/configuration.rs` | `preferences/configuration/mod.rs` |
| `setup/controller.rs` | `setup/controller/mod.rs` |
| `components/remote_folder_picker/browser.rs` | `components/remote_folder_picker/browser/mod.rs` |

Rust types renamed to match their concrete visual responsibilities: `SyncHealthCard` →
`SyncStatusCard`, `AccountHealthList` → `AccountsGroup`, and `SyncOperationsList` →
`SyncOperationsGroup`. Existing widget IDs, visible strings and test function names are preserved.
The health adapter's `accounts` projection and its tests remain together; there is no new data path.

### Responsibility-based subdivisions

| Original module | Private/shared extractions |
| --- | --- |
| `overview.rs` | Navigation composition and `navigation/tests.rs` |
| `account_health.rs` | `accounts_group/row.rs`, `accounts_group/tests.rs`; shared snapshots in `presentation/health/models.rs` |
| `health.rs` | Shared `SyncHealth` vocabulary in `presentation/health/models.rs`; card fixture in `sync_status_card/tests.rs` |
| `health_adapter.rs` | `presentation/health/tests.rs` |
| `activities.rs` | `sync_activities_group/tests.rs`; original subtitle update stays private to this sole consumer |
| `sync_operations/mod.rs` | `sync_operations_group/tests.rs`; shared projections moved to `presentation/operations/` |
| `sync_operations/presentation.rs` | `presentation/operations/tests.rs` |
| `recent_activity.rs` | `recent_activity/tests.rs` |
| `synchronization.rs` | `history.rs` owns the existing global history subscription; `dashboard/subscription.rs` owns the shared cancellation guard; existing `tests.rs` retained |
| `conflicts.rs` | `conflicts/tests.rs`; existing resolver retained |
| `duplicate_names.rs` | `duplicate_names/tests.rs`; private `rename/` owns existing rename page, models and `tests.rs` |
| `preferences/configuration.rs` | `folders.rs` owns folder editing; `account.rs` owns nickname/authorization/disconnection controls; entry owns account composition |
| `setup/controller.rs` | `connection.rs` owns connection and close handling; `folders.rs` owns remote/local selection and account preservation; `completion.rs` owns completion/review; entry owns construction, dispatch and test factories |
| `remote_folder_picker/browser.rs` | `state.rs` owns asynchronous navigation; entry owns construction and its existing fixture |

Removed modules: `dashboard/sync/mod.rs` and `dashboard/sync/public/mod.rs`. They only declared
or reexported the redistributed modules, except the subtitle helper now private to the activities
group. Their old directories disappear entirely. No compatibility aliases, empty directories,
Engine changes or replacement component implementations were added. Restoration retains its
existing `mod.rs`/`view.rs` organization and visibility.

### Validation

All Rust commands ran inside `org.gnome.Sdk//50`, using `/usr/lib/sdk/rust-stable/bin` from the
configured Rust extension and cached dependencies. The baseline used an intact `git archive HEAD`
copy and a separate build directory. The initial invocation without shared network was interrupted
after registry DNS retries; subsequent runs used the cached host Cargo home from inside the SDK
with `--offline`. No host Rust toolchain was used.

| Check | Original | Refactored |
| --- | --- | --- |
| Workspace application tests | 69 passed, 30 already ignored | 69 passed, 30 already ignored |
| Engine unit tests | 468 passed, 27 already ignored | 468 passed, 27 already ignored |
| Engine integration tests | 1 passed | 1 passed |
| Engine documentation contract tests | 307 passed | 307 passed |
| Rust doc tests | 1 passed | 1 passed |
| `cargo fmt --all -- --check` | — | Passed |
| `cargo check --workspace --all-targets` | — | Passed |
| `cargo clippy --workspace --all-targets -- -D warnings` | — | Passed |
| `cargo test --workspace` | Passed | Passed |
| `cargo test --workspace --doc` | Included in workspace run | Passed separately |
| `cargo build --workspace` | Built test targets | Passed |
| `cargo doc --workspace --no-deps --document-private-items` | — | Passed |

A source inventory confirms all 47 GUI `#[test]` and 17 GUI opt-in attributes remain, with the
same multiset of function names. All Rust string literals are preserved except the obsolete
`#[path = "activities_data_tests.rs"]` filename, replaced by standard `mod tests`. CSS, image assets,
translations, Cargo files, Engine, services, application and core have no changes.

### Additional isolated GTK checks and limits at the structural baseline (`b9e50b0`)

The SDK's `gtk4-broadwayd` supplied an isolated display. Each fixture ran in its own process and
fresh `/tmp/drivesync-ui-test-*` XDG profile, without the user's production account/data. Of 16
existing opt-in fixtures executed, 13 passed: remote picker selection/cancellation/pagination,
account summaries, recent activity, activities allocation, mapped operation-row animation,
status-card states/themes, recent-sidebar preference, Home/account navigation, revision-bound
conflict confirmation, rename page states, duplicate occurrence navigation, problem indicator,
and the synthetic two-profile dashboard.

Three opt-in fixtures failed and were individually rerun against the intact original checkout.
They fail in the same assertions before and after this reorganization:

| Fixture | Unchanged failure |
| --- | --- |
| `account_only_layout_and_initial_name_editor` | Setup fixture asserts that the saved account survives closing (`setup/tests.rs:274`) |
| `account_switch_fades_out_and_in` | Frame-clock fixture does not observe the expected account email during fading (`application/tests.rs:199`) |
| `only_the_first_operation_is_presented_and_empty_state_is_explicit` | Operation subtitle remains `first` where the fixture expects `changed` |

The display also emits glycin SVG loader sandbox warnings. These comparisons establish equivalent
results in this environment, not full desktop rendering or accessibility acceptance. No test was
removed, newly ignored, weakened or given changed expectations. The full setup/preferences visual
fixture therefore remains unsuccessful; the passing standalone fixtures do not substitute for it.

Installed Flatpak startup, a real desktop frame clock, screen readers and real-provider transfers,
conflict resolution or account setup were not validated. This task did not reinstall the package or
modify production credentials, account files or synchronized files. Existing opt-in tests requiring
real isolated account/transfer fixtures remain opt-in and were not executed for this structural work.


### GTK follow-up corrections — 2026-12-02

The operation row retained the first nonempty file name indefinitely. It now accepts newer
nonempty names for the same operation, updating the label, tooltip and accessible progress label;
an empty snapshot still retains the last known name while awaiting a response. The original group
fixture and the expanded row fixture cover replacement and subsequent empty-name retention.

The setup fixture previously passed an account to the controller but opened an empty Engine
store, then asserted that this account survived closing. It now seeds private synthetic account
metadata before opening each isolated Engine. Completion and additional-account identities have
separate records and unique provider subjects. The fixture presents the host window, as the normal
application does, and checks that completion opens the actual Home stack rather than an obsolete
empty dashboard. Account-survival, explicit disconnection, draft retention, completion and close
assertions remain active. No setup production flow or Engine code changed.

The account-switch fixture now waits for two actual display frames before selecting the next
account. libadwaita deliberately skips animations on an unmapped target; selecting immediately
after `present()` raced mapping. Its original assertions still require fading on both accounts,
the expected final identity and opacity 1.0. Broadway without a desktop frame clock is unsuitable
for this test.

Run the synthetic GTK suite with:

```sh
python3 scripts/tests/check-gtk.py
```

The runner selects an existing DriveSync installation configured with GNOME SDK 50 (Devel first),
uses `flatpak run --devel` and the configured Rust SDK extension, builds the current checkout,
and executes each of the 16 existing synthetic opt-in fixtures in a separate process and fresh
`/tmp/drivesync-ui-test-*` XDG profile. It requires a Wayland/X11 desktop and never executes the
installed DriveSync binary. `--app` selects an installation and `--output` selects the log directory.
It does not install/update packages or access real test-account fixtures. Existing ignored markers
remain because a desktop is still required.

The installed application supplies the Application identity required by the Flatpak portal for
Glycin's nested SVG sandbox. Running the SDK as a runtime alone lacks that identity and the portal
rejects its SVG loader requests. This runner preserves the image-loader sandbox rather than
disabling it. The 16/16 fixtures pass in the corrected environment without Glycin loader warnings.
Desktop icon-theme metadata and existing breakpoint minimum-size warnings remain separate from
those loader failures; no production theme, layout or sandbox permissions were changed.

The mandatory formatting, all-target workspace check, Clippy with denied warnings, workspace
tests, doctests, application build and private API documentation checks also pass in SDK 50.
The default suite retains its 846 passing tests and 57 existing opt-in tests. Real-provider transfers,
OAuth, installed-main-binary startup and screen-reader acceptance are still outside this validation.

## Desktop composition and infrastructure

`main.rs` only declares the desktop modules and calls `application::run`.
`application/mod.rs` declares composition modules and exposes their existing entry points.
`context.rs` owns the shared GTK handles with unchanged `Rc`, `RefCell` and `Cell` ownership.
`lifecycle.rs` owns startup, shutdown and `restore_engine`, including the original ordering of
account loading, desktop attachment, configuration restoration and Engine retention. Account
actions and navigation remain application coordination; visual navigation stays in the dashboard.
`diagnostics.rs` owns the explicit Devel-only observation hook. Its environment variables and
report formats are unchanged; it is distinct from the dashboard diagnostic page.

`core/` stays limited to build information, internationalization and `error_messages.rs`,
which maps Engine errors to the existing user-facing messages without exposing sensitive data.

### Nonvisual services

Complex services use private responsibility modules behind their existing crate-facing entry
points: `configuration/` separates values, versioned storage, fresh validation and Engine root
application; the entry coordinates the save/rename/rollback transaction. `preferences/` separates
values/defaults from GKeyFile conversion and storage. `setup/` separates drafts/legacy cleanup
from directory validation; the one-function provider catalog access stays in its entry point.
`background/` keeps permission request coalescing in the entry and all portal calls, options,
response decoding and SetStatus transport in `portal.rs`. Application background policy still
owns notifications, visibility and startup decisions. Transport timeouts and scheduling are unchanged.

`accounts.rs` continues to execute public Engine account operations while application account
actions coordinate the flow. `local_folder.rs` retains document-portal path decoding/display.
Setup directory access validation is distinct from path presentation and watchability, so it
remains separate. No second provider catalog, persisted account representation or Engine facade
is introduced. Services never construct widgets or depend on `ui/`.

The former `services/synchronization.rs` had only dashboard presentation consumers. Its localized
state/issue descriptions and all tests now live in `dashboard/presentation/synchronization/`.
The coherent description implementation stays in `mod.rs` with sibling `tests.rs`; a separate
`descriptions.rs` would only duplicate an entry point. Imports in the diagnostic page point there.
All visible texts, Engine interpretations and translations remain unchanged.

### Desktop integration ownership

The desktop service owns one global Engine subscription. Its private `lifecycle.rs` owns
startup/registration/teardown, `subscription.rs` owns the cursor and snapshot update flow,
and `metadata.rs` owns the original bounded account queries and their sequence guards.
The entry retains the slot, shared state and privacy API. Contract, D-Bus transport, XML,
projection and publication implementations stay unchanged. See [Desktop integration](DESKTOP_INTEGRATION.md).
Tests share fixtures in `tests/mod.rs` and group contract, projection, publication and
integration cases in private children. No module outside this service gains access to its
metadata state or tasks.

## Desktop structural refactoring record — 2026-12-02

### Initial state and final source tree

The checkout was clean on `main` at `b2a3b7b717d55b697a2b641af3f58c95a7a805ef`.
The audit read the repository instructions, GUI architecture, setup completion and desktop
integration contracts, and mapped actual consumers before changing module ownership.
`main.rs` stays byte-identical. GUI internals are omitted below; their complete tree above
only gains the synchronization presentation module.

```text
src/
├── application/
│   ├── background/
│   │   ├── mod.rs
│   │   ├── startup.rs
│   │   └── tests.rs
│   ├── navigation/
│   │   ├── mod.rs
│   │   └── tests.rs
│   ├── accounts.rs
│   ├── context.rs
│   ├── diagnostics.rs
│   ├── lifecycle.rs
│   ├── mod.rs
│   └── tests.rs
├── core/
│   ├── build_info.rs
│   ├── error_messages.rs
│   ├── i18n.rs
│   └── mod.rs
├── services/
│   ├── background/
│   │   ├── mod.rs
│   │   ├── portal.rs
│   │   └── tests.rs
│   ├── configuration/
│   │   ├── mod.rs
│   │   ├── models.rs
│   │   ├── storage.rs
│   │   ├── synchronization.rs
│   │   ├── tests.rs
│   │   └── validation.rs
│   ├── desktop_integration/
│   │   ├── tests/
│   │   │   ├── contract.rs
│   │   │   ├── integration.rs
│   │   │   ├── mod.rs
│   │   │   ├── projection.rs
│   │   │   └── publisher.rs
│   │   ├── contract.rs
│   │   ├── dbus.rs
│   │   ├── interface.xml
│   │   ├── lifecycle.rs
│   │   ├── metadata.rs
│   │   ├── mod.rs
│   │   ├── projection.rs
│   │   ├── publisher.rs
│   │   └── subscription.rs
│   ├── preferences/
│   │   ├── mod.rs
│   │   ├── models.rs
│   │   ├── storage.rs
│   │   └── tests.rs
│   ├── setup/
│   │   ├── draft.rs
│   │   ├── mod.rs
│   │   ├── tests.rs
│   │   └── validation.rs
│   ├── accounts.rs
│   ├── local_folder.rs
│   └── mod.rs
├── ui/
└── main.rs
```

### Moves, renames and subdivisions

All paths below are relative to `src/`. Existing application background/navigation tests
and simple account/local-folder modules remain in place.

| Original | Final ownership |
| --- | --- |
| `application.rs` | `application/mod.rs` declarations; shared handles in `context.rs`; `restore_engine` in existing `lifecycle.rs` |
| `application/acceptance.rs` | `application/diagnostics.rs`, byte-identical implementation |
| `core/messages.rs` | `core/error_messages.rs`, byte-identical implementation |
| `services/configuration.rs` | `configuration/mod.rs` save/rename/rollback coordination; `models.rs` values; `storage.rs` versioned encoding, decoding, atomic I/O and removal; `validation.rs` fresh pre-save checks; `synchronization.rs` Engine root application/restoration; `tests.rs` existing tests |
| `services/preferences.rs` | `preferences/models.rs` values/defaults; `storage.rs` GKeyFile conversion and atomic storage; `mod.rs` entry; `tests.rs` |
| `services/setup.rs` | `setup/draft.rs` in-memory choices, test-only legacy storage and cleanup; `validation.rs` access checks; `mod.rs` provider catalog and display entry points; `tests.rs` |
| `services/background.rs` | `background/mod.rs` grant/coalescing; `portal.rs` transport/options/decoding; `tests.rs` |
| `application/background/mod.rs::publish_status` | `services/background/portal.rs::publish_status`, same spawned task and D-Bus parameters |
| `services/synchronization.rs` | `ui/dashboard/presentation/synchronization/mod.rs` descriptions and `tests.rs` |
| `services/desktop_integration/mod.rs` | Entry/shared state/privacy retained; `lifecycle.rs` startup/registration/drop; `metadata.rs` metadata state/queries; `subscription.rs` cursor/projection/publication flow |
| `services/desktop_integration/tests.rs` | `tests/mod.rs` shared fixtures; `contract.rs`, `projection.rs`, `publisher.rs`, `integration.rs` existing cases |

Renamed module identities are `application::acceptance` → `application::diagnostics` and
`core::messages` → `core::error_messages`. Dashboard description consumers now import
`ui::dashboard::presentation::synchronization`. All account/error consumers were updated;
translation source-location comments were updated without changing catalog entries.
No dependencies, crates, Cargo files, Engine imports/contracts or D-Bus consumers changed.

The former sibling `.rs` entry files disappear only because their entire implementations
now belong to their directory modules. The nonvisual `services::synchronization` declaration
is removed after all implementations and tests move to presentation. No feature, legacy
cleanup mechanism, test, assertion or opt-in marker is removed.

### Decisions relative to the reference

- Setup keeps its single provider-catalog forwarding function in `mod.rs`, avoiding a trivial
  `providers.rs`. It uses the Engine catalog directly.
- The synchronization presenter remains one coherent implementation plus tests. A second
  `descriptions.rs` and forwarding entry would add no separate responsibility.
- Configuration encoding/decoding belongs to storage, while `models.rs` holds values.
  Fresh validation returns the already queried account for the unchanged rename/rollback
  transaction; it adds no Engine call.
- Shared desktop adapter state stays private in its entry, with parent-bounded methods
  across the three owning implementation modules. No second subscription or facade is added.
- Local-folder path display/decoding and setup access validation are not equivalent; they
  remain separate. The duplicate background portal addresses are owned once by `portal.rs`.

### Contract and preservation checks

A byte comparison against the initial Git revision confirms no changes to `engine/`,
`Cargo.toml`, `Cargo.lock`, `main.rs`, or desktop integration's `contract.rs`, `dbus.rs`,
`interface.xml`, `projection.rs` and `publisher.rs`. The GNOME extension needs no adaptation.
The moved subscription, initialization, metadata and shutdown bodies retain their original
ordering, guards, bounded queries, cancellation and privacy behavior.

A source inventory compares all 99 desktop `#[test]` function names and bodies, normalizing
whitespace and the three test-module import aliases: all are preserved. All 30 desktop
opt-in attributes are identical. All 2,230 remaining Rust string literals are preserved;
the only three removed occurrences were duplicate portal bus/path/interface constants.
The Engine and its tests remain byte-identical. No same-named `.rs`/directory pair remains
in `src/`, and services have no `crate::ui` imports. Persistent keys, groups, defaults, paths,
formats and atomic writes retain their implementations; storage compatibility and validation
tests pass unchanged.

### Validation before and after

Every Rust invocation ran in GNOME SDK 50 with `/usr/lib/sdk/rust-stable/bin` from the
manifest extension. Cargo used cached dependencies with `--offline` for checks/tests; no
host Rust toolchain was used. The official Builder invocation used the unchanged Devel
manifest, including its `cargo build --release --locked`, installation into the build
sandbox, catalog compilation and metadata/assets. No SDK or extension was installed or updated.

| Verification | Original | Refactored |
| --- | --- | --- |
| `cargo fmt --all -- --check` | Passed | Passed |
| `cargo check --workspace --all-targets` | Passed | Passed |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed | Passed |
| Application unit tests | 69 passed, 30 existing ignored | Same |
| Engine unit tests | 468 passed, 27 existing ignored | Same |
| Engine integration tests | 1 passed | Same |
| Documentation contract tests | 307 passed | Same |
| Rust doctest | 1 passed | Same |
| Separate `cargo test --workspace --doc` | Passed | Passed |
| `cargo doc --workspace --no-deps --document-private-items` | Not run | Passed |
| Official Devel manifest build | Not run | Passed |
| Eight existing opt-in D-Bus cases, separate processes | 8/8 passed | 8/8 passed |
| Existing synthetic GTK runner | 15/16 passed | Same 15/16 |
| Catalog compilation and language fallback | Passed | Passed |
| Marked-message catalog coverage | Failed: 10 missing definitions | Same preexisting failure |

The workspace suite totals 846 passing tests and 57 existing opt-in cases; separate doctest
and opt-in runs are additional invocations, not extra unique tests. Incremental all-target
checks, application tests and Clippy passed after each logical refactoring unit.

Reproduce the official compilation without installing the application:

```sh
flatpak run org.flatpak.Builder --user --disable-updates --disable-download --build-only \
  /tmp/drivesync-structure-validation/flatpak-devel flatpak/com.rtosta.DriveSync.Devel.yml
```

Logs from this run are in `/tmp/drivesync-structure-validation/`: `before.log`, `after.log`,
`application-core.log`, `services.log`, `desktop.log`, `flatpak-build.log`,
`dbus-isolated.log`, `preservation.log`, `gtk-before.log`, `gtk-after.log`,
`i18n-before.log` and `i18n.log`. GTK and isolated D-Bus cases have individual logs there.
These temporary local artifacts are not part of the source or a durable CI archive.

### Limits and remaining acceptance

The unchanged account-switch GTK fixture fails on both revisions at
`application/tests.rs:203`: the environment does not provide the mapped desktop frame clock
required by its assertion. The other 15 synthetic cases pass, including setup completion,
account preferences, navigation, state widgets and persisted sidebar preference. No production
GUI layout or behavior was changed to make the fixture pass.

The internationalization coverage script finds the same ten missing marked-message
definitions on the initial and final revisions. Catalog compilation and fallback pass;
all message literals and catalog translations remain unchanged. Completing missing
translations is separate work, not a structural change.

A combined baseline invocation of ignored D-Bus tests aborts in GLib thread-bound deferred
cleanup. Running each of the eight existing cases in a fresh process passes before and after,
covering registration, name loss, cancellation, shutdown, properties/signals and startup
reconciliation without touching the user session service.

The built Flatpak was not installed or launched against production data. Actual OAuth
connection/disconnection, real account restoration/transfers, document portal permissions,
autostart registration, GNOME extension live rendering and screen-reader acceptance were
not exercised. Synthetic Engine/GTK tests and isolated D-Bus checks cover their existing
contracts, not full live integration. Thus the structural implementation and mandatory Rust
checks are complete, while full acceptance remains limited by these existing failures and
unexecuted live checks.

### Validation follow-up: catalog coverage — 2026-12-02

The ten missing Brazilian Portuguese entries identified above now have translations: desktop
integration/privacy preferences and current setup feedback, folder selection and review text.
Existing translations and English message keys are unchanged. In SDK 50, both
`scripts/tests/test_i18n.py` checks pass: marked-message coverage and compiled-catalog language
fallback. This supersedes the catalog-coverage limitation recorded at the structural baseline.

### Validation follow-up: isolated compositor — 2026-12-02

The account-switch fixture passes with a real isolated Wayland compositor. Its original
assertions and the production animation remain unchanged. The visible desktop can withhold
frame callbacks from test windows; waiting longer or bypassing the opacity assertions would
not validate the transition. The GTK runner now supports:

```sh
python3 scripts/tests/check-gtk.py --headless
```

This mode requires the already installed `mutter` and `dbus-run-session` executables. It
starts Mutter on a separate D-Bus session with a unique Wayland socket and a 1280×960 virtual
monitor, then runs the same SDK 50 fixtures through the installed Flatpak identity. It retains
the normal portal identity for the SVG sandbox, and every fixture still gets fresh XDG storage
and its own process. It never replaces the user's compositor or registers desktop autostart.
The runner terminates its own compositor process group on success or failure. Missing tools
or compositor startup failure produce an error instead of substituting a weaker backend.

Both isolated runs passed all 16/16 existing synthetic fixtures, including the strict mapped
frame-clock/opacity assertions. This supersedes the frame-clock limitation above. Logs from
this follow-up are in `/tmp/drivesync-limitations-validation/`, including `i18n.log`,
`gtk-isolated.log`, `gtk-runner.log` and their per-fixture subdirectories. The ordinary visible
desktop mode remains available. Live OAuth, document portal grants, autostart and GNOME Shell
extension rendering still require their own real integration acceptance; these synthetic
results do not establish those outcomes.

### Validation follow-up: packaged lifecycle and real account — 2026-12-02

The official Devel manifest was rebuilt successfully after the catalog correction. The built
`/app/bin/drivesync` was then executed with `flatpak build --readonly`, the isolated Wayland
compositor, a private D-Bus session and a fresh empty XDG profile. It started, restored the
empty account roster, published `com.rtosta.DriveSync.Desktop1.ApiVersion = 1` and exited with
status zero through its actual GApplication `quit` action. The test invoked the packaged
executable, not the test binary. Portal absence on this private bus did not prevent startup
or shutdown. It did not install the package or alter desktop autostart/portal grants.

A separate existing opt-in dashboard fixture read a copied roster containing only
`rtosta.coc@gmail.com`, performed 32 select/deselect cycles, and verified zero active
synchronization accounts. The read-only Google root request returned
`Accounts(CredentialMissing)`. The fixture's UI assertions passed, but the additional
acceptance wrapper explicitly rejected that response as unsuccessful real-provider access.
Restoring account metadata is therefore verified; usable authorization is not. The copied
roster has no credentials, and the existing vault did not provide one for this account.
Reauthentication is needed before real-provider transfers or remote configuration acceptance
can proceed. No worker was started and no synchronized file was changed.

The final SDK 50 formatting, all-target workspace check, denied-warning Clippy, workspace
tests (846 passed, 57 existing opt-in cases), separate doctest and private API documentation
checks passed again. The corrected runner passed all 16 GTK fixtures again; an explicit
failing-child check also verified exit-code propagation and cleanup of its compositor/socket.
Logs are in `/tmp/drivesync-limitations-validation/`: `rust.log`, `flatpak-build.log`,
`gtk-final.log`, `package-smoke.log` and `read-only-account.log`.

Remaining acceptance is now specific: real Google access is blocked by the missing credential;
real document-portal grants, autostart permission and live GNOME extension/accessibility
rendering remain unverified. Neither the successful private-bus package smoke nor synthetic
fixtures are reported as evidence of those live outcomes.
