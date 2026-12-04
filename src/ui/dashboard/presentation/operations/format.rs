use super::labels;
use drivesync_engine::{sync_view::*, SynchronizationItem};
use gettextrs::gettext;
use gtk::glib;

pub(in crate::ui::dashboard) fn name(item: Option<&SynchronizationItem>) -> String {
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

pub(in crate::ui::dashboard) fn number(value: u64) -> String {
    // GLib uses LC_NUMERIC grouping and returns a newly allocated UTF-8 string.
    let formatted: glib::GString = unsafe {
        glib::translate::from_glib_full(glib::ffi::g_strdup_printf(
            c"%'llu".as_ptr(),
            value as std::ffi::c_ulonglong,
        ))
    };
    formatted.into()
}

fn is_bytes(unit: Unit) -> bool {
    use Unit::*;
    matches!(
        unit,
        Bytes
            | BytesRead
            | BytesReceived
            | BytesWritten
            | BytesSubmitted
            | BytesSubmittedThisAttempt
            | BytesConfirmed
            | BytesHashed
    )
}
pub(in crate::ui::dashboard) fn quantity(q: Quantity) -> String {
    let bytes = is_bytes(q.unit);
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
