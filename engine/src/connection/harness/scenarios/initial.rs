//! Initial synchronization scenarios.
use super::{super::*, bytes};

const CHUNK: usize = 256 * 1024;

fn sizes() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("sizes/empty.bin", Vec::new()),
        ("sizes/one.bin", bytes(1, 1)),
        ("sizes/small.txt", b"small text\n".to_vec()),
        ("sizes/chunk.bin", bytes(2, CHUNK)),
        ("sizes/chunk-plus-one.bin", bytes(3, CHUNK + 1)),
        ("sizes/multi-chunk.bin", bytes(4, 2 * CHUNK + 4097)),
    ]
}

#[tokio::test]
async fn empty_local_and_remote_converge_without_any_effect_suite_regular() {
    let h = Scenario::new("empty")
        .account("a", Seed::new())
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    assert!(h.api_mutations("a").is_empty());
    assert!(h.local("a").tree().is_empty());
    h.finish().await;
}

#[tokio::test]
async fn remote_only_files_of_every_size_are_downloaded_suite_regular() {
    let mut seed = Seed::new();
    for (path, content) in sizes() {
        seed = seed.remote_file(path, &content);
    }
    let h = Scenario::new("remote-only")
        .account("a", seed)
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    for (path, content) in sizes() {
        assert_eq!(h.local("a").read(path), content, "{path}");
    }
    assert!(
        h.api_mutations("a").is_empty(),
        "download must not mutate the provider"
    );
    h.finish().await;
}

#[tokio::test]
async fn local_only_files_of_every_size_are_uploaded_suite_regular() {
    let mut seed = Seed::new();
    for (path, content) in sizes() {
        seed = seed.local_file(path, &content);
    }
    let h = Scenario::new("local-only")
        .account("a", seed)
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let remote = h.remote("a");
    for (path, content) in sizes() {
        let (dir, name) = path.rsplit_once('/').unwrap();
        let dir = remote
            .find(&h.remote_root("a"), dir)
            .expect("remote directory");
        let id = remote.find(&dir, name).expect(path);
        assert_eq!(remote.read(&id), content, "{path}");
    }
    h.finish().await;
}

#[tokio::test]
async fn nested_directories_are_created_in_both_directions_suite_regular() {
    let h = Scenario::new("nested")
        .account(
            "a",
            Seed::new()
                .local_file("l1/l2/l3/deep-local.txt", b"local deep")
                .local_dir("l1/empty-local")
                .remote_file("r1/r2/r3/deep-remote.txt", b"remote deep")
                .remote_dir("r1/empty-remote"),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    assert_eq!(
        h.local("a").read("r1/r2/r3/deep-remote.txt"),
        b"remote deep"
    );
    assert!(h.local("a").path("r1/empty-remote").is_dir());
    let remote = h.remote("a");
    let mut dir = h.remote_root("a");
    for part in ["l1", "l2", "l3"] {
        dir = remote.find(&dir, part).expect(part);
    }
    assert_eq!(
        remote.read(&remote.find(&dir, "deep-local.txt").unwrap()),
        b"local deep"
    );
    h.finish().await;
}

#[tokio::test]
async fn disjoint_files_on_both_sides_are_merged_suite_regular() {
    let h = Scenario::new("disjoint")
        .account(
            "a",
            Seed::new()
                .local_file("only-local.txt", b"L")
                .remote_file("only-remote.txt", b"R"),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    assert_eq!(h.local("a").read("only-remote.txt"), b"R");
    assert!(h
        .remote("a")
        .find(&h.remote_root("a"), "only-local.txt")
        .is_some());
    h.finish().await;
}

#[tokio::test]
async fn equivalent_files_on_both_sides_are_associated_only_when_authorized_suite_regular() {
    let seed = || {
        Seed::new()
            .local_file("same.txt", b"identical")
            .remote_file("same.txt", b"identical")
    };
    let h = Scenario::new("association")
        .account("a", seed())
        .launch(Mode::InitialAssociation)
        .await;
    h.converge("a").await;
    assert!(
        h.api_mutations("a").is_empty(),
        "association must not transfer equivalent files"
    );
    assert_eq!(h.remote("a").tree(&h.remote_root("a")).len(), 1);
    h.finish().await;
}
