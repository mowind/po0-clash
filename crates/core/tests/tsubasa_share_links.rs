use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use po0_core::{Core, CoreOptions, Platform};

fn temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("po0-core-tsubasa-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(dir: &Path) -> CoreOptions {
    CoreOptions {
        data_dir: dir.join("core"),
        platform: Platform::MacOs,
        mihomo_path: None,
        legacy_prefs: None,
        legacy_database: None,
        app_version: "test".into(),
    }
}

#[test]
fn invalid_tsubasa_links_do_not_take_names_or_rename_targets() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let text = [
        "tsubasa://pw@example.com:15300?transport=quic#A",
        "tsubasa://pw@example.com:15300?insecure=0#A",
        "tsubasa://pw@example.com:15300?fec=1#A",
        "tsubasa://pw@example.com:15300?transport=nope#A",
        "tsubasa://pw@example.com:15300?streams-tcp=1#A",
    ]
    .join("\n");
    let profile = core.import_links(text).unwrap().profile;
    let names = |core: &Core| -> Vec<String> {
        core.share_nodes(profile.id.clone())
            .unwrap()
            .into_iter()
            .map(|node| node.name)
            .collect()
    };
    assert_eq!(names(&core), ["A", "A-01", "A-02"]);

    core.rename_share_node(profile.id.clone(), "A-01".into(), "B".into())
        .unwrap();
    assert_eq!(names(&core), ["A", "B", "A-01"]);
    assert!(
        core.profile_content(profile.id.clone())
            .unwrap()
            .contains("#B")
    );

    core.remove_share_node(profile.id.clone(), "A".into())
        .unwrap();
    assert_eq!(names(&core), ["B", "A"]);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}
