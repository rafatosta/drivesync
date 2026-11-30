# Synchronization dashboard

The sidebar, account menu, window title and shared account navigation remain the owners of account identity. The synchronization widgets accept public view data without an account selector. See the [public synchronization contract](SYNCHRONIZATION_API.md) for sampling, identities, convergence evidence and retention.

## Data flow

The dashboard constructs one compact global group in the sidebar. Its GLib task reads the current value of an Engine-wide subscription and follows the same cursor until closure. The group has a weak update target and owns cancellation. Its summary, counts and featured action cover all accounts, including accounts outside the selected page.

The shared synchronization page owns one account cursor. Selection cancels the preceding cursor, audit task and pending detail request, invalidates callbacks and closes conflict dialogs. It subscribes before consuming the initial value. The synchronous initial render and subsequent GLib updates use that cursor, so intervening publications coalesce. The existing account-switch transition surrounds the page change. The Engine handles session replacement and rejects publications from superseded workers. Channel closure hides the removed scope. Dropping a UI subscription leaves the worker running.

## Components

| Component | Public input and presentation |
| --- | --- |
| Global status | Engine summary, working and attention account counts, active action count and Engine focus |
| Account status | One title: featured operation while starting or synchronizing, otherwise the account summary. Local observation, remote observation and analysis remain in Other activities. Confirmed convergence and attention take precedence over background checking |
| Progress indicator | One bar under the title during a featured activity. A primary quantity with a positive known total supports a fraction; otherwise the bar pulses without inventing a percentage |
| Other activities | Three persistent rows for local observation, remote observation and analysis. Each reads its own published action or nested detector span, with independent counters and a spinner only while running. Missing activity retains explicitly labeled previous counters within the selected account; account changes clear them |
| Activities | Remaining purposes retain expandable rows for item, stage and measurements, keyed by activity identity. Changing the featured purpose does not rename or hide these rows |
| Pending verification | Public pending items, stable wait timestamps, missing evidence and published pending count |
| Attention | Conflict and failure counts, intervention and unconfirmed effects. Availability belongs to the summary instead of being repeated here |
| Recent outcomes | Bounded file-operation, conflict-registration and recovery results keyed by activity identity. Outcome and item accompany the operation name |

The presenter lives in `src/ui/dashboard/sync/public`. Components receive view values or formatted display values. The controller in `src/ui/dashboard/pages/synchronization.rs` owns Engine communication. The account card reserves five permanent regions: symbolic icon, title, functional subtitle, native progress bar and a two-column metrics row. Quantity is left aligned; speed and percentage are right aligned. Only functional measurements of the featured operation drive this bar. Live transfers use measured progress; preparation and finalization pulse, retaining published transfer quantities without speed. Idle summaries hide the bar by opacity. The existing synchronization details button lives inside the account card and appears only for attention or published issues, including conflicts during ongoing synchronization. It opens the existing account-scoped diagnostic page and disappears once issues clear. Single-line ellipsized labels retain their font-derived allocation and expose full text through tooltips. Account and activity identity preserve the operation's title, icon and subtitle across substeps. A confirmed action leaves whole-account convergence to the published state.

The selected page retains the existing functional audit request with an idle, issue-free admission check. A single selected-page task considers entry into an eligible idle episode. Audit-in-progress publications do not rearm the request. Components and the global card do not schedule audits.

## Details and interaction

Synchronization details opens conflict review. Folder configuration is available under Preferences > Accounts for the corresponding account. The sidebar account menu opens that same account page through Preferences, preserving the list in the Back stack and using the menu owner rather than the selected sidebar account. The detail page can query the older public status for item-specific diagnostic guidance absent from the view. It loads the durable recent-file list once when opened. The dashboard itself receives operational updates through subscriptions. The previous SyncOverview, status/activity widgets, polling history controller and adapter remain available for comparison and their fixtures. Production navigation constructs only the new dashboard.

The public recent results have bounded retention. A conflict registration result describes recording the conflict. Resolution and revision-bound user choices belong to the conflict dialog. The public result stream has no distinct conflict-resolved event. Pending ages are calculated at render time from the first published wait timestamp.

## Localization and accessibility

Gettext supplies action, stage, outcome, wait, convergence and unit labels and plural forms. GLib formats sizes and locale-grouped counts. File names are plain text. Wrapped labels, native expander rows, a keyboard-operable details button, textual states and named progress indicators use GTK and libadwaita styles. Progress uses no live announcement per byte update. Only the existing account switch has a page transition.

## Validation and limits

In the development Flatpak SDK, the `public_card_visual_fixture` test checks persistent widget ancestry, available symbolic icons, all account summaries, progress modes and allocated card/region heights and positions, including the component below the card. It exports Portuguese transfer examples in light/dark themes at narrow/wide widths and two font sizes. Set `DRIVESYNC_GUI_CAPTURES` to an existing directory and `DRIVESYNC_PREVIEW_LOCALEDIR` to a compiled translation directory to export PNGs. The `public_dashboard_two_profiles` test renders the integrated page with two controlled account records and repeatedly switches scopes. Both are ignored by default and require an isolated GTK display. The optional `public_dashboard_account_selection` test takes an explicitly isolated roster copy under /tmp, verifies the authorized test identity and probes read-only Drive access without restoring workers.

The Broadway fixture measured about 5 ms for 1,000 featured-action widget updates on the development machine. This measures main-thread property updates, not frame presentation times. It excludes network work and compositor latency. Live transfer responsiveness, screen-reader announcements, production CPU and memory use still need interactive acceptance. The isolated graphical account-layout test reaches the setup-close persistence assertion in `src/ui/setup/tests.rs` and fails there on both the integration revision and its baseline.

Account preferences use a compact provider/name/email list with an add-account action in the group header. Activating a row constructs only that account’s navigation page; returning releases its editor. Nickname updates refresh the list and detail identity after persistence succeeds. Folder Save/Cancel controls appear only for pending folder changes, retaining checked saves and the existing disconnection confirmation. Global appearance and background preferences remain separate; future categories are not exposed before implementation.
