use super::*;

#[test]
fn introspection_xml_declares_the_versioned_read_only_properties() {
    let node = gio::DBusNodeInfo::for_xml(contract_impl::INTERFACE_XML).unwrap();
    let interface = node.lookup_interface(contract_impl::INTERFACE).unwrap();
    assert!(interface.lookup_property("ApiVersion").is_some());
    assert!(interface.lookup_property("Snapshot").is_some());
    assert!(interface.lookup_property("Unknown").is_none());
    assert!(contract_impl::INTERFACE_XML.contains("type=\"u\""));
    assert!(contract_impl::INTERFACE_XML.contains("type=\"a{sv}\""));
    assert!(contract_impl::INTERFACE_XML.contains("EmitsChangedSignal"));
    assert!(contract_impl::INTERFACE_XML.contains("value=\"const\""));
}

#[test]
fn snapshot_variant_matches_the_declared_gvariant_model() {
    let variant = sample_snapshot().to_variant();
    assert_eq!(variant.type_().as_str(), "a{sv}");
    let dict = variant.get::<HashMap<String, glib::Variant>>().unwrap();
    assert_eq!(dict["revision"].get::<u64>(), Some(3));
    assert_eq!(dict["updated_at_ms"].get::<u64>(), Some(1_700_000_000_000));
    assert_eq!(dict["state"].get::<String>().as_deref(), Some("syncing"));
    assert_eq!(dict["health"].get::<String>().as_deref(), Some("pending"));
    assert_eq!(dict["progress"].get::<String>().as_deref(), Some("partial"));
    assert_eq!(dict["active_accounts"].get::<u32>(), Some(1));
    assert_eq!(dict["working_accounts"].get::<u32>(), Some(1));
    assert_eq!(dict["waiting_accounts"].get::<u32>(), Some(0));
    assert_eq!(dict["attention_accounts"].get::<u32>(), Some(1));
    assert_eq!(dict["conflict_count"].get::<u32>(), Some(1));
    assert_eq!(dict["details_shared"].get::<bool>(), Some(false));
    assert_eq!(dict["accounts"].type_().as_str(), "aa{sv}");
    assert_eq!(dict["featured"].type_().as_str(), "a{sv}");

    let accounts = dict["accounts"]
        .get::<Vec<HashMap<String, glib::Variant>>>()
        .unwrap();
    let account = &accounts[0];
    assert_eq!(
        account["id"].get::<String>().as_deref(),
        Some("opaque-account")
    );
    assert_eq!(
        account["provider"].get::<String>().as_deref(),
        Some("google")
    );
    assert_eq!(
        account["health"].get::<String>().as_deref(),
        Some("pending")
    );
    assert_eq!(account["configured"].get::<bool>(), Some(true));
    assert_eq!(account["actions"].type_().as_str(), "aa{sv}");
    assert_eq!(account["attention"].type_().as_str(), "a{sv}");

    let actions = account["actions"]
        .get::<Vec<HashMap<String, glib::Variant>>>()
        .unwrap();
    let action = &actions[0];
    assert_eq!(
        action["kind"].get::<String>().as_deref(),
        Some("sync.download")
    );
    assert_eq!(
        action["direction"].get::<String>().as_deref(),
        Some("to-local")
    );
    assert_eq!(action["current_step"].type_().as_str(), "a{sv}");
    assert_eq!(action["progress"].type_().as_str(), "a{sv}");

    let step = action["current_step"]
        .get::<HashMap<String, glib::Variant>>()
        .unwrap();
    let progress = step["progress"]
        .get::<HashMap<String, glib::Variant>>()
        .unwrap();
    assert_eq!(
        progress["kind"].get::<String>().as_deref(),
        Some("determined")
    );
    assert_eq!(
        progress["unit"].get::<String>().as_deref(),
        Some("bytes-received")
    );
    assert_eq!(progress["completed"].get::<u64>(), Some(10));
    assert_eq!(progress["total"].get::<u64>(), Some(100));
    assert_eq!(progress["bytes_per_second"].get::<u64>(), Some(2_048));
}
