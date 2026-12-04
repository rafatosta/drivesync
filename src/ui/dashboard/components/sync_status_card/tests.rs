use super::*;

#[test]
#[ignore = "requires an isolated GTK display"]
fn sync_health_card_visual_fixture() {
    adw::init().unwrap();
    let card = SyncStatusCard::new();
    let calls = Rc::new(Cell::new(0));
    card.connect_activated({
        let calls = calls.clone();
        move |_| calls.set(calls.get() + 1)
    });
    let window = gtk::Window::builder()
        .default_width(420)
        .child(&card.widget)
        .build();
    window.present();
    for theme in [adw::ColorScheme::ForceLight, adw::ColorScheme::ForceDark] {
        adw::StyleManager::default().set_color_scheme(theme);
        let mut heights = Vec::new();
        for (state, actionable) in [
            (SyncHealth::Healthy, false),
            (SyncHealth::Pending, true),
            (SyncHealth::NeedsAttention, true),
            (SyncHealth::InitialSync, false),
            (SyncHealth::Checking, false),
            (SyncHealth::Healthy, false),
        ] {
            card.update(state);
            assert_eq!(card.row.is_activatable(), actionable);
            assert_eq!(card.arrow.is_visible(), actionable);
            heights.push(card.row.measure(gtk::Orientation::Vertical, 320).0);
            assert!(
                gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap())
                    .has_icon(card.icon.icon_name().unwrap().as_str())
            );
            let before = calls.get();
            card.row.emit_by_name::<()>("activated", &[]);
            assert_eq!(calls.get(), before + usize::from(actionable));
        }
        assert!(heights.iter().all(|height| *height == heights[0]));
    }
    window.close();
}
