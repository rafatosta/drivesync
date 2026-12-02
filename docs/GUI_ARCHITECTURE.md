# Synchronization dashboard

The sidebar, account menu, window title and shared account navigation remain the owners of account identity. The synchronization widgets accept public view data without an account selector. See the [public synchronization contract](SYNCHRONIZATION_API.md) for sampling, identities, convergence evidence and retention.

## Data flow

The dashboard opens on Home. Its left sidebar retains Home and account selection. Add Account
remains available in the header, and both Add Account and Preferences remain in the application
menu. Home and the selected-account dashboard share the
existing responsive split view and independent, persisted recent-activity sidebar. On Home the
sidebar presents active operations and durable confirmed activity from every known account,
labelled by source account. Selecting an account replaces that global history with the selected
account's history. Home places the on-demand operations list above the account summaries.

`SyncHealthCard` is a native action row shared by Home and the account dashboard. It consumes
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

The presenter lives in `src/ui/dashboard/sync/public`. The pages adapt their existing Engine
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

`sync::duplicate_names::RenamePage` is an independent `AdwNavigationPage` presentation component. Resolve pushes it onto the existing NavigationView, occupying the full page with native Back navigation rather than an overlay dialog. Its owner retains the returned `Rc` while displayed. `DuplicateOccurrence` supplies member identities and optional size/modification metadata. `RenameRequest` identifies the occurrence, selected file and automatic/custom mode. Selection and entry changes emit preview requests; `RenamePreview` must echo the current request and include each displayed file once. Automatic suffix allocation, occupied-name checks and all effects remain backend responsibilities. The automatic mode is intended to request `(1)` before the extension, or the next available number; the GUI does not calculate this. Until integration, production shows an unavailable-preview message and disables submission. Fixture previews are controlled presentation data only.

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
