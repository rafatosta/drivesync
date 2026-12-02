# Synchronization dashboard

The sidebar, account menu, window title and shared account navigation remain the owners of account identity. The synchronization widgets accept public view data without an account selector. See the [public synchronization contract](SYNCHRONIZATION_API.md) for sampling, identities, convergence evidence and retention.

## Data flow

The dashboard opens on Home. Its left sidebar retains Home and account selection. Add Account
remains available in the header, and both Add Account and Preferences remain in the application
menu. Home and the selected-account dashboard share the
existing responsive split view and independent, persisted recent-activity sidebar. Activity
history remains account-scoped; Home asks the user to select an account rather than presenting
it as global history. Home places account summaries below the space reserved for future operation
summaries, without rendering a placeholder or invented data.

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
| Account status | One title: featured operation while starting or synchronizing, otherwise the account summary enriched by published running check samples when global confirmation is unavailable. Confirmed convergence and attention take precedence over background checking |
| Progress indicator | One permanently visible bar. A functional quantity with a positive known total supports measured progress; active work without a total uses a progressive visual cycle, and inactive summaries use a static fill |
| Sync activities | One reusable group immediately below the health card on Home and the account page. Three persistent rows display local observation, remote observation and analysis, with fixed titles, independent counters and accessible status indicators |
| Recent activity sidebar | Up to 50 durable confirmed file operations for the selected account, with name, operation, size when available and relative time |

The presenter lives in `src/ui/dashboard/sync/public`. Components receive view values or formatted display values. The controller in `src/ui/dashboard/pages/synchronization.rs` owns Engine communication. The account card reserves five permanent regions: symbolic icon, title, functional subtitle, native progress bar and one centered caption. Functional quantities, speed and percentage share that caption. Only functional measurements of the featured operation drive this bar. Live transfers retain measured progress across internal substeps, including zero-byte starts with known totals. Work without a measurable total uses a visual-only 18-second frame-clock cycle from 5% to 95%, easing out, holding briefly and smoothly returning to the start. Its translated caption changes from collecting information to waiting a little longer at the visual limit; no numeric estimate is exposed. The duration is centralized in `card_animation.rs`. A single tick callback exists only while the abstract mode is mapped and system animations are enabled. Repeated updates of the same semantic state retain the cycle; account changes reset it. Unmapping and static or real modes remove the callback. Idle summaries keep the trough visible and empty; only confirmed synchronization fills it completely. Every summary supplies a subtitle and caption. Observation counters remain in Sync activities. When no featured operation is presented, running observation, verification or analysis actions, attached or unattached steps, and the published audit flag provide the checking presentation even if global confirmation is unavailable. Historical counters and waiting or finished samples do not imply active checking. Confirmed convergence, attention and lifecycle transitions retain precedence over background checking. This consumes immutable public activity samples without reclassifying the Engine state. The synchronization problems button lives inside the account card and appears only in the account NeedsAttention summary after synchronization operations stop. Pending observation and verification alone do not trigger this summary or the warning icon. The consolidated card prioritizes actionable attention over operational detail; the separate attention indicator continues to reflect published problems. It is an accessible icon button beside the state icon, preserving the progress and caption regions and card height, opens the account-scoped problems page and disappears once issues clear. Single-line ellipsized labels retain their font-derived allocation and expose full text through tooltips. Account and activity identity preserve the operation's title, icon and subtitle across substeps. A confirmed action leaves whole-account convergence to the published state.

The activities adapter reads account actions and matching attached or unattached steps, retaining the latest observed quantity per activity and account. Because operation reads and detector phases share step kinds, a step outside its matching activity is admitted only when it carries a compatible activity counter; an unmeasured ambiguous step cannot establish activity. When the selected sample has no quantity, another sample of the same action can supply its latest compatible quantity. It uses the Engine's already-consolidated root analysis count in preference to action measurements and never sums related action and step samples. A new worker session clears activity evidence but retains the last count until a new sample replaces it; counts from different sessions are never added. A successful observed outcome, or a newly observed completed-analysis count without a conflicting sample, establishes completion; disappearing work and routine next-observation waits alone do not establish success. Publications may coalesce rapid stages or omit the corresponding outcome, so a completed check can remain unknown. Home consumes only `EngineView.accounts`, removes departed accounts, and sums matching units once per account. Unknown or incompatible units produce a labeled partial value; an empty roster cannot establish completion. Because the Engine does not distinguish linked-only accounts from configured scopes, all known accounts are conservatively included. Values are observation counters, not file totals. The account and Home trackers remain independent and use their existing subscriptions. The selected-account tracker can use a newer quantity observed by the global subscriber for the same account and worker session, without copying status or modifying global data. The public view does not retain completed source counters, so scans completed before either subscriber observes them remain unavailable.

A clickable warning icon beside the recent activity toggle opens the selected account pending items page through the same action as the card button. It appears only for conflicts, failures or required intervention, independently of card visibility or ongoing operations; routine pending verification and unconfirmed effects alone do not show it. It is hidden when issues clear, selection changes or the account subscription closes.

The selected page only consumes Engine-published convergence. It owns no audit request task, idle-episode trigger or audit cancellation. Switching accounts, dropping subscriptions or closing the window does not schedule or cancel verification while the Engine remains active. The application background-execution policy is unchanged.

## Details and interaction

Synchronization problems shows actionable published issues and all persisted conflicts in one page. The problems page filters routine observation and verification waits. Conflict review uses an internal NavigationPage and preserves revision-bound Engine choices. Unsupported remedies are not executed; the current status contract exposes a current blocker rather than a complete durable problem catalog. Folder configuration is available under Preferences > Accounts for the corresponding account. The sidebar account menu opens that same account page through Preferences, preserving the list in the Back stack and using the menu owner rather than the selected sidebar account. The detail page can query the older public status for item-specific diagnostic guidance absent from the view. It contains no recent activity component or history query. The dashboard itself receives operational updates through subscriptions. A right-hand `OverlaySplitView` presents the selected account's durable confirmed activity, independently of the central card. Its header toggle controls a persisted visibility preference; a breakpoint overlays the panel when the account area is narrow. The selected account cursor triggers the initial history read and refreshes when its recent results change, without a second subscription or history polling. A GUI timer updates relative ages only while visible. Rows retain their widgets across unchanged entries and the scroller remains mounted; switching accounts cancels pending work and clears the old history. The sidebar uses a plain list without completion checks; the problems page groups current impediments and conflict review. The shared account page owns the GLib tasks for the selected account and aborts them on selection changes or destruction.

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

In the development Flatpak SDK, the `public_card_visual_fixture` test checks persistent widget ancestry, available symbolic icons, all account summaries, progress modes and allocated card/region heights and positions, including the component below the card. It exports Portuguese transfer examples in light/dark themes at narrow/wide widths and two font sizes. Set `DRIVESYNC_GUI_CAPTURES` to an existing directory and `DRIVESYNC_PREVIEW_LOCALEDIR` to a compiled translation directory to export PNGs. The `public_dashboard_two_profiles` test renders the integrated page with two controlled account records and repeatedly switches scopes. Both are ignored by default and require an isolated GTK display. The `known_checking_without_featured_operation_activates_continuous_centered_card` regression exercises account publications without a featured operation, the centered caption, live frame-clock advancement across repeated updates and the continued checking without proof and the transition to a static confirmed sample. A Broadway run of this animation regression needs a connected browser so the display delivers frames. The optional `public_dashboard_account_selection` test takes an explicitly isolated roster copy under /tmp, verifies the authorized test identity and probes read-only Drive access without restoring workers.

The Broadway fixture measured about 5 ms for 1,000 featured-action widget updates on the development machine. This measures main-thread property updates, not frame presentation times. It excludes network work and compositor latency. Live transfer responsiveness, screen-reader announcements, production CPU and memory use still need interactive acceptance. The isolated graphical account-layout test reaches the setup-close persistence assertion in `src/ui/setup/tests.rs` and fails there on both the integration revision and its baseline.

Account preferences use a compact provider/name/email list with an add-account action in the group header. Activating a row constructs only that account’s navigation page; returning releases its editor. Nickname updates refresh the list and detail identity after persistence succeeds. Folder Save/Cancel controls appear only for pending folder changes, retaining checked saves and the existing disconnection confirmation. Global appearance and background preferences remain separate; future categories are not exposed before implementation.

### Account card presentation resolution

`CardText::resolve` is the presentation boundary for an immutable selected-account view. It owns featured-operation eligibility and consolidates lifecycle, attention, functional work, current convergence, live action/step samples (including unattached steps), audit activity and pending source evidence before rendering. The renderer receives icon, title, subtitle and progress captions/fraction/inactivity; the existing abstract animation consumes indeterminate active progress. No Engine state is added.

Lifecycle transitions take precedence, followed by actionable attention and concrete file operations. Available confirmed convergence remains visually synchronized during observation, analysis, bookkeeping and periodic verification. A complete successful audit whose `current` flag still matches the capture revision and effect epoch also preserves this presentation during a new audit, provided convergence is checking or confirmed and no pending evidence, source waits or attention exist. Expired or incomplete audits never establish consistency. Featured observation and bookkeeping actions do not replace the main status; an eligible file operation is selected from the current actions when needed. Transfers retain their specific titles and measurements; concrete effects without a selected action use “Applying changes”. Pending effects use the waiting presentation. Idle samples without valid confirmation use “Checking for changes” and the existing abstract animation. The functional aggregate and absence of errors alone never establish synchronization or active file work. Source availability describes the ability to confirm synchronization, not the absence of all usable telemetry. Accumulated quantities and recent results never imply running work. Root and featured identities must match the selected account; continuity is keyed by account and activity and clears on fallback. Account subscription ownership already cancels the previous cursor on selection.

The public view does not identify a network-offline condition or distinguish an explicit user pause from a closed worker. Provider waits must not be labeled offline, nor closed lifecycle labeled paused. Command queue depth is folded into pending convergence by the Engine and is not exposed separately; pending convergence can support a waiting presentation, not a fabricated running operation or queue count.
