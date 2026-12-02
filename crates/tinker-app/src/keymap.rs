//! The app's commands and their default shortcuts, merged with the `shortcuts` setting.

use crate::app::*;
use gpui_kit::component::input::ShowCompletions;
use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke, OperatingSystem};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A bindable command. `key` uses gpui notation with `secondary` for Cmd (macOS) / Ctrl.
pub struct Command {
    pub name: &'static str,
    pub label: &'static str,
    pub key: &'static str,
    pub action: fn() -> Box<dyn Action>,
}

macro_rules! command {
    ($name:literal, $label:literal, $key:literal, $action:expr) => {
        Command {
            name: $name,
            label: $label,
            key: $key,
            action: || Box::new($action),
        }
    };
}

pub const COMMANDS: &[Command] = &[
    command!("run", "Run code", "secondary-r", Run),
    command!(
        "run_selection",
        "Run selection",
        "secondary-shift-r",
        RunSelection
    ),
    command!("cancel_run", "Cancel run", "secondary-.", CancelRun),
    command!("clear_output", "Clear output", "secondary-k", ClearOutput),
    command!("new_tab", "New tab", "secondary-t", NewTab),
    command!("close_tab", "Close tab", "secondary-w", CloseTab),
    command!("next_tab", "Next tab", "ctrl-tab", NextTab),
    command!(
        "previous_tab",
        "Previous tab",
        "ctrl-shift-tab",
        PreviousTab
    ),
    command!("select_tab_1", "Go to tab 1", "secondary-1", SelectTab1),
    command!("select_tab_2", "Go to tab 2", "secondary-2", SelectTab2),
    command!("select_tab_3", "Go to tab 3", "secondary-3", SelectTab3),
    command!("select_tab_4", "Go to tab 4", "secondary-4", SelectTab4),
    command!("select_tab_5", "Go to tab 5", "secondary-5", SelectTab5),
    command!("select_tab_6", "Go to tab 6", "secondary-6", SelectTab6),
    command!("select_tab_7", "Go to tab 7", "secondary-7", SelectTab7),
    command!("select_tab_8", "Go to tab 8", "secondary-8", SelectTab8),
    command!("select_tab_9", "Go to last tab", "secondary-9", SelectTab9),
    command!(
        "open_project",
        "Open project folder",
        "secondary-o",
        OpenProject
    ),
    command!(
        "show_projects",
        "Recent projects",
        "secondary-shift-o",
        ShowProjects
    ),
    command!(
        "focus_results",
        "Focus results",
        "secondary-j",
        FocusResults
    ),
    command!(
        "toggle_sidebar",
        "Toggle sidebar",
        "secondary-b",
        ToggleSidebar
    ),
    command!("show_history", "History", "secondary-shift-h", ShowHistory),
    command!(
        "show_snippets",
        "Snippets",
        "secondary-shift-s",
        ShowSnippets
    ),
    command!(
        "save_snippet",
        "Save as snippet",
        "secondary-s",
        SaveSnippet
    ),
    command!(
        "show_connections",
        "Connections",
        "secondary-shift-c",
        ShowConnections
    ),
    command!("show_settings", "Settings", "secondary-,", ShowSettings),
    command!(
        "show_completions",
        "Show completions",
        "ctrl-space",
        ShowCompletions
    ),
    command!(
        "command_palette",
        "Command palette",
        "secondary-shift-p",
        CommandPalette
    ),
    command!("show_shortcuts", "Keyboard shortcuts", "", ShowShortcuts),
    command!("theme_system", "Theme: follow the system", "", ThemeSystem),
    command!("theme_light", "Theme: light", "", ThemeLight),
    command!("theme_dark", "Theme: dark", "", ThemeDark),
    command!("about", "About tinker-rs", "", About),
];

pub fn command(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name == name)
}

/// The keystroke for each command after applying `overrides` (an empty value unbinds), plus
/// problems with entries that were ignored.
pub fn merge(
    overrides: &BTreeMap<String, String>,
    mac: bool,
) -> (Vec<(&'static Command, Option<String>)>, Vec<String>) {
    let mut problems = Vec::new();
    for name in overrides.keys() {
        if command(name).is_none() {
            problems.push(format!("unknown shortcut command `{name}`"));
        }
    }
    let merged = COMMANDS
        .iter()
        .map(|command| {
            let key = match overrides.get(command.name).map(|k| k.trim()) {
                Some("") => None,
                Some(key) => match platform_key(key, mac) {
                    Some(key) => Some(key),
                    None => {
                        problems.push(format!("invalid shortcut `{key}` for `{}`", command.name));
                        platform_key(command.key, mac)
                    }
                },
                None => platform_key(command.key, mac),
            };
            (command, key)
        })
        .collect();
    (merged, problems)
}

/// Replaces `secondary` with `cmd`/`ctrl`; `None` if the result doesn't parse.
pub fn platform_key(key: &str, mac: bool) -> Option<String> {
    let modifier = if mac { "cmd" } else { "ctrl" };
    let key = key
        .split(' ')
        .map(|stroke| {
            stroke
                .split('-')
                .map(|part| if part == "secondary" { modifier } else { part })
                .collect::<Vec<_>>()
                .join("-")
        })
        .collect::<Vec<_>>()
        .join(" ");
    let os = if mac {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    };
    let valid = !key.is_empty()
        && key
            .split(' ')
            .all(|s| Keystroke::parse_with_os(s, os).is_ok());
    valid.then_some(key)
}

/// Human-readable form of a gpui keystroke (`cmd-shift-p` -> `⌘⇧P`, `ctrl-k` -> `Ctrl+K`).
pub fn display(key: &str, mac: bool) -> String {
    let mut out = Vec::new();
    for part in key.split('-') {
        let symbol = match (part, mac) {
            ("cmd", true) => "⌘".to_owned(),
            ("ctrl", true) => "⌃".to_owned(),
            ("shift", true) => "⇧".to_owned(),
            ("alt", true) => "⌥".to_owned(),
            ("cmd", false) => "Super".to_owned(),
            ("ctrl", false) => "Ctrl".to_owned(),
            ("shift", false) => "Shift".to_owned(),
            ("alt", false) => "Alt".to_owned(),
            ("tab", _) => "Tab".to_owned(),
            ("space", _) => "Space".to_owned(),
            (other, _) => other.to_uppercase(),
        };
        out.push(symbol);
    }
    out.join(if mac { "" } else { "+" })
}

/// The shortcut shown for `name`, given the current settings.
pub fn label_for(name: &str, overrides: &BTreeMap<String, String>) -> Option<String> {
    let mac = cfg!(target_os = "macos");
    let (merged, _) = merge(overrides, mac);
    merged
        .into_iter()
        .find(|(c, _)| c.name == name)
        .and_then(|(_, key)| key)
        .map(|key| display(&key, mac))
}

pub fn bind(cx: &mut App, overrides: &BTreeMap<String, String>) {
    let (merged, problems) = merge(overrides, cfg!(target_os = "macos"));
    for problem in problems {
        eprintln!("tinker-rs: {problem}");
    }
    let context = KeyBindingContextPredicate::parse(crate::views::workspace::KEY_CONTEXT)
        .ok()
        .map(Rc::new);
    let bindings: Vec<KeyBinding> = merged
        .into_iter()
        .filter_map(|(command, key)| {
            let key = key?;
            KeyBinding::load(&key, (command.action)(), context.clone(), false, None, cx).ok()
        })
        .collect();
    cx.bind_keys(bindings);
    bind_results(cx);
}

/// Keys that work while the results pane (not one of its inputs) has focus.
fn bind_results(cx: &mut App) {
    let predicate = format!("{} && !Input", crate::views::tab::RESULTS_CONTEXT);
    let context = KeyBindingContextPredicate::parse(&predicate)
        .ok()
        .map(Rc::new);
    let keys: [(&str, Box<dyn Action>); 9] = [
        ("up", Box::new(ResultsUp)),
        ("down", Box::new(ResultsDown)),
        ("left", Box::new(ResultsLeft)),
        ("right", Box::new(ResultsRight)),
        ("[", Box::new(PreviousCard)),
        ("]", Box::new(NextCard)),
        ("/", Box::new(FocusFilter)),
        ("escape", Box::new(ResultsEscape)),
        ("secondary-c", Box::new(CopyRow)),
    ];
    let mac = cfg!(target_os = "macos");
    let bindings: Vec<KeyBinding> = keys
        .into_iter()
        .filter_map(|(key, action)| {
            let key = platform_key(key, mac)?;
            KeyBinding::load(&key, action, context.clone(), false, None, cx).ok()
        })
        .collect();
    cx.bind_keys(bindings);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overrides(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn key_of<'a>(merged: &'a [(&Command, Option<String>)], name: &str) -> Option<&'a str> {
        merged
            .iter()
            .find(|(c, _)| c.name == name)
            .and_then(|(_, k)| k.as_deref())
    }

    #[test]
    fn defaults_follow_the_platform() {
        let (mac, problems) = merge(&BTreeMap::new(), true);
        assert!(problems.is_empty());
        assert_eq!(key_of(&mac, "run"), Some("cmd-r"));
        assert_eq!(key_of(&mac, "next_tab"), Some("ctrl-tab"));
        let (other, _) = merge(&BTreeMap::new(), false);
        assert_eq!(key_of(&other, "show_settings"), Some("ctrl-,"));
    }

    #[test]
    fn overrides_replace_and_unbind() {
        let (merged, problems) = merge(
            &overrides(&[("run", "secondary-enter"), ("close_tab", "")]),
            true,
        );
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(key_of(&merged, "run"), Some("cmd-enter"));
        assert_eq!(key_of(&merged, "close_tab"), None);
    }

    #[test]
    fn bad_entries_are_reported_and_ignored() {
        let (merged, problems) = merge(
            &overrides(&[
                ("nope", "cmd-x"),
                ("run", "cmd-a-b"),
                ("command_palette", "x"),
            ]),
            true,
        );
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert_eq!(key_of(&merged, "run"), Some("cmd-r"));
    }

    #[test]
    fn default_settings_shortcuts_are_known() {
        let settings = tinker_core::storage::Settings::default();
        let (_, problems) = merge(&settings.shortcuts, true);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn displays_keys() {
        assert_eq!(display("cmd-shift-p", true), "⌘⇧P");
        assert_eq!(display("ctrl-,", false), "Ctrl+,");
        assert_eq!(display("ctrl-tab", true), "⌃Tab");
        assert_eq!(display("ctrl-space", false), "Ctrl+Space");
    }

    #[test]
    fn command_names_are_unique() {
        let mut names: Vec<_> = COMMANDS.iter().map(|c| c.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), COMMANDS.len());
    }
}
