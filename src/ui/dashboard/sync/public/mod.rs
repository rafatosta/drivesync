//! Reusable consumers of immutable public views. GTK ownership stays on the GLib context.
mod labels;
mod presentation;
use adw::{gtk, prelude::*};
use drivesync_engine::sync_view::*;
use gettextrs::gettext;
use presentation::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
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
        let row = row("");
        row.add_prefix(&gtk::Image::from_icon_name("folder-sync-symbolic"));
        widget.add(&row);
        Self { widget, row }
    }
    pub fn update(&self, v: &EngineView) {
        self.row.set_title(&labels::summary(v.state.summary));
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
        subtitle(&self.row, &parts.join(" · "));
    }
}

#[derive(Clone)]
struct Featured {
    widget: gtk::Box,
    id: Rc<Cell<Option<ActivityKey>>>,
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
    fn update(&self, a: Option<&Action>) {
        self.widget.set_visible(a.is_some());
        let Some(a) = a else {
            self.id.set(None);
            self.indicator.update(&Measurement::default());
            return;
        };
        let text = ActionText::from(a);
        if self.id.replace(Some(a.id)) != Some(a.id) || self.title.text() != text.title {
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
        rows.retain(|k, r| {
            let keep = entries.iter().any(|(key, _, _)| key == k);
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
    active: Rows<ActivityKey>,
    pending: Rows<usize>,
    recent: Rows<ActivityKey>,
    attention: adw::ActionRow,
    pub details: gtk::Button,
}
impl AccountStatus {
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
        body.append(&featured.widget);
        card.append(&body);
        widget.append(&card);
        let active = Rows::new("Other activities");
        let pending = Rows::new("Pending verification");
        let recent = Rows::new("Recent outcomes");
        let attention = row(&gettext("Attention required"));
        let details = gtk::Button::with_label(&gettext("Synchronization details"));
        details.set_valign(gtk::Align::Center);
        attention.add_suffix(&details);
        attention.set_activatable_widget(Some(&details));
        let group = adw::PreferencesGroup::new();
        group.add(&attention);
        attention
            .bind_property("visible", &group, "visible")
            .sync_create()
            .build();
        for w in [&active.widget, &pending.widget, &group, &recent.widget] {
            widget.append(w);
        }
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
        if v.actions().len() > 1 {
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
        self.featured.update(featured.map(|a| a.as_ref()));
        self.active.update(
            v.actions()
                .iter()
                .filter(|a| Some(a.id) != featured.map(|a| a.id))
                .map(|a| {
                    let t = ActionText::from(a.as_ref());
                    (
                        a.id,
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
        let mut conditions = conditions(&v.state);
        if v.state.attention.pending > root.map_or(0, |r| r.pending.len()) {
            conditions.push(metric("Pending verification", v.state.attention.pending));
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
                        r.id,
                        labels::action(r.kind),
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
mod tests {
    use super::*;

    #[test]
    fn measured_stage_is_independent_of_action_completion() {
        let mut p = Progress {
            coverage: Coverage::Partial,
            primary: Some(Quantity {
                unit: Unit::BytesReceived,
                processed: 64,
                total: None,
            }),
            quantities: vec![],
        };
        let m = Measurement::from_progress(&p, None);
        assert!(m.busy && m.fraction.is_none());
        p.primary.as_mut().unwrap().total = Some(100);
        assert_eq!(Measurement::from_progress(&p, None).fraction, Some(0.64));
        p.primary.as_mut().unwrap().processed = 100;
        assert_eq!(Measurement::from_progress(&p, None).fraction, Some(1.0));
        p.primary = None;
        p.coverage = Coverage::Indeterminate;
        assert!(Measurement::from_progress(&p, None).fraction.is_none());
        p.coverage = Coverage::Unavailable;
        let m = Measurement::from_progress(&p, None);
        assert!(!m.busy && m.text.is_empty());
    }

    #[test]
    #[ignore = "Requires isolated GTK display"]
    fn public_card_visual_fixture() {
        adw::init().unwrap();
        crate::core::i18n::init();
        if let Ok(dir) = std::env::var("DRIVESYNC_PREVIEW_LOCALEDIR") {
            gettextrs::bindtextdomain("drivesync", dir).unwrap();
        }
        let card = AccountStatus::new();
        let view = AccountView {
            account: drivesync_engine::AccountId("fixture".into()),
            revision: 1,
            state: State {
                functional: Functional::Synchronizing,
                lifecycle: Lifecycle::Active,
                operational: Operational::Working,
                convergence: Convergence::Unverified,
                available: true,
                attention: Attention {
                    conflicts: 2,
                    ..Default::default()
                },
                summary: Summary::Synchronizing,
            },
            root: None,
        };
        card.update(&view);
        let f = &card.featured;
        f.widget.set_visible(true);
        set(&f.title, &labels::action(ActionKind::Download));
        set(
            &f.item,
            "Relatório anual de acompanhamento da sincronização.pdf",
        );
        set(&f.stage, &labels::stage(StepKind::Transfer));
        let mut progress = Progress {
            coverage: Coverage::Determined,
            primary: Some(Quantity {
                unit: Unit::BytesReceived,
                processed: 0,
                total: Some(100_000_000),
            }),
            quantities: vec![],
        };
        let start = std::time::Instant::now();
        for i in 1..=1000 {
            progress.primary.as_mut().unwrap().processed = i * 64_000;
            f.indicator
                .update(&Measurement::from_progress(&progress, Some(8_200_000)));
        }
        eprintln!("1000 GTK progress updates: {:?}", start.elapsed());
        assert_eq!(f.indicator.bar.fraction(), 0.64);

        for (theme, width) in [("light", 360), ("dark", 760)] {
            adw::StyleManager::default().set_color_scheme(if theme == "dark" {
                adw::ColorScheme::ForceDark
            } else {
                adw::ColorScheme::ForceLight
            });
            let window = gtk::Window::builder().child(&card.widget).build();
            window.set_default_size(width, 400);
            window.present();
            let end = std::time::Instant::now() + std::time::Duration::from_millis(250);
            while std::time::Instant::now() < end {
                while gtk::glib::MainContext::default().iteration(false) {}
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if let Ok(dir) = std::env::var("DRIVESYNC_GUI_CAPTURES") {
                let snapshot = gtk::Snapshot::new();
                gtk::WidgetPaintable::new(Some(&window)).snapshot(
                    &snapshot,
                    window.width() as f64,
                    window.height() as f64,
                );
                window
                    .renderer()
                    .unwrap()
                    .render_texture(&snapshot.to_node().unwrap(), None)
                    .save_to_png(format!("{dir}/{theme}.png"))
                    .unwrap();
            }
            window.set_child(gtk::Widget::NONE);
            window.close();
        }
        card.update(&view);
        assert!(!f.widget.is_visible());
        assert!(card.attention.is_visible());
    }
}
