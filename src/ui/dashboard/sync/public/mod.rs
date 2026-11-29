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

#[derive(Clone)]
struct Featured {
    widget: gtk::Box,
    id: Rc<Cell<Option<[u64; 5]>>>,
    title: gtk::Label,
    item: gtk::Label,
    stage: gtk::Label,
    indicator: Indicator,
}
#[derive(Clone)]
struct Indicator {
    bar: gtk::ProgressBar,
    spinner: gtk::Spinner,
    text: gtk::Label,
}
impl Indicator {
    fn new(parent: &gtk::Box) -> Self {
        let bar = gtk::ProgressBar::new();
        bar.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Synchronization progress",
        ))]);
        let spinner = gtk::Spinner::builder().halign(gtk::Align::Center).build();
        spinner.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Synchronization progress",
        ))]);
        let text = label("caption");
        parent.append(&bar);
        parent.append(&spinner);
        parent.append(&text);
        Self { bar, spinner, text }
    }
    fn update(&self, p: &Measurement) {
        self.bar.set_visible(p.fraction.is_some());
        if let Some(f) = p.fraction {
            self.bar.set_fraction(f);
        }
        self.spinner.set_visible(p.busy);
        self.spinner.set_spinning(p.busy);
        set(&self.text, &p.text);
    }
}
impl Featured {
    fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let title = label("heading");
        let item = label("body");
        let stage = label("dim-label");
        for l in [&title, &item, &stage] {
            widget.append(l);
        }
        let indicator = Indicator::new(&widget);
        Self {
            widget,
            id: Rc::default(),
            title,
            item,
            stage,
            indicator,
        }
    }
    fn update(&self, a: Option<([u64; 5], ActionText)>) {
        self.widget.set_visible(a.is_some());
        let Some((key, text)) = a else {
            self.id.set(None);
            self.indicator.update(&Measurement::default());
            return;
        };
        if self.id.replace(Some(key)) != Some(key) || self.title.text() != text.title {
            set(&self.title, &text.title);
        }
        set(&self.item, &text.item);
        set(&self.stage, &text.stage);
        self.indicator.update(&text.progress);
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
    context: gtk::Label,
    featured: Featured,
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
        let context = label("dim-label");
        let featured = Featured::new();
        body.append(&title);
        body.append(&context);
        card.append(&body);
        widget.append(&card);
        let active = Rows::new("Activities");
        let featured_row = adw::PreferencesRow::builder()
            .child(&featured.widget)
            .build();
        featured.widget.set_margin_top(12);
        featured.widget.set_margin_bottom(12);
        featured.widget.set_margin_start(12);
        featured.widget.set_margin_end(12);
        featured
            .widget
            .bind_property("visible", &featured_row, "visible")
            .sync_create()
            .build();
        active.expander.add_row(&featured_row);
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
            context,
            featured,
            active,
            pending,
            recent,
            attention,
            details,
        }
    }
    pub fn update(&self, v: &AccountView) {
        set(&self.title, &labels::summary(v.state.summary));
        let featured = v.featured();
        let mut context = Vec::new();
        if !v.actions().is_empty() {
            context.push(metric("Active actions", v.actions().len()));
        }
        if featured.is_none()
            || matches!(
                v.state.convergence,
                Convergence::Stale | Convergence::CannotConfirm
            )
        {
            context.push(labels::convergence(v.state.convergence));
        }
        set(&self.context, &context.join(" · "));
        self.featured
            .update(featured.map(|a| (a.id.parts(), ActionText::from(a.as_ref()))));
        self.active.update(
            v.actions()
                .iter()
                .filter(|a| Some(a.id) != featured.map(|a| a.id))
                .map(|a| {
                    let t = ActionText::from(a.as_ref());
                    (
                        a.id.parts(),
                        t.title,
                        [t.item, t.stage, t.progress.text]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                })
                .collect(),
        );
        self.active.widget.set_visible(!v.actions().is_empty());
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
