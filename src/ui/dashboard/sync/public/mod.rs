//! Reusable consumers of immutable public views. GTK ownership stays on the GLib context.
mod labels;
mod presentation;
use adw::{gtk, prelude::*};
use drivesync_engine::sync_view::*;
use gettextrs::gettext;
use presentation::*;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

fn label(style: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([style])
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        .build()
}
fn set(label: &gtk::Label, text: &str) {
    if label.text() != text {
        label.set_label(text);
    }
    label.set_visible(!text.is_empty());
}
fn row(title: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .title(title)
        .use_markup(false)
        .build()
}
fn subtitle(row: &adw::ActionRow, text: &str) {
    if row.subtitle().as_deref().unwrap_or("") != text {
        row.set_subtitle(text);
    }
}
fn section(title: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder()
        .title(gettext(title))
        .build()
}

#[derive(Clone)]
pub struct GlobalStatus {
    pub widget: adw::PreferencesGroup,
    row: adw::ActionRow,
}
impl GlobalStatus {
    pub fn new() -> Self {
        let widget = section("Overall synchronization");
        widget.set_margin_start(12);
        widget.set_margin_end(12);
        widget.set_margin_bottom(12);
        let row = row("");
        row.add_prefix(&gtk::Image::from_icon_name("folder-sync-symbolic"));
        widget.add(&row);
        Self { widget, row }
    }
    pub fn updater(&self) -> impl Fn(&EngineView) {
        let row = self.row.downgrade();
        move |v| {
            if let Some(row) = row.upgrade() {
                Self::render(&row, v);
            }
        }
    }
    fn render(row: &adw::ActionRow, v: &EngineView) {
        row.set_title(&labels::summary(v.state.summary));
        let mut parts = Vec::new();
        for (count, label) in [
            (v.working_accounts, "Active accounts"),
            (v.actions.len(), "Active actions"),
            (v.attention_accounts, "Accounts needing attention"),
        ] {
            if count > 0 {
                parts.push(metric(label, count));
            }
        }
        if let Some(a) = &v.featured {
            parts.push(labels::action(a.kind));
        }
        subtitle(row, &parts.join(" · "));
    }
}

/// Rows retain widget identity across coalesced samples and expand on demand.
#[derive(Clone)]
struct Rows<K> {
    widget: adw::PreferencesGroup,
    expander: adw::ExpanderRow,
    rows: Rc<RefCell<BTreeMap<K, adw::ActionRow>>>,
}
impl<K: Ord> Rows<K> {
    fn new(title: &str) -> Self {
        let widget = adw::PreferencesGroup::new();
        let expander = adw::ExpanderRow::builder().title(gettext(title)).build();
        widget.add(&expander);
        Self {
            widget,
            expander,
            rows: Rc::default(),
        }
    }
    fn update(&self, entries: Vec<(K, String, String)>) {
        self.widget.set_visible(!entries.is_empty());
        let mut rows = self.rows.borrow_mut();
        let keys: BTreeSet<_> = entries.iter().map(|(key, _, _)| key).collect();
        rows.retain(|k, r| {
            let keep = keys.contains(&k);
            if !keep {
                self.expander.remove(r);
            }
            keep
        });
        for (key, title, detail) in entries {
            let r = rows.entry(key).or_insert_with(|| {
                let r = row("");
                self.expander.add_row(&r);
                r
            });
            if r.title() != title {
                r.set_title(&title);
            }
            subtitle(r, &detail);
        }
    }
}
#[derive(Clone)]
pub struct AccountStatus {
    pub widget: gtk::Box,
    title: gtk::Label,
    progress: gtk::ProgressBar,
    indeterminate: Rc<Cell<bool>>,
    active: Rows<[u64; 5]>,
    pending: Rows<usize>,
    recent: Rows<[u64; 5]>,
    attention: adw::ActionRow,
    pub details: gtk::Button,
}
impl AccountStatus {
    #[cfg(test)]
    pub fn summary_text(&self) -> String {
        self.title.text().into()
    }
    pub fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .css_classes(["card"])
            .build();
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();
        let title = label("title-2");
        body.append(&title);
        let progress = gtk::ProgressBar::builder().visible(false).build();
        progress.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Synchronization progress",
        ))]);
        let indeterminate = Rc::new(Cell::new(false));
        let tick_indeterminate = indeterminate.clone();
        let last_pulse = Cell::new(0);
        progress.add_tick_callback(move |bar, clock| {
            if bar.is_visible()
                && tick_indeterminate.get()
                && clock.frame_time() - last_pulse.get() >= 100_000
            {
                bar.pulse();
                last_pulse.set(clock.frame_time());
            }
            gtk::glib::ControlFlow::Continue
        });
        body.append(&progress);
        card.append(&body);
        widget.append(&card);
        let active = Rows::new("Activities");
        let pending = Rows::new("Pending verification");
        let recent = Rows::new("Recent outcomes");
        let attention = row(&gettext("Attention required"));
        let details = gtk::Button::with_label(&gettext("Synchronization details"));
        details.set_valign(gtk::Align::Center);

        let group = adw::PreferencesGroup::new();
        group.add(&attention);
        attention
            .bind_property("visible", &group, "visible")
            .sync_create()
            .build();
        for w in [&active.widget, &pending.widget, &group, &recent.widget] {
            widget.append(w);
        }
        details.set_halign(gtk::Align::Center);
        widget.append(&details);
        Self {
            widget,
            title,
            progress,
            indeterminate,
            active,
            pending,
            recent,
            attention,
            details,
        }
    }
    fn render_summary(&self, state: &State, activity: Option<&ActionText>) {
        set(
            &self.title,
            &activity.map_or_else(|| labels::summary(state.summary), |text| text.title.clone()),
        );
        self.progress.set_visible(activity.is_some());
        if let Some(text) = activity {
            self.indeterminate.set(text.progress.fraction.is_none());
            self.progress
                .set_fraction(text.progress.fraction.unwrap_or(0.0));
        }
    }
    pub fn update(&self, v: &AccountView) {
        let featured = v.featured().filter(|a| {
            matches!(v.state.lifecycle, Lifecycle::Starting | Lifecycle::Active)
                && !matches!(v.state.summary, Summary::NotStarted | Summary::Synchronized)
                && !matches!(
                    a.state,
                    ActivityState::Finished(_)
                        | ActivityState::Waiting(WaitReason::NextObservation)
                )
                && a.current_step().is_none_or(|step| {
                    !matches!(
                        step.state,
                        ActivityState::Waiting(WaitReason::NextObservation)
                    )
                })
        });
        let reading = featured.is_some_and(|a| {
            remote_check_in_progress(a.kind, a.state, a.current_step().map(|s| s.state))
        });
        let activity = featured.map(|a| {
            let mut text = ActionText::from(a.as_ref());
            let waiting = match (a.state, a.current_step().map(|s| s.state)) {
                (ActivityState::Waiting(reason), _) | (_, Some(ActivityState::Waiting(reason))) => {
                    Some(reason)
                }
                _ => None,
            };
            if let Some(reason) = waiting {
                text.title = labels::wait(reason);
            }
            text
        });
        self.render_summary(&v.state, activity.as_ref());
        self.active.update(
            v.actions()
                .iter()
                .filter(|a| {
                    !reading
                        || !matches!(
                            a.kind,
                            ActionKind::CheckLocal | ActionKind::CheckRemote | ActionKind::Verify
                        )
                })
                .filter_map(|a| {
                    let mut t = ActionText::from(a.as_ref());
                    let selected = Some(a.id) == featured.map(|a| a.id);
                    if selected && t.item.is_empty() {
                        return None;
                    }
                    let title = if selected {
                        std::mem::take(&mut t.item)
                    } else {
                        t.title
                    };
                    Some((
                        a.id.parts(),
                        title,
                        [t.item, t.stage, t.progress.text]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ))
                })
                .collect(),
        );

        let root = v.root.as_deref();
        self.pending.update(
            root.into_iter()
                .flat_map(|r| &r.pending)
                .enumerate()
                .map(|(i, p)| {
                    let text = super::backend::pending_view(p, None);
                    (
                        i,
                        text.description,
                        super::components::pending_age(
                            text.since_millis,
                            gtk::glib::real_time() / 1000,
                        ),
                    )
                })
                .collect(),
        );
        let conditions = conditions(&v.state);
        if v.state.attention.pending > root.map_or(0, |r| r.pending.len()) {
            self.pending
                .expander
                .set_subtitle(&metric("Pending verification", v.state.attention.pending));
            self.pending.widget.set_visible(true);
        } else {
            self.pending.expander.set_subtitle("");
        }
        subtitle(&self.attention, &conditions.join("\n"));
        self.attention.set_visible(!conditions.is_empty());
        self.recent.update(
            root.into_iter()
                .flat_map(|r| &r.recent)
                .filter(|r| {
                    matches!(
                        r.kind,
                        ActionKind::Download
                            | ActionKind::Upload
                            | ActionKind::Move
                            | ActionKind::Rename
                            | ActionKind::CreateFolder
                            | ActionKind::Trash
                            | ActionKind::ProjectShortcut
                            | ActionKind::RecordConflict
                            | ActionKind::Recover
                    )
                })
                .map(|r| {
                    (
                        r.id.parts(),
                        labels::result(r.kind),
                        [name(r.item.as_ref()), labels::outcome(r.outcome)]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )
                })
                .collect(),
        );
    }
}

#[cfg(test)]
mod tests;

// Supporting observer rows are consolidated only while the remote read is running.
// Authorization and retry waits retain their distinct activity details.
fn remote_check_in_progress(
    kind: ActionKind,
    state: ActivityState,
    step: Option<ActivityState>,
) -> bool {
    kind == ActionKind::CheckRemote
        && state == ActivityState::Running
        && step.is_none_or(|state| state == ActivityState::Running)
}
