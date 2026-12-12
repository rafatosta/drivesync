//! User-facing gallery fixtures. Compiled only into the test executable.
use adw::{
    gtk::{self, glib, graphene, gsk},
    prelude::*,
};
use drivesync_engine::{Account, AccountId, AccountState, ProviderId, Timestamp};
use std::{cell::RefCell, path::PathBuf};

pub(crate) fn settle() {
    let main = glib::MainLoop::new(None, false);
    let done = main.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || done.quit());
    main.run();
}

pub(crate) fn find(root: &impl IsA<gtk::Widget>, name: &str) -> gtk::Widget {
    fn search(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
        if root.widget_name() == name {
            return Some(root.clone());
        }
        let mut child = root.first_child();
        while let Some(widget) = child {
            if let Some(found) = search(&widget, name) {
                return Some(found);
            }
            child = widget.next_sibling();
        }
        None
    }
    search(root.as_ref(), name).unwrap_or_else(|| panic!("Missing gallery widget: {name}"))
}

/// Composes snapshots of actual GTK windows, including transient windows and CSD.
/// Separate native dialogs are centered over their parent; no dialog-only crop is saved.
pub(crate) struct Capture {
    output: PathBuf,
    entries: RefCell<Vec<serde_json::Value>>,
}
impl Capture {
    fn new() -> Self {
        let output = PathBuf::from(std::env::var_os("DRIVESYNC_SCREENSHOT_OUTPUT").unwrap());
        std::fs::create_dir_all(&output).unwrap();
        Self {
            output,
            entries: RefCell::default(),
        }
    }
    pub(crate) fn window(&self, window: &gtk::Window, name: &str) {
        window.present();
        settle();
        let node = Self::node(window);
        self.save(window, &node, name, false, window.width(), window.height());
    }
    pub(crate) fn dialog(&self, parent: &gtk::Window, dialog: &gtk::Window, name: &str) {
        assert_eq!(dialog.transient_for().as_ref(), Some(parent));
        assert!(
            parent.is_visible(),
            "Dialogs require a visible application behind them"
        );
        dialog.present();
        settle();
        let mut layers = vec![dialog.clone(), parent.clone()];
        while let Some(ancestor) = layers.last().unwrap().transient_for() {
            assert!(!layers.contains(&ancestor), "Transient window cycle");
            layers.push(ancestor);
        }
        layers.reverse();
        let root = &layers[0];
        let width = root.width();
        let height = root.height();
        let scene = gtk::Snapshot::new();
        scene.append_node(Self::node(root));
        for layer in &layers[1..] {
            assert!(layer.is_visible());
            assert!(
                layer.width() < width && layer.height() < height,
                "Dialog must fit inside the application scene: {name}"
            );
            scene.save();
            scene.translate(&graphene::Point::new(
                ((width - layer.width()) / 2) as f32,
                ((height - layer.height()) / 2) as f32,
            ));
            scene.push_shadow(&[gsk::Shadow::new(
                gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.25),
                0.0,
                6.0,
                18.0,
            )]);
            scene.append_node(Self::node(layer));
            scene.pop();
            scene.restore();
        }
        self.save(root, &scene.to_node().unwrap(), name, true, width, height);
    }
    fn node(window: &gtk::Window) -> gsk::RenderNode {
        let snapshot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(window)).snapshot(
            &snapshot,
            window.width() as f64,
            window.height() as f64,
        );
        snapshot
            .to_node()
            .expect("Mapped native window must render")
    }
    fn save(
        &self,
        window: &gtk::Window,
        node: &gsk::RenderNode,
        name: &str,
        dialog: bool,
        width: i32,
        height: i32,
    ) {
        let viewport = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
        window
            .renderer()
            .unwrap()
            .render_texture(node, Some(&viewport))
            .save_to_png(self.output.join(format!("{name}.png")))
            .unwrap();
        self.entries.borrow_mut().push(serde_json::json!({"file":format!("{name}.png"),"dialog_over_application":dialog,"width":width,"height":height}));
        println!("Captured {name}");
    }
    fn finish(&self) {
        std::fs::write(self.output.join("manifest.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "fictional_data":true,"language":std::env::var("LANGUAGE").unwrap(),"screenshots":self.entries.borrow().as_slice()
        })).unwrap()).unwrap();
    }
}

pub(crate) fn accounts() -> Vec<Account> {
    [
        (
            "personal",
            crate::screenshots::fictional("Personal", "Pessoal"),
            "alex.silva@example.com",
            AccountState::Connected,
        ),
        (
            "studio",
            crate::screenshots::fictional("Aurora Studio", "Estúdio Aurora"),
            "alex.design@example.com",
            AccountState::Connected,
        ),
        (
            "studies",
            crate::screenshots::fictional("Studies", "Estudos"),
            "alex.estudos@example.com",
            AccountState::Connected,
        ),
        (
            "archive",
            crate::screenshots::fictional("Family archive", "Arquivo de família"),
            "alex.familia@example.com",
            AccountState::Connected,
        ),
    ]
    .into_iter()
    .map(|(id, name, email, state)| Account {
        id: AccountId(format!("screenshot-{id}")),
        provider: ProviderId("google".into()),
        provider_user_id: format!("demo-{id}"),
        display_name: Some(name.into()),
        email: Some(email.into()),
        state,
        created_at: Timestamp { unix_millis: 0 },
        updated_at: Timestamp { unix_millis: 0 },
    })
    .collect()
}

pub(crate) fn context(accounts: &[Account]) -> crate::application::Context {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let directory = glib::user_data_dir().join("gallery-engine");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&directory)
        .unwrap();
    let records: serde_json::Map<String, serde_json::Value> = accounts
        .iter()
        .map(|a| {
            (
                a.id.0.clone(),
                serde_json::json!({"account":a,"key":format!("google:{}:demo",a.id.0)}),
            )
        })
        .collect();
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(directory.join("accounts.json"))
        .unwrap();
    serde_json::to_writer(file,&serde_json::json!({"version":0,"application":"com.rtosta.DriveSync.Screenshots","records":records,"intent":null})).unwrap();
    let context = crate::application::Context::default();
    glib::MainContext::default().block_on(async {
        let engine = drivesync_engine::Engine::open(drivesync_engine::EngineConfig {
            data_directory: directory,
            application_id: "com.rtosta.DriveSync.Screenshots".into(),
            google_oauth_file: None,
        })
        .await
        .unwrap();
        context.engine.replace(Some(engine));
        for (index, account) in accounts.iter().enumerate() {
            crate::services::configuration::seed_for_test(
                &crate::services::configuration::Configuration {
                    account_id: account.id.clone(),
                    on_demand: index == 2,
                    preferences: Default::default(),
                    local_uri: format!("file:///home/alex/GoogleDrive/{}", account.id.0),
                    local_display_path: format!(
                        "/home/alex/Google Drive/{}",
                        account.display_name.as_deref().unwrap()
                    ),
                    remote_id: format!("demo-folder-{index}"),
                    remote_path: format!(
                        "{}/{}",
                        fictional("My Drive", "Meu Drive"),
                        account.display_name.as_deref().unwrap()
                    ),
                },
            )
            .await;
        }
    });
    context
}

#[test]
#[ignore = "Run scripts/screenshots.sh to render the fictional user gallery"]
fn capture_user_gallery() {
    for name in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
        let path = std::env::var(name).unwrap();
        assert!(
            path.starts_with("/tmp/drivesync-screenshots-"),
            "An isolated screenshot profile is required"
        );
    }
    crate::core::i18n::init();
    gettextrs::bindtextdomain(
        "drivesync",
        std::env::var("DRIVESYNC_SCREENSHOT_LOCALE_DIR").unwrap(),
    )
    .unwrap();
    adw::init().unwrap();
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceLight);
    let app = adw::Application::builder()
        .application_id("com.rtosta.DriveSync.Screenshots")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(None::<&gtk::gio::Cancellable>).unwrap();
    let window = adw::ApplicationWindow::builder()
        .application(&app)
        .title("DriveSync")
        .default_width(1200)
        .default_height(1000)
        .build();
    let capture = Capture::new();
    let accounts = accounts();
    let context = context(&accounts);
    crate::ui::dashboard::screenshots::render(&window, &capture, &accounts, &context);
    crate::application::screenshot_dialogs(window.upcast_ref(), &capture);
    capture.finish();
    window.destroy();
}

pub(crate) fn fictional<'a>(english: &'a str, portuguese: &'a str) -> &'a str {
    if std::env::var("LANGUAGE").unwrap_or_default() == "pt_BR" {
        portuguese
    } else {
        english
    }
}
pub(crate) fn conflicts() -> Vec<drivesync_engine::conflicts::ConflictSummary> {
    use drivesync_engine::{
        conflicts::*,
        models::{Id, ItemId},
    };
    [
        fictional("Project proposal.odt", "Proposta do projeto.odt"),
        fictional("Annual budget.ods", "Orçamento anual.ods"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, name)| ConflictSummary {
        id: Id(format!("demo-{i}")),
        item_id: ItemId(format!("demo-{i}")),
        revision: 1,
        local_path: Some(format!("/home/alex/GoogleDrive/{name}").into()),
        reason: "Content".into(),
        local: ConflictVersion {
            size: Some(128_000),
            checksum: None,
            modified_at: None,
            provider_version: None,
        },
        remote: ConflictVersion {
            size: Some(136_000),
            checksum: None,
            modified_at: None,
            provider_version: None,
        },
        archive_path: "/tmp/fictional-recovery".into(),
        can_resolve: true,
        resolution_pending: false,
    })
    .collect()
}
