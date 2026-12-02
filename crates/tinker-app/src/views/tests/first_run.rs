use super::*;
use crate::views::first_run::{
    COLLAPSED, FIRST_RUN_ID, PROJECT_SEARCH_ID, ParkedFolders, SHOW_MORE_ID, project_row_id,
};
use crate::views::sandbox::example_id;

#[gpui_kit::test]
fn restores_saved_tabs_lazily_and_saves_edits(cx: &mut TestAppContext) {
    let project = tempfile::tempdir().unwrap();
    let project_path = project.path().to_owned();
    let Some(h) = open_with(
        cx,
        |storage| {
            let mut second = SavedTab::new(&TargetSpec::sandbox(), "<?php\n2", None);
            second.title = Some("Second".into());
            SavedWorkspace {
                tabs: vec![
                    SavedTab::new(&TargetSpec::sandbox(), "<?php\n1", None),
                    second,
                ],
                active: 1,
                ..SavedWorkspace::default()
            }
            .save(storage)
            .unwrap();
        },
        |runtime, window, cx| Workspace::restore(runtime, None, window, cx),
    ) else {
        return;
    };
    assert_eq!(h.read(cx, |w, _| (w.tabs.len(), w.active)), (2, 1));
    assert_eq!(h.code(cx), "<?php\n2");
    assert_eq!(h.label(cx, header_tab_id(1)), "Second");
    let first_closed = h.read(cx, |w, cx| {
        matches!(w.tabs[0].read(cx).session, SessionSlot::Closed)
    });
    assert!(first_closed, "inactive tabs open their session on demand");

    h.set_code(cx, "");
    h.with_window(cx, |window, cx| window.input("<?php 'typed'", cx));
    h.wait_until(cx, |_| {
        SavedWorkspace::load(&h.storage()).tabs[1].code == "<?php 'typed'"
    });

    let storage = h.storage();
    h.update(cx, |workspace, window, cx| {
        let runtime = workspace.runtime.clone();
        *workspace = Workspace::restore(runtime, Some(&project_path), window, cx);
    });
    let saved_project = h.read(cx, |w, cx| {
        (
            w.tabs.len(),
            w.active,
            w.active_tab().read(cx).spec.project.clone(),
        )
    });
    assert_eq!(saved_project.0, 3);
    assert_eq!(saved_project.1, 2);
    let canonical = canonical_project(&project_path)
        .to_string_lossy()
        .into_owned();
    assert_eq!(saved_project.2.as_deref(), Some(canonical.as_str()));
    h.wait_until(cx, |_| !storage.recent_projects().is_empty());
}

fn fake_project(parked: &std::path::Path, name: &str, lock: &str) {
    let dir = parked.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("composer.json"), r#"{"require": {"php": "^8.2"}}"#).unwrap();
    std::fs::write(dir.join("composer.lock"), lock).unwrap();
}

const LARAVEL_LOCK: &str = r#"{"packages": [{"name": "laravel/framework", "version": "v13.2.0"}]}"#;
const TESTBENCH_LOCK: &str =
    r#"{"packages": [], "packages-dev": [{"name": "orchestra/testbench", "version": "v10.4.0"}]}"#;

fn open_fresh(cx: &mut TestAppContext, parked: &std::path::Path) -> Option<Harness> {
    let parked = parked.to_owned();
    open_with(
        cx,
        |_| {},
        move |runtime, window, cx| {
            cx.set_global(ParkedFolders(vec![parked]));
            Workspace::restore(runtime, None, window, cx)
        },
    )
}

fn wait_for_discovery(h: &Harness, cx: &mut TestAppContext) {
    h.wait_until(cx, |cx| {
        h.read(cx, |w, _| {
            w.first_run.as_ref().is_some_and(|f| f.found.is_some())
        })
    });
}

#[gpui_kit::test]
fn fresh_storage_shows_the_picker_and_enter_opens_the_sandbox(cx: &mut TestAppContext) {
    let parked = tempfile::tempdir().unwrap();
    fake_project(parked.path(), "shop", LARAVEL_LOCK);
    fake_project(parked.path(), "data-package", TESTBENCH_LOCK);
    let Some(h) = open_fresh(cx, parked.path()) else {
        return;
    };
    assert!(h.present(cx, FIRST_RUN_ID));
    assert_eq!(h.label(cx, project_row_id(0)), "Sandbox");
    assert_eq!(h.read(cx, |w, _| w.first_run.as_ref().unwrap().selected), 0);

    wait_for_discovery(&h, cx);
    assert_eq!(h.label(cx, project_row_id(1)), "data-package");
    assert_eq!(h.label(cx, project_row_id(2)), "shop");
    let labels = h.read(cx, |w, _| {
        let found = w.first_run.as_ref().unwrap().found.clone().unwrap();
        found
            .iter()
            .map(|p| (p.framework_label().unwrap(), p.php.clone().unwrap()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        labels,
        [
            ("Testbench 10".to_owned(), "^8.2".to_owned()),
            ("Laravel 13".to_owned(), "^8.2".to_owned())
        ]
    );
    assert!(!h.present(cx, SHOW_MORE_ID));
    h.wait_until(cx, |cx| h.read(cx, |w, cx| w.sandbox_php(cx).is_some()));
    let php = h.read(cx, |w, cx| w.sandbox_php(cx)).unwrap();
    assert!(php.starts_with("PHP 8."), "{php}");

    h.press(cx, "down");
    assert_eq!(h.read(cx, |w, _| w.first_run.as_ref().unwrap().selected), 1);
    h.press(cx, "up");
    h.press(cx, "enter");

    assert!(h.read(cx, |w, _| w.first_run.is_none()));
    assert!(!h.present(cx, FIRST_RUN_ID));
    assert_eq!(h.read(cx, |w, _| w.tabs.len()), 1);
    let (project, local) = h.tab(cx).read_with(cx, |tab, _| {
        (tab.spec.project.clone(), tab.spec.connection.is_local())
    });
    assert!(project.is_none() && local);
    assert!(h.code(cx).starts_with("<?php\n\n// Plain PHP, no project."));
    assert!(h.present(cx, example_id(1)));
}

#[gpui_kit::test]
fn the_picker_shows_more_and_searches(cx: &mut TestAppContext) {
    let parked = tempfile::tempdir().unwrap();
    for name in ["a1", "a2", "a3", "a4", "a5", "a6", "zeta"] {
        fake_project(parked.path(), name, LARAVEL_LOCK);
    }
    let Some(h) = open_fresh(cx, parked.path()) else {
        return;
    };
    wait_for_discovery(&h, cx);
    let rows =
        |h: &Harness, cx: &mut TestAppContext| h.read(cx, |w, cx| w.first_run_rows(cx).len());
    assert_eq!(rows(&h, cx), 1 + COLLAPSED);
    assert_eq!(h.label(cx, SHOW_MORE_ID), "Show 2 more");
    h.click(cx, SHOW_MORE_ID);
    assert_eq!(rows(&h, cx), 8);
    assert!(!h.present(cx, SHOW_MORE_ID));

    h.press(cx, "/");
    assert!(h.present(cx, PROJECT_SEARCH_ID));
    h.with_window(cx, |window, cx| window.input("zet", cx));
    assert_eq!(rows(&h, cx), 2);
    assert_eq!(h.label(cx, project_row_id(1)), "zeta");
    h.press(cx, "enter");

    assert!(h.read(cx, |w, _| w.first_run.is_none()));
    let zeta = canonical_project(&parked.path().join("zeta"))
        .to_string_lossy()
        .into_owned();
    let project = h.tab(cx).read_with(cx, |tab, _| tab.spec.project.clone());
    assert_eq!(project.as_deref(), Some(zeta.as_str()));
    assert_eq!(h.code(cx), NEW_TAB_CODE);
}

#[gpui_kit::test]
fn a_new_tab_or_saved_tabs_skip_the_picker(cx: &mut TestAppContext) {
    let parked = tempfile::tempdir().unwrap();
    let Some(h) = open_fresh(cx, parked.path()) else {
        return;
    };
    assert!(h.present(cx, FIRST_RUN_ID));
    h.press(cx, "secondary-t");
    assert!(!h.present(cx, FIRST_RUN_ID));
    assert_eq!(h.read(cx, |w, _| w.tabs.len()), 2);
}
