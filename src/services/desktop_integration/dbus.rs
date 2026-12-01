//! D-Bus object registration, bus-name ownership and signal emission.
//!
//! Registration never replaces another owner and a bus failure never affects the
//! Engine or the GUI. The object serves only the in-memory snapshot maintained by
//! the publisher; property reads perform no I/O.
use super::contract::{Snapshot, API_VERSION, INTERFACE, INTERFACE_XML, OBJECT_PATH};
use adw::{
    gtk::{gio, glib},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const REQUEST_NAME: &str = "RequestName";
const RELEASE_NAME: &str = "ReleaseName";
const NAME_LOST: &str = "NameLost";
const PRIMARY_OWNER: u32 = 1;
const ALREADY_OWNER: u32 = 4;

/// One registered object and the bus name owned by this process.
pub(crate) struct DbusService {
    bus: gio::DBusConnection,
    registration: Option<gio::RegistrationId>,
    name: String,
    owned: Rc<Cell<bool>>,
    name_lost: Option<gio::SignalSubscription>,
}

impl DbusService {
    /// Connects to the session bus, exports the interface and requests the profile name.
    pub(crate) async fn connect(
        snapshot: Rc<RefCell<Snapshot>>,
        name: String,
    ) -> Result<Self, glib::Error> {
        let bus = gio::bus_get_future(gio::BusType::Session).await?;
        Self::register(bus, snapshot, name).await
    }

    /// Exports the interface on an existing bus connection and requests the profile name.
    pub(crate) async fn register(
        bus: gio::DBusConnection,
        snapshot: Rc<RefCell<Snapshot>>,
        name: String,
    ) -> Result<Self, glib::Error> {
        let node = gio::DBusNodeInfo::for_xml(INTERFACE_XML)?;
        let interface = node.lookup_interface(INTERFACE).ok_or_else(|| {
            glib::Error::new(gio::IOErrorEnum::InvalidData, "missing desktop interface")
        })?;
        let current = snapshot.clone();
        let registration = bus
            .register_object(OBJECT_PATH, &interface)
            .property(move |_bus, _sender, _path, interface_name, property_name| {
                if interface_name != INTERFACE {
                    return false.to_variant();
                }
                match property_name {
                    "ApiVersion" => API_VERSION.to_variant(),
                    "Snapshot" => current.borrow().to_variant(),
                    _ => false.to_variant(),
                }
            })
            .build()?;
        let reply = bus
            .call_future(
                Some(DBUS),
                DBUS_PATH,
                DBUS,
                REQUEST_NAME,
                Some(&(name.as_str(), gio::BusNameOwnerFlags::DO_NOT_QUEUE.bits()).to_variant()),
                Some(glib::VariantTy::new("(u)").expect("valid D-Bus signature")),
                gio::DBusCallFlags::NONE,
                5_000,
            )
            .await?;
        let code = reply.get::<(u32,)>().map_or(0, |(code,)| code);
        if code != PRIMARY_OWNER && code != ALREADY_OWNER {
            let _ = bus.unregister_object(registration);
            return Err(glib::Error::new(
                gio::IOErrorEnum::Exists,
                "desktop bus name is owned by another process",
            ));
        }
        let owned = Rc::new(Cell::new(true));
        let lost = owned.clone();
        let name_lost = bus.subscribe_to_signal(
            Some(DBUS),
            Some(DBUS),
            Some(NAME_LOST),
            Some(DBUS_PATH),
            Some(&name),
            gio::DBusSignalFlags::NONE,
            move |_signal| {
                lost.set(false);
                glib::g_debug!("DriveSync", "Desktop integration lost its bus name");
            },
        );
        Ok(Self {
            bus,
            registration: Some(registration),
            name,
            owned,
            name_lost: Some(name_lost),
        })
    }

    /// Emits the complete snapshot through the standard PropertiesChanged signal.
    pub(crate) fn emit(&self, snapshot: &Snapshot) -> Result<(), glib::Error> {
        if !self.owned.get() {
            return Ok(());
        }
        let changed = HashMap::from([("Snapshot".to_owned(), snapshot.to_variant())]);
        let invalidated: Vec<String> = Vec::new();
        let parameters = (INTERFACE, changed, invalidated).to_variant();
        self.bus.emit_signal(
            None,
            OBJECT_PATH,
            PROPERTIES,
            "PropertiesChanged",
            Some(&parameters),
        )
    }

    /// Whether this process currently owns the profile bus name.
    pub(crate) fn is_owned(&self) -> bool {
        self.owned.get()
    }
}

impl Drop for DbusService {
    fn drop(&mut self) {
        self.name_lost.take();
        if let Some(registration) = self.registration.take() {
            let _ = self.bus.unregister_object(registration);
        }
        // Release only the name acquired above; another owner is never replaced.
        let _ = self.bus.call_sync(
            Some(DBUS),
            DBUS_PATH,
            DBUS,
            RELEASE_NAME,
            Some(&(self.name.as_str(),).to_variant()),
            Some(glib::VariantTy::new("(u)").expect("valid D-Bus signature")),
            gio::DBusCallFlags::NONE,
            1_000,
            None::<&gio::Cancellable>,
        );
    }
}
