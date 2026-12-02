use super::*;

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
