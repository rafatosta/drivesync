//! Persistent, account-scoped observer rows, independent of the featured operation.
use super::{labels, presentation::number};
use adw::{gtk, prelude::*};
use drivesync_engine::{sync_view::*, AccountId};
use gettextrs::{gettext, ngettext};
use std::{cell::RefCell, rc::Rc};

const KINDS: [ActionKind; 3] = [
    ActionKind::CheckLocal,
    ActionKind::CheckRemote,
    ActionKind::Analyze,
];

pub(super) fn is_detector(kind: ActionKind) -> bool {
    KINDS.contains(&kind)
}

fn counts(kind: ActionKind, progress: &[&Progress]) -> String {
    let units: &[Unit] = match kind {
        ActionKind::CheckLocal => &[
            Unit::EntriesVisited,
            Unit::EntriesCompleted,
            Unit::ItemsChecked,
        ],
        ActionKind::CheckRemote => &[Unit::ItemsCollected, Unit::PagesReceived],
        ActionKind::Analyze => &[Unit::Analyses],
        _ => &[],
    };
    let quantity = |unit| {
        progress.iter().find_map(|p| {
            p.primary
                .into_iter()
                .chain(p.quantities.iter().copied())
                .find(|q| q.unit == unit)
        })
    };
    let selected: Vec<_> = if kind == ActionKind::CheckLocal {
        units
            .iter()
            .find_map(|&unit| quantity(unit))
            .into_iter()
            .collect()
    } else {
        units.iter().filter_map(|&unit| quantity(unit)).collect()
    };
    selected
        .into_iter()
        .map(|q| {
            let n = u32::try_from(q.processed).unwrap_or(u32::MAX);
            let template = match q.unit {
                Unit::PagesReceived => ngettext("{count} page read", "{count} pages read", n),
                Unit::Analyses => ngettext(
                    "{count} analysis performed",
                    "{count} analyses performed",
                    n,
                ),
                Unit::EntriesCompleted | Unit::ItemsChecked => {
                    ngettext("{count} item checked", "{count} items checked", n)
                }
                _ => ngettext("{count} item observed", "{count} items observed", n),
            };
            template.replace("{count}", &number(q.processed))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(Clone)]
struct DetectorRow {
    row: adw::ActionRow,
    spinner: gtk::Spinner,
    last: Rc<RefCell<String>>,
}
impl DetectorRow {
    fn new(kind: ActionKind, icon: &str) -> Self {
        let row = adw::ActionRow::builder()
            .title(match kind {
                ActionKind::CheckRemote => gettext("Checking remote changes"),
                _ => labels::action(kind),
            })
            .use_markup(false)
            .title_lines(1)
            .subtitle_lines(1)
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        let spinner = gtk::Spinner::new();
        spinner.set_valign(gtk::Align::Center);
        spinner.add_css_class("accent");
        spinner.set_opacity(0.0);
        spinner.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Activity in progress",
        ))]);
        row.add_suffix(&spinner);
        Self {
            row,
            spinner,
            last: Rc::default(),
        }
    }
    fn render(&self, detail: Option<String>, status: &str, running: bool) {
        if let Some(detail) = detail {
            *self.last.borrow_mut() = detail;
        }
        let last = self.last.borrow();
        let text = if last.is_empty() {
            status.to_owned()
        } else if running {
            last.clone()
        } else {
            format!("{last} · {status}")
        };
        super::subtitle(&self.row, &text);
        self.row.set_tooltip_text(Some(&text));
        self.spinner.set_spinning(running);
        self.spinner.set_opacity(if running { 1.0 } else { 0.0 });
        self.spinner
            .update_state(&[gtk::accessible::State::Hidden(!running)]);
    }
}

#[derive(Clone)]
pub(super) struct Detectors {
    pub widget: adw::PreferencesGroup,
    rows: [DetectorRow; 3],
    account: Rc<RefCell<Option<AccountId>>>,
}
impl Detectors {
    pub fn new() -> Self {
        let widget = adw::PreferencesGroup::builder()
            .title(gettext("Other activities"))
            .build();
        let rows = [
            DetectorRow::new(KINDS[0], "computer-symbolic"),
            DetectorRow::new(KINDS[1], "weather-overcast-symbolic"),
            DetectorRow::new(KINDS[2], "edit-find-symbolic"),
        ];
        for row in &rows {
            widget.add(&row.row);
            row.render(None, &gettext("Waiting for activity"), false);
        }
        Self {
            widget,
            rows,
            account: Rc::default(),
        }
    }
    pub fn update(&self, view: &AccountView) {
        let changed = self.account.borrow().as_ref() != Some(&view.account);
        if changed {
            *self.account.borrow_mut() = Some(view.account.clone());
        }
        for (kind, row) in KINDS.into_iter().zip(&self.rows) {
            if changed {
                row.last.borrow_mut().clear();
            }
            // Detector spans can be children of another featured purpose. Keep each source separate.
            let step_kind = match kind {
                ActionKind::CheckLocal => StepKind::ReadLocal,
                ActionKind::CheckRemote => StepKind::ReadRemote,
                _ => StepKind::Analyze,
            };
            let mut samples = Vec::new();
            for action in view.actions() {
                if action.kind == kind {
                    samples.push((
                        action.state,
                        action.updated,
                        std::iter::once(&action.progress)
                            .chain(
                                action
                                    .steps
                                    .iter()
                                    .filter(|s| s.kind == step_kind)
                                    .map(|s| &s.progress),
                            )
                            .collect::<Vec<_>>(),
                    ));
                }
                for step in action.steps.iter().filter(|s| s.kind == step_kind) {
                    samples.push((step.state, step.updated, vec![&step.progress]));
                }
            }
            if let Some(root) = &view.root {
                for orphan in root
                    .unattached_steps
                    .iter()
                    .filter(|s| s.step.kind == step_kind)
                {
                    let step = &orphan.step;
                    samples.push((step.state, step.updated, vec![&step.progress]));
                }
            }
            if let Some((state, _, mut progress)) = samples
                .into_iter()
                .max_by_key(|(state, updated, _)| (*state == ActivityState::Running, *updated))
            {
                if kind == ActionKind::Analyze {
                    if let Some(progress_total) = view.progress() {
                        progress.insert(0, progress_total);
                    }
                }
                let status = match state {
                    ActivityState::Running => gettext("In progress"),
                    ActivityState::Waiting(WaitReason::NextObservation) => {
                        gettext("Waiting for new changes")
                    }
                    ActivityState::Waiting(WaitReason::Provider) => {
                        gettext("Waiting for remote storage")
                    }
                    ActivityState::Waiting(wait) => labels::wait(wait),
                    ActivityState::Finished(outcome) => labels::outcome(outcome),
                };
                row.render(
                    Some(counts(kind, &progress)),
                    &status,
                    state == ActivityState::Running,
                );
            } else {
                if kind == ActionKind::Analyze {
                    if let Some(progress) = view.progress() {
                        let detail = counts(kind, &[progress]);
                        if !detail.is_empty() {
                            *row.last.borrow_mut() = detail;
                        }
                    }
                }
                let status = if row.last.borrow().is_empty() {
                    gettext("Waiting for activity")
                } else {
                    gettext("Last observed activity")
                };
                row.render(None, &status, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detector_counts_are_separate_and_ignore_internal_units_and_duplicate_primary() {
        let progress = Progress {
            coverage: Coverage::Partial,
            primary: Some(Quantity {
                unit: Unit::ItemsCollected,
                processed: 836,
                total: None,
            }),
            quantities: vec![
                Quantity {
                    unit: Unit::ItemsCollected,
                    processed: 836,
                    total: None,
                },
                Quantity {
                    unit: Unit::PagesReceived,
                    processed: 101,
                    total: None,
                },
                Quantity {
                    unit: Unit::BytesRead,
                    processed: 999,
                    total: None,
                },
            ],
        };
        let detail = counts(ActionKind::CheckRemote, &[&progress]);
        assert_eq!(detail.matches("836").count(), 1);
        assert!(detail.contains("101"));
        assert!(!detail.contains("999"));
        assert!(counts(ActionKind::CheckLocal, &[&progress]).is_empty());
        assert!(counts(ActionKind::Analyze, &[&progress]).is_empty());
        assert!(counts(ActionKind::CheckRemote, &[]).is_empty());
    }

    #[test]
    #[ignore = "Requires isolated GTK display"]
    fn detector_rows_remain_allocated_without_activity() {
        adw::init().unwrap();
        crate::core::i18n::init();
        if let Ok(dir) = std::env::var("DRIVESYNC_PREVIEW_LOCALEDIR") {
            gettextrs::bindtextdomain("drivesync", dir).unwrap();
        }
        let detectors = Detectors::new();
        let window = gtk::Window::builder()
            .child(&detectors.widget)
            .default_width(620)
            .build();
        window.present();
        let settle = || {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(150);
            while std::time::Instant::now() < end {
                while gtk::glib::MainContext::default().iteration(false) {}
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        settle();
        let height = detectors.widget.height();
        assert!(height > 0);
        let rows: Vec<_> = detectors.rows.iter().map(|r| r.row.clone()).collect();
        for running in [true, false, true, false] {
            for row in &detectors.rows {
                row.render(Some("238 items observed".into()), "In progress", running);
            }
            settle();
            assert_eq!(detectors.widget.height(), height);
            for (expected, row) in rows.iter().zip(&detectors.rows) {
                assert_eq!(expected, &row.row);
                assert!(row.row.is_mapped());
                assert_eq!(row.spinner.is_spinning(), running);
            }
        }
        let state = State {
            functional: Functional::NotEstablished,
            lifecycle: Lifecycle::Active,
            operational: Operational::Idle,
            convergence: Convergence::Unverified,
            available: true,
            attention: Attention::default(),
            summary: Summary::Waiting,
        };
        let mut view = AccountView {
            account: AccountId("first".into()),
            revision: 1,
            state,
            root: None,
        };
        detectors.update(&view);
        detectors.rows[0].render(Some("238".into()), "In progress", true);
        detectors.update(&view);
        assert!(detectors.rows[0].row.subtitle().unwrap().contains("238"));
        view.account = AccountId("second".into());
        detectors.update(&view);
        assert!(!detectors.rows[0].row.subtitle().unwrap().contains("238"));
        for (index, row) in detectors.rows.iter().enumerate() {
            let quantities = match index {
                0 => vec![Quantity {
                    unit: Unit::EntriesVisited,
                    processed: 238,
                    total: None,
                }],
                1 => vec![
                    Quantity {
                        unit: Unit::ItemsCollected,
                        processed: 836,
                        total: None,
                    },
                    Quantity {
                        unit: Unit::PagesReceived,
                        processed: 101,
                        total: None,
                    },
                ],
                _ => vec![Quantity {
                    unit: Unit::Analyses,
                    processed: 5236,
                    total: None,
                }],
            };
            let progress = Progress {
                coverage: Coverage::Partial,
                primary: None,
                quantities,
            };
            row.render(
                Some(counts(KINDS[index], &[&progress])),
                &gettext("In progress"),
                true,
            );
        }
        settle();
        if let Ok(dir) = std::env::var("DRIVESYNC_GUI_CAPTURES") {
            for scheme in [adw::ColorScheme::ForceLight, adw::ColorScheme::ForceDark] {
                adw::StyleManager::default().set_color_scheme(scheme);
                settle();
                let snapshot = gtk::Snapshot::new();
                gtk::WidgetPaintable::new(Some(&window)).snapshot(
                    &snapshot,
                    window.width() as f64,
                    window.height() as f64,
                );
                window
                    .renderer()
                    .unwrap()
                    .render_texture(snapshot.to_node().unwrap(), None)
                    .save_to_png(format!("{dir}/detectors-{scheme:?}.png"))
                    .unwrap();
            }
        }
        window.close();
    }
}
