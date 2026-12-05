use super::*;

fn identity() -> PlaceholderIdentity {
    PlaceholderIdentity {
        account_id: AccountId("account".into()),
        provider_id: ProviderId("provider".into()),
        sync_root_id: SyncRootId("root".into()),
        item_id: ItemId("item".into()),
        remote_id: RemoteId("remote".into()),
    }
}

#[test]
fn download_and_export_round_trip_without_paths_or_credentials() {
    for source in [
        ContentSource::Download,
        ContentSource::Export {
            mime_type: "application/pdf".into(),
        },
    ] {
        let value = Placeholder::new(identity(), source).unwrap();
        let bytes = value.encode().unwrap();
        assert_eq!(Placeholder::decode(&bytes).unwrap(), value);
        assert!(bytes.starts_with(MAGIC));
        assert!(bytes.len() <= MAX_DESCRIPTOR_BYTES);
    }
}

#[test]
fn untrusted_descriptors_cannot_cross_identity_boundaries() {
    let value = Placeholder::new(identity(), ContentSource::Download).unwrap();
    value.check_identity(&identity()).unwrap();
    for index in 0..5 {
        let mut other = identity();
        match index {
            0 => other.account_id.0.push('x'),
            1 => other.provider_id.0.push('x'),
            2 => other.sync_root_id.0.push('x'),
            3 => other.item_id.0.push('x'),
            _ => other.remote_id.0.push('x'),
        }
        assert_eq!(
            value.check_identity(&other),
            Err(PlaceholderError::ScopeMismatch)
        );
    }
}

#[test]
fn malformed_unknown_and_oversized_formats_are_refused() {
    let value = Placeholder::new(identity(), ContentSource::Download).unwrap();
    let bytes = value.encode().unwrap();
    for invalid in [
        b"{}".to_vec(),
        bytes[..bytes.len() / 2].to_vec(),
        [bytes.clone(), b"garbage".to_vec()].concat(),
    ] {
        assert_eq!(
            Placeholder::decode(&invalid),
            Err(PlaceholderError::InvalidFormat)
        );
    }
    let mut envelope: serde_json::Value = serde_json::from_slice(&bytes[MAGIC.len()..]).unwrap();
    envelope["version"] = 2.into();
    let encode =
        |v: &serde_json::Value| [MAGIC, serde_json::to_vec(v).unwrap().as_slice()].concat();
    assert_eq!(
        Placeholder::decode(&encode(&envelope)),
        Err(PlaceholderError::UnsupportedVersion)
    );
    envelope["version"] = 1.into();
    envelope["url"] = "https://example.com".into();
    assert_eq!(
        Placeholder::decode(&encode(&envelope)),
        Err(PlaceholderError::InvalidFormat)
    );
    assert_eq!(
        Placeholder::decode(&vec![0; MAX_DESCRIPTOR_BYTES + 1]),
        Err(PlaceholderError::TooLarge)
    );
}

#[test]
fn empty_scopes_and_unvalidated_mime_values_are_refused() {
    let mut id = identity();
    id.account_id.0.clear();
    assert_eq!(
        Placeholder::new(id, ContentSource::Download),
        Err(PlaceholderError::InvalidIdentity)
    );
    for mime in [
        "",
        "application",
        "application/pdf\n",
        "text/",
        "text/html; charset=utf-8",
        "a/b/c",
    ] {
        assert_eq!(
            Placeholder::new(
                identity(),
                ContentSource::Export {
                    mime_type: mime.into()
                }
            ),
            Err(PlaceholderError::InvalidSource)
        );
    }
}

#[test]
fn suffix_preserves_names_and_extensions_and_does_not_follow_paths() {
    for name in ["report.pdf", "report", "report.dsync", "Relatório.ods"] {
        let original = Path::new("folder").join(name);
        let placeholder = placeholder_path(&original).unwrap();
        assert_eq!(
            placeholder.file_name().unwrap().to_str().unwrap(),
            format!("{name}.dsync")
        );
        assert_eq!(content_path(&placeholder).unwrap(), original);
    }
    for name in [
        ".dsync",
        "report.pdf",
        ".drivesync.dsync",
        ".drivesync-transfer-x.dsync",
    ] {
        assert_eq!(
            content_path(Path::new(name)),
            Err(PlaceholderError::InvalidName)
        );
    }
    assert_eq!(
        placeholder_path(Path::new(&"x".repeat(250))),
        Err(PlaceholderError::InvalidName)
    );
    assert!(placeholder_path(Path::new(&"x".repeat(249))).is_ok());
}
