use super::*;
use crate::views::header::SEGMENT_CONNECTION_ID;
use crate::views::testbench::PROVIDERS_LINE_ID;
use std::path::{Path, PathBuf};

fn fixture() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/testbench");
    if dir.join("vendor/autoload.php").is_file() {
        Some(dir)
    } else {
        eprintln!("skipping: Testbench fixture missing, run scripts/make-testbench-fixture.sh");
        None
    }
}

#[gpui_kit::test]
fn a_testbench_tab_shows_providers_and_versions(cx: &mut TestAppContext) {
    let Some(project) = fixture() else { return };
    let Some(h) = open_on(cx, TargetSpec::local(&project)) else {
        return;
    };
    assert!(!h.present(cx, PROVIDERS_LINE_ID));
    h.run(cx, "<?php\napp('fixture.foo')");

    let tab = h.tab(cx);
    let providers = tab.read_with(cx, |tab, _| {
        tab.run.ready.as_ref().and_then(|r| r.testbench.clone())
    });
    let providers = providers.expect("testbench info").providers;
    assert!(
        providers.contains(&"Fixture\\FooServiceProvider".to_owned()),
        "{providers:?}"
    );
    assert_eq!(
        h.label(cx, PROVIDERS_LINE_ID),
        "Package providers booted: FooServiceProvider"
    );
    assert_eq!(h.label(cx, SEGMENT_CONNECTION_ID), "Testbench");

    let status = h.label(cx, STATUS_BAR_ID);
    assert!(status.starts_with("Laravel "), "{status}");
    let testbench = status.split(" | ").nth(1).unwrap_or_default();
    assert!(
        testbench.starts_with("Testbench 1") && testbench.contains('.'),
        "{status}"
    );
    assert!(status.contains(" | sqlite | "), "{status}");
    assert!(
        status.contains(" | migrated | ") || status.contains(" | not migrated | "),
        "{status}"
    );
}
