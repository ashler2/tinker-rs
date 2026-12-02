use super::*;
use crate::views::guard::{
    GUARD_DIALOG_ID, GUARD_HOST_INPUT_ID, GUARD_RUN_ID, GUARD_SCAN_ID, GUARD_SHEET_ID,
    PROD_EDGE_ID, STAGING_EDGE_ID, guard_line_id,
};
use crate::views::header::SEGMENT_CONNECTION_ID;
use crate::views::status_bar::ENV_SEGMENT_ID;
use crate::views::switcher::{
    CONN_NOTE_ID, SWITCHER_ID, conn_failed_id, conn_retry_id, conn_row_id,
};
use tinker_core::transport::{Connection, ConnectionKind, Environment};

/// A window on plain local PHP marked as an environment, so guarded runs really run.
fn open_marked(cx: &mut TestAppContext, name: &str, env: Environment) -> Option<Harness> {
    let mut spec = TargetSpec::sandbox();
    spec.connection.name = name.into();
    spec.connection.env = Some(env);
    open_with(
        cx,
        |_| {},
        move |runtime, window, cx| {
            let workspace = Workspace::new(runtime, TargetSpec::sandbox(), window, cx);
            workspace
                .active_tab()
                .update(cx, |tab, cx| tab.set_spec(spec, cx));
            workspace
        },
    )
}

/// An SSH connection whose host is rejected before anything is spawned.
fn unreachable_ssh(name: &str, env: Option<Environment>) -> Connection {
    Connection {
        name: name.into(),
        kind: ConnectionKind::Ssh {
            host: "-unreachable".into(),
            port: None,
            batch_mode: true,
        },
        project_path: Some("/var/www/shop".into()),
        php: None,
        env,
        confirm_writes: false,
    }
}

fn running(h: &Harness, cx: &mut TestAppContext) -> bool {
    h.tab(cx).read_with(cx, |tab, _| tab.run.is_running())
}

#[gpui_kit::test]
fn first_production_run_shows_the_sheet_once(cx: &mut TestAppContext) {
    let Some(h) = open_marked(cx, "prod-web-1", Environment::Production) else {
        return;
    };
    h.set_code(
        cx,
        "<?php\n// $order->delete();\n$note = 'update()';\n1 + 1",
    );
    h.wait_for(cx, |tab| tab.session().is_some());

    h.press(cx, "secondary-r");
    assert!(h.present(cx, GUARD_SHEET_ID));
    assert!(!h.present(cx, GUARD_DIALOG_ID));
    assert!(!running(&h, cx));
    assert!(
        h.label(cx, GUARD_SCAN_ID)
            .starts_with("No direct writes detected")
    );

    h.press(cx, "enter");
    assert!(!h.present(cx, GUARD_SHEET_ID));
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);

    h.press(cx, "secondary-r");
    assert!(!h.present(cx, GUARD_SHEET_ID));
    assert!(running(&h, cx));
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);
}

#[gpui_kit::test]
fn production_writes_need_the_host_typed_every_time(cx: &mut TestAppContext) {
    let Some(h) = open_marked(cx, "prod-web-1", Environment::Production) else {
        return;
    };
    h.set_code(
        cx,
        "<?php\nclass O { function update($a) { return $a; } }\n(new O)->update([1]);",
    );
    h.wait_for(cx, |tab| tab.session().is_some());

    h.press(cx, "secondary-r");
    assert!(h.present(cx, GUARD_DIALOG_ID), "first run with writes");
    assert!(!h.present(cx, GUARD_SHEET_ID), "only the typed confirm");
    assert_eq!(h.label(cx, guard_line_id(3)), "write");
    assert_eq!(h.label(cx, guard_line_id(1)), "line");
    assert!(
        h.label(cx, GUARD_SCAN_ID)
            .starts_with("Possible writes detected: update() on line 3")
    );

    h.click(cx, GUARD_RUN_ID);
    h.press(cx, "secondary-shift-enter");
    assert!(
        h.present(cx, GUARD_DIALOG_ID),
        "disabled until the host matches"
    );
    assert!(!running(&h, cx));

    h.with_window(cx, |window, cx| window.input("prod-web-1", cx));
    assert_eq!(h.label(cx, GUARD_HOST_INPUT_ID), "prod-web-1");
    h.press(cx, "secondary-r");
    assert!(h.present(cx, GUARD_DIALOG_ID), "⌘R does nothing while open");
    assert!(!running(&h, cx));

    h.press(cx, "secondary-shift-enter");
    assert!(!h.present(cx, GUARD_DIALOG_ID));
    assert!(running(&h, cx));
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);

    h.press(cx, "secondary-r");
    assert!(h.present(cx, GUARD_DIALOG_ID), "asks every time");
    h.press(cx, "escape");
    assert!(!h.present(cx, GUARD_DIALOG_ID));
    assert!(!running(&h, cx));
}

#[gpui_kit::test]
fn staging_asks_only_for_destructive_code(cx: &mut TestAppContext) {
    let Some(h) = open_marked(cx, "staging-1", Environment::Staging) else {
        return;
    };
    h.set_code(
        cx,
        "<?php\nclass O { function update() { return 1; } }\n(new O)->update();",
    );
    h.wait_for(cx, |tab| tab.session().is_some());
    h.press(cx, "secondary-r");
    assert!(!h.present(cx, GUARD_SHEET_ID));
    assert!(!h.present(cx, GUARD_DIALOG_ID));
    h.wait_for(cx, |tab| tab.run.status == Status::Finished);

    h.set_code(
        cx,
        "<?php\nclass O { static function truncate() { return 1; } }\nO::truncate();",
    );
    h.press(cx, "secondary-r");
    assert!(h.present(cx, GUARD_DIALOG_ID));
    h.press(cx, "escape");
}

#[gpui_kit::test]
fn the_run_button_asks_too(cx: &mut TestAppContext) {
    let Some(h) = open_marked(cx, "prod-web-1", Environment::Production) else {
        return;
    };
    h.wait_for(cx, |tab| tab.session().is_some());
    h.click(cx, RUN_ID);
    assert!(h.present(cx, GUARD_SHEET_ID));
    assert!(!running(&h, cx));
}

#[gpui_kit::test]
fn environments_mark_the_tab(cx: &mut TestAppContext) {
    let Some(h) = open_marked(cx, "staging-1", Environment::Staging) else {
        return;
    };
    assert!(h.present(cx, STAGING_EDGE_ID));
    assert!(!h.present(cx, PROD_EDGE_ID));
    assert_eq!(h.label(cx, ENV_SEGMENT_ID), "staging");

    h.update(cx, |w, window, cx| {
        w.open_spec(TargetSpec::sandbox(), true, window, cx)
    });
    assert!(!h.present(cx, STAGING_EDGE_ID));
    assert!(!h.present(cx, PROD_EDGE_ID));
    assert!(!h.present(cx, ENV_SEGMENT_ID));
}

#[gpui_kit::test]
fn remote_targets_follow_app_env(cx: &mut TestAppContext) {
    let spec = TargetSpec::connection(unreachable_ssh("web-1", None));
    let Some(h) = open_on(cx, spec) else { return };
    h.wait_for(cx, |tab| matches!(tab.session, SessionSlot::Failed(_)));
    assert!(!h.present(cx, PROD_EDGE_ID));

    h.press(cx, "secondary-r");
    assert!(h.present(cx, GUARD_SHEET_ID), "unknown APP_ENV asks first");
    h.press(cx, "escape");

    let ready: tinker_core::protocol::Ready = serde_json::from_value(serde_json::json!({
        "driver": "laravel",
        "php": "8.3.14",
        "boot_ms": 12.0,
        "pid": 1,
        "app_env": "production",
    }))
    .unwrap();
    let tab = h.tab(cx);
    tab.update(cx, |tab, cx| {
        tab.run.ready = Some(ready);
        cx.notify();
    });
    assert!(h.present(cx, PROD_EDGE_ID));
    assert_eq!(h.label(cx, ENV_SEGMENT_ID), "production");
    let title = h.read(cx, |w, cx| {
        let tab = w.active_tab().read(cx);
        crate::views::header::title_for(
            &tab.spec,
            tab.title.as_deref(),
            crate::views::guard::tab_env(tab),
        )
    });
    assert_eq!(title, "shop web-1 PROD");
}

fn open_with_connections(cx: &mut TestAppContext) -> Option<Harness> {
    open_with(
        cx,
        |storage| {
            storage
                .save_connections(&[unreachable_ssh("staging-1", Some(Environment::Staging))])
                .unwrap();
        },
        |runtime, window, cx| Workspace::new(runtime, TargetSpec::sandbox(), window, cx),
    )
}

#[gpui_kit::test]
fn switching_connection_on_a_tab_with_code_opens_a_new_tab(cx: &mut TestAppContext) {
    let Some(h) = open_with_connections(cx) else {
        return;
    };
    let code = h.code(cx);
    h.click(cx, SEGMENT_CONNECTION_ID);
    assert!(h.present(cx, SWITCHER_ID));
    assert!(h.present(cx, CONN_NOTE_ID));
    h.click(cx, conn_row_id(0));
    assert!(!h.present(cx, SWITCHER_ID));
    let (tabs, active, first_code, first_local) = h.read(cx, |w, cx| {
        let first = w.tabs[0].read(cx);
        (
            w.tabs.len(),
            w.active_tab().read(cx).spec.connection.name.clone(),
            first.code(cx),
            first.spec.connection.is_local(),
        )
    });
    assert_eq!(tabs, 2);
    assert_eq!(active, "staging-1");
    assert_eq!(first_code, code);
    assert!(first_local);

    h.update(cx, |w, window, cx| w.activate(0, window, cx));
    h.click(cx, SEGMENT_CONNECTION_ID);
    h.with_window(cx, |window, cx| {
        window.click_with_modifiers(conn_row_id(0), Modifiers::alt(), cx)
    });
    let (tabs, first) = h.read(cx, |w, cx| {
        (
            w.tabs.len(),
            w.tabs[0].read(cx).spec.connection.name.clone(),
        )
    });
    assert_eq!(tabs, 2, "⌥ retargets this tab");
    assert_eq!(first, "staging-1");
    assert_eq!(h.code(cx), code);
}

#[gpui_kit::test]
fn failed_connections_show_stderr_and_retry(cx: &mut TestAppContext) {
    let Some(h) = open_with_connections(cx) else {
        return;
    };
    h.update(cx, |w, window, cx| {
        let spec = TargetSpec::connection(w.runtime.storage().connections()[0].clone());
        w.open_spec(spec, false, window, cx)
    });
    h.wait_for(cx, |tab| matches!(tab.session, SessionSlot::Failed(_)));
    h.click(cx, SEGMENT_CONNECTION_ID);
    assert!(h.label(cx, conn_failed_id(0)).contains("invalid host"));
    h.click(cx, conn_retry_id(0));
    let reopened = h
        .tab(cx)
        .read_with(cx, |tab, _| matches!(tab.session, SessionSlot::Opening));
    assert!(reopened);
    h.wait_for(cx, |tab| matches!(tab.session, SessionSlot::Failed(_)));
}

#[gpui_kit::test]
fn connections_dialog_sets_the_environment(cx: &mut TestAppContext) {
    use crate::views::panels::{CONNECTION_CONFIRM_WRITES_ID, connection_env_id};
    let Some(h) = open(cx) else { return };
    h.press(cx, "secondary-shift-c");
    h.click(cx, "connection-kind-ssh");
    let (name, target) = h.read(cx, |w, _| {
        let form = w.connection_form.as_ref().unwrap();
        (form.name.clone(), form.target.clone())
    });
    h.set_input(cx, move |_| name, "staging-1");
    h.set_input(cx, move |_| target, "staging.invalid");
    h.click(cx, connection_env_id(Some(Environment::Staging)));
    h.click(cx, CONNECTION_CONFIRM_WRITES_ID);
    h.click(cx, CONNECTION_SAVE_ID);
    let saved = h.storage().connections();
    assert_eq!(saved[0].env, Some(Environment::Staging));
    assert!(saved[0].confirm_writes);

    h.click(cx, connection_env_id(None));
    h.click(cx, CONNECTION_SAVE_ID);
    assert_eq!(h.storage().connections()[0].env, None);
}

const B_CODE: &str = "$user = User::first();
User::all()
    ->map(fn ($u) => [
        'name' => $u->name,
        'sessions' => DB::table('sessions')->where('user_id', $u->id)->count(),
    ]);

User::whereKey(0)->update(['name' => 'nobody']);";

#[gpui_kit::test]
fn queries_group_the_n_plus_one_and_mark_writes(cx: &mut TestAppContext) {
    use crate::views::queries::{
        GROUPED_ID, IN_ORDER_ID, QUERIES_BADGE_ID, QUERIES_SUMMARY_ID, group_hint_id, group_id,
        group_more_id, query_id, query_write_id,
    };
    let Some(fixture) = crate::completion::laravel_fixture() else {
        return;
    };
    let Some(h) = open_on(cx, TargetSpec::local(fixture)) else {
        return;
    };
    h.run(cx, B_CODE);
    assert_eq!(h.label(cx, QUERIES_BADGE_ID), "danger");
    let tab = h.tab(cx);
    tab.update(cx, |tab, cx| {
        tab.view.section = Section::Queries;
        cx.notify();
    });
    let summary = h.label(cx, QUERIES_SUMMARY_ID);
    assert!(summary.starts_with("13 queries"), "{summary}");
    assert!(summary.ends_with("1 repeated 1 write"), "{summary}");
    assert_eq!(h.label(cx, group_id(0)), "×10 N+1 line 5");
    assert!(h.present(cx, query_id(2)));
    assert!(!h.present(cx, query_id(5)));
    assert_eq!(h.label(cx, group_more_id(0)), "Show 7 more");
    assert!(
        h.label(cx, group_hint_id(0))
            .starts_with("The same query ran 10 times from line 5.")
    );
    assert!(h.present(cx, query_write_id(12)));
    assert!(h.label(cx, query_id(12)).starts_with("update"));

    h.click(cx, group_more_id(0));
    assert!(h.present(cx, query_id(11)));
    h.click(cx, IN_ORDER_ID);
    assert!(!h.present(cx, group_id(0)));
    assert!(h.present(cx, query_id(11)));
    h.click(cx, GROUPED_ID);
    assert!(h.present(cx, group_id(0)));

    h.run(cx, "<?php\nforeach ([1, 2] as $i) { User::find($i); }");
    assert_eq!(h.label(cx, QUERIES_BADGE_ID), "warn");
}
