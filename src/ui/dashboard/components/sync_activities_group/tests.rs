use super::*;

#[test]
#[ignore = "Requires isolated GTK display"]
fn activities_rows_remain_allocated_across_states() {
    adw::init().unwrap();
    crate::core::i18n::init();
    if let Ok(dir) = std::env::var("DRIVESYNC_PREVIEW_LOCALEDIR") {
        gettextrs::bindtextdomain("drivesync", dir).unwrap();
    }
    let group = SyncActivitiesGroup::new();
    for row in &group.rows {
        assert_eq!(
            row.image.icon_name().as_deref(),
            Some("emoji-recent-symbolic")
        );
    }
    let window = gtk::Window::builder()
        .child(&group.widget)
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
    let rows: Vec<_> = group.rows.iter().map(|row| row.row.clone()).collect();
    let theme = gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap());
    for icon in [
        "computer-symbolic",
        "weather-overcast-symbolic",
        "edit-find-symbolic",
        "emoji-recent-symbolic",
        "object-select-symbolic",
        "dialog-warning-symbolic",
    ] {
        assert!(theme.has_icon(icon), "{icon}");
    }
    let mut heights = None;
    for state in [
        ActivityStatus::Unknown,
        ActivityStatus::Running,
        ActivityStatus::Idle,
        ActivityStatus::Interrupted,
    ] {
        let data = [
            ActivityData {
                count: Some(Count {
                    unit: Unit::EntriesVisited,
                    value: 238,
                }),
                status: state,
                partial: false,
            },
            ActivityData {
                count: Some(Count {
                    unit: Unit::ItemsCollected,
                    value: 836,
                }),
                status: state,
                partial: false,
            },
            ActivityData {
                count: Some(Count {
                    unit: Unit::Analyses,
                    value: 5236,
                }),
                status: state,
                partial: false,
            },
        ];
        group.update(&data);
        settle();
        let actual: Vec<_> = group
            .rows
            .iter()
            .map(|r| (r.row.height(), r.indicator.width(), r.indicator.height()))
            .collect();
        assert!(actual
            .iter()
            .all(|(height, width, indicator_height)| *height > 0
                && *width > 0
                && *indicator_height > 0));
        if let Some(expected) = &heights {
            assert_eq!(expected, &actual);
        } else {
            heights = Some(actual);
        }
        for (expected, row) in rows.iter().zip(&group.rows) {
            assert_eq!(expected, &row.row);
            assert!(row.row.is_mapped());
            assert_eq!(row.spinner.is_spinning(), state == ActivityStatus::Running);
        }
    }
    group.update(&[
        ActivityData {
            count: Some(Count {
                unit: Unit::EntriesVisited,
                value: 238,
            }),
            status: ActivityStatus::Running,
            partial: false,
        },
        ActivityData {
            count: Some(Count {
                unit: Unit::ItemsCollected,
                value: 836,
            }),
            status: ActivityStatus::Idle,
            partial: false,
        },
        ActivityData {
            count: Some(Count {
                unit: Unit::Analyses,
                value: 5236,
            }),
            status: ActivityStatus::Unknown,
            partial: false,
        },
    ]);
    settle();
    assert!(group.rows[0].spinner.is_spinning());
    assert!(!group.rows[1].spinner.is_spinning());
    assert!(!group.rows[2].spinner.is_spinning());
    assert_eq!(
        group.rows[1].image.icon_name().as_deref(),
        Some("object-select-symbolic")
    );
    assert!(group.rows[0].row.subtitle().unwrap().contains("238"));
    assert!(group.rows[1].row.subtitle().unwrap().contains("836"));
    for scheme in [adw::ColorScheme::ForceLight, adw::ColorScheme::ForceDark] {
        adw::StyleManager::default().set_color_scheme(scheme);
        settle();
        assert!(group.rows.iter().all(|row| row.row.is_mapped()));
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
                .render_texture(snapshot.to_node().unwrap(), None)
                .save_to_png(format!("{dir}/sync-activities-{scheme:?}.png"))
                .unwrap();
        }
    }
    window.close();
}
