//! Reusable consumers of immutable public views. GTK ownership stays on the GLib context.
mod card;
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
    icon: gtk::Image,
    item: gtk::Label,
    measurement: gtk::Label,
    secondary_metric: gtk::Label,
    operation: Rc<RefCell<card::CardState<(drivesync_engine::AccountId, ActivityKey)>>>,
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
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();
        // Single-line labels reserve their font-derived height even when empty.
        let region_label = |style: &str| {
            let label = label(style);
            label.set_wrap(false);
            label.set_single_line_mode(true);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_width_chars(1);
            label.set_hexpand(true);
            label
        };
        let title = region_label("title-2");
        let icon = gtk::Image::from_icon_name("view-refresh-symbolic");
        icon.set_pixel_size(32);
        body.append(&icon);
        body.append(&title);
        let item = region_label("dim-label");
        item.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        body.append(&item);
        let progress = gtk::ProgressBar::builder().opacity(0.0).build();
        progress.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Synchronization progress",
        ))]);
        progress.update_state(&[gtk::accessible::State::Hidden(true)]);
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
        let progress_region = gtk::Overlay::new();
        let progress_line = region_label("caption");
        progress_line.set_label("0123456789 MB/s · 100%");
        progress_line.set_opacity(0.0);
        progress_line.update_state(&[gtk::accessible::State::Hidden(true)]);
        progress_region.set_child(Some(&progress_line));
        progress_region.add_overlay(&progress);
        progress.set_valign(gtk::Align::Center);
        body.append(&progress_region);
        let metrics = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let measurement = region_label("caption");
        measurement.add_css_class("dim-label");
        measurement.set_xalign(0.0);
        let secondary_metric = region_label("caption");
        secondary_metric.add_css_class("dim-label");
        secondary_metric.set_xalign(1.0);
        metrics.set_homogeneous(true);
        metrics.append(&measurement);
        metrics.append(&secondary_metric);
        // A numeric exemplar reserves the caption's full font extents even with no metrics.
        let metric_region = gtk::Overlay::new();
        let metric_line = region_label("caption");
        metric_line.set_label("0123456789 MB/s · 100%");
        metric_line.set_opacity(0.0);
        metric_line.update_state(&[gtk::accessible::State::Hidden(true)]);
        metric_region.set_child(Some(&metric_line));
        metric_region.add_overlay(&metrics);
        metrics.set_valign(gtk::Align::Center);
        body.append(&metric_region);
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
            icon,
            item,
            measurement,
            secondary_metric,
            operation: Rc::default(),
            progress,
            indeterminate,
            active,
            pending,
            recent,
            attention,
            details,
        }
    }
    fn render_summary(&self, state: &State, activity: Option<&card::CardText>) {
        let set = |label: &gtk::Label, text: &str| {
            let line = if text.is_empty() {
                "\u{a0}".into()
            } else {
                text.replace(['\n', '\r'], " ")
            };
            if label.text() != line {
                label.set_label(&line);
            }
            let tooltip = (!text.is_empty()).then_some(text);
            if label.tooltip_text().as_deref() != tooltip {
                label.set_tooltip_text(tooltip);
            }
        };
        let fallback = card::CardText::from_state(state);
        let text = activity.unwrap_or(&fallback);
        set(&self.title, &text.title);
        if self.icon.icon_name().as_deref() != Some(text.icon) {
            self.icon.set_icon_name(Some(text.icon));
        }
        set(&self.item, &text.item);
        set(&self.measurement, &text.progress.text);
        set(&self.secondary_metric, &text.progress.secondary);
        let visible = !text.progress.hidden;
        // Opacity preserves the themed trough's allocation in idle states.
        let opacity = if visible { 1.0 } else { 0.0 };
        if self.progress.opacity() != opacity {
            self.progress.set_opacity(opacity);
            self.progress
                .update_state(&[gtk::accessible::State::Hidden(!visible)]);
        }
        let fraction = text.progress.fraction;
        let pulse = visible && fraction.is_none();
        let was_pulsing = self.indeterminate.replace(pulse);
        if let Some(fraction) = fraction {
            if was_pulsing || self.progress.fraction() != fraction {
                self.progress.set_fraction(fraction);
            }
        } else if !pulse && self.progress.fraction() != 0.0 {
            self.progress.set_fraction(0.0);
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
        let mut operation = self.operation.borrow_mut();
        let activity = v
            .featured()
            .filter(|a| {
                matches!(v.state.lifecycle, Lifecycle::Starting | Lifecycle::Active)
                    && !matches!(v.state.summary, Summary::NotStarted | Summary::Synchronized)
                    && !matches!(a.state, ActivityState::Finished(_))
                    && (a.state != ActivityState::Waiting(WaitReason::NextObservation)
                        || a.steps.iter().any(|s| s.state == ActivityState::Running))
            })
            .map(|a| ((v.account.clone(), a.id), card::CardText::from_action(a)));
        self.render_summary(&v.state, operation.update(activity));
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
