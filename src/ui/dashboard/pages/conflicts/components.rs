//! Native presentation sections for revision-bound conflict review.
use adw::{gtk, prelude::*};
use gettextrs::gettext;

pub(super) fn text(value: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(value)
        .wrap(true)
        .xalign(0.0)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .hexpand(true)
        .build()
}

pub(super) fn card() -> gtk::Box {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 12);
    outer.add_css_class("card");
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 12);
    inner.set_margin_top(16);
    inner.set_margin_bottom(16);
    inner.set_margin_start(16);
    inner.set_margin_end(16);
    outer.append(&inner);
    outer
}

pub(super) fn content(card: &gtk::Box) -> gtk::Box {
    card.first_child().unwrap().downcast().unwrap()
}

pub(super) fn heading(value: &str) -> gtk::Label {
    let label = text(value);
    label.add_css_class("heading");
    label
}

pub(super) fn version(title: &str, icon: &str) -> (gtk::Box, gtk::Label) {
    let card = card();
    let body = content(&card);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    header.append(&gtk::Image::from_icon_name(icon));
    header.append(&heading(title));
    body.append(&header);
    let metadata = text("");
    metadata.set_selectable(true);
    body.append(&metadata);
    (card, metadata)
}

pub(super) fn option(
    title: &str,
    subtitle: &str,
    group: Option<&gtk::CheckButton>,
) -> (adw::ActionRow, gtk::CheckButton) {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .title_lines(0)
        .subtitle_lines(0)
        .build();
    row.set_use_markup(false);
    let check = gtk::CheckButton::new();
    check.set_group(group);
    check.set_valign(gtk::Align::Center);
    row.add_prefix(&check);
    row.set_activatable_widget(Some(&check));
    (row, check)
}

pub(super) fn notice() -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&gtk::Image::from_icon_name("dialog-information-symbolic"));
    row.append(&text(&gettext("Review both copies and choose which version to synchronize. Original contents are preserved in recovery copies before replacement.")));
    row
}
