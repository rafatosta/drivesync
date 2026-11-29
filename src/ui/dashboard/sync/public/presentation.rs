use super::labels;
use drivesync_engine::{sync_view::*, SynchronizationItem};
use gettextrs::gettext;
use gtk::glib;

pub(super) fn name(item: Option<&SynchronizationItem>) -> String {
    item.and_then(|i| {
        i.display_name.clone().or_else(|| {
            i.local_path
                .as_ref()?
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
        })
    })
    .unwrap_or_default()
}

pub(super) fn metric(label: &str, n: usize) -> String {
    format!("{} · {}", gettext(label), number(n as u64))
}

fn number(value: u64) -> String {
    glib::Variant::from(value).print(false).to_string()
}

fn quantity(q: Quantity) -> String {
    use Unit::*;
    let bytes = matches!(
        q.unit,
        Bytes
            | BytesRead
            | BytesReceived
            | BytesWritten
            | BytesSubmitted
            | BytesSubmittedThisAttempt
            | BytesConfirmed
            | BytesHashed
    );
    let format = |n| {
        if bytes {
            glib::format_size(n).to_string()
        } else {
            number(n)
        }
    };
    let done = format(q.processed);
    let value = q.total.map_or_else(
        || done.clone(),
        |total| {
            gettext("{done} of {total}")
                .replace("{done}", &done)
                .replace("{total}", &format(total))
        },
    );
    if bytes {
        value
    } else {
        format!("{} · {value}", labels::unit(q.unit))
    }
}

#[derive(Default)]
pub(super) struct Measurement {
    pub text: String,
    pub fraction: Option<f64>,
    pub busy: bool,
}
impl Measurement {
    pub fn from_progress(p: &Progress, speed: Option<u64>) -> Self {
        let fraction = p.primary.and_then(|q| {
            q.total
                .filter(|&total| total > 0 && q.processed <= total)
                .map(|total| q.processed as f64 / total as f64)
        });
        let mut parts = Vec::new();
        if let Some(q) = p.primary {
            parts.push(quantity(q));
        }
        for q in &p.quantities {
            if Some(*q) != p.primary
                && !matches!(
                    q.unit,
                    Unit::Bytes
                        | Unit::BytesRead
                        | Unit::BytesWritten
                        | Unit::BytesSubmitted
                        | Unit::BytesReceived
                        | Unit::BytesSubmittedThisAttempt
                        | Unit::BytesConfirmed
                        | Unit::BytesHashed
                )
            {
                parts.push(quantity(*q));
            }
        }
        if let Some(speed) = speed {
            parts.push(gettext("{size}/s").replace("{size}", &glib::format_size(speed)));
        }
        Self {
            text: parts.join(" · "),
            fraction,
            busy: fraction.is_none() && p.coverage != Coverage::Unavailable,
        }
    }
}

pub(super) struct ActionText {
    pub title: String,
    pub item: String,
    pub stage: String,
    pub progress: Measurement,
}
impl From<&Action> for ActionText {
    fn from(a: &Action) -> Self {
        let step = a.current_step();
        let title = labels::action(a.kind);
        let mut stage = step
            .map(|s| labels::stage(s.kind))
            .filter(|s| *s != title)
            .unwrap_or_default();
        let wait = match (a.state, step.map(|s| s.state)) {
            (ActivityState::Waiting(w), _) | (_, Some(ActivityState::Waiting(w))) => {
                Some(labels::wait(w))
            }
            _ => None,
        };
        if let Some(w) = wait {
            if stage != w {
                stage = [stage, w]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
            }
        }
        Self {
            title,
            item: name(
                a.item
                    .as_ref()
                    .or_else(|| step.and_then(|s| s.item.as_ref())),
            ),
            stage,
            progress: Measurement::from_progress(
                step.map_or(&a.progress, |s| &s.progress),
                step.and_then(|s| s.bytes_per_second),
            ),
        }
    }
}
pub(super) fn conditions(state: &State) -> Vec<String> {
    let mut lines = Vec::new();
    let a = &state.attention;
    for (count, label) in [(a.conflicts, "Conflicts"), (a.failures, "Failures")] {
        if count > 0 {
            lines.push(metric(label, count));
        }
    }
    if !state.available {
        lines.push(gettext("Synchronization unavailable"));
    }
    if a.intervention {
        lines.push(gettext("Intervention required"));
    }
    if a.unconfirmed_effects {
        lines.push(gettext("Unconfirmed effects"));
    }
    lines
}
