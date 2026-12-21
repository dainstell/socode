//! Rebuild overrides from the original native keymap, preserving each action's
//! focus predicate. Resetting restores defaults without accumulating bindings.
use super::Preferences;
use gpui::{App, Global, KeyBinding};
use std::collections::{HashMap, HashSet};
struct Defaults {
    bindings: Vec<KeyBinding>,
    applied: HashMap<String, Option<String>>,
    /// The plugin shortcuts the current keymap was built with.
    applied_plugins: Vec<crate::plugins::Binding>,
}
impl Global for Defaults {}

fn capture_defaults(cx: &mut App) {
    if !cx.has_global::<Defaults>() {
        let bindings = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(Defaults {
            bindings,
            applied: HashMap::new(),
            applied_plugins: Vec::new(),
        });
    }
}

pub(crate) fn apply(prefs: &Preferences, cx: &mut App) {
    apply_overrides(&prefs.keybindings, cx);
}

/// Rebuilds with the overrides last applied, after plugins changed.
pub(crate) fn reapply(cx: &mut App) {
    // Before the shell's first `apply`, the defaults are not captured yet
    // and the shell's own apply will pick plugin bindings up.
    if let Some(defaults) = cx.try_global::<Defaults>() {
        let overrides = defaults.applied.clone();
        apply_overrides(&overrides, cx);
    }
}

/// The built-in action behind a keymap name (`App: Command Palette`), for
/// plugin aliases and shortcuts.
pub(crate) fn builtin_action(name: &str, cx: &mut App) -> Option<Box<dyn gpui::Action>> {
    capture_defaults(cx);
    if let Some(action) = cx
        .global::<Defaults>()
        .bindings
        .iter()
        .find(|b| command(b) == Some(name))
        .map(|b| b.action().boxed_clone())
    {
        return Some(action);
    }
    if name == "View: Reload" {
        return Some(Box::new(crate::shell::Reload));
    }
    None
}

fn apply_overrides(overrides: &HashMap<String, Option<String>>, cx: &mut App) {
    capture_defaults(cx);
    let plugin_bindings = cx
        .try_global::<crate::plugins::Plugins>()
        .map(|p| p.bindings())
        .unwrap_or_default();
    let defaults = cx.global::<Defaults>();
    if defaults.applied == *overrides
        && defaults.applied_plugins == plugin_bindings
        && !crate::plugin_views::surfaces::keys::changed(cx)
    {
        return;
    }
    let baseline = defaults.bindings.clone();
    let prefs_keybindings = overrides;
    let mut bindings = Vec::new();
    let mut rebound = HashSet::new();
    for binding in baseline.iter().cloned() {
        let Some(command) = command(&binding) else {
            bindings.push(binding);
            continue;
        };
        let Some(override_) = prefs_keybindings.get(command) else {
            bindings.push(binding);
            continue;
        };
        if let Some(shortcut) = override_
            && rebound.insert((command, binding.action().name()))
            && let Ok(custom) = KeyBinding::load(
                shortcut,
                binding.action().boxed_clone(),
                binding.predicate(),
                false,
                binding.action_input(),
                &gpui::DummyKeyboardMapper,
            )
        {
            bindings.push(custom);
        }
    }
    // Commands without a default shortcut (such as View: Reload) can still be
    // bound by a user override.
    let workspace_predicate = baseline
        .iter()
        .find(|b| command(b) == Some("App: Replace in Files"))
        .and_then(|b| b.predicate());
    if let Some(Some(shortcut)) = prefs_keybindings.get("View: Reload")
        && rebound.insert(("View: Reload", "workspace::Reload"))
        && let Ok(custom) = KeyBinding::load(
            shortcut,
            Box::new(crate::shell::Reload),
            workspace_predicate.clone(),
            false,
            None,
            &gpui::DummyKeyboardMapper,
        )
    {
        bindings.push(custom);
    }
    // Plugin shortcuts come last and only on keys nothing else uses, so
    // they never take a key from the app or from the user's overrides.
    let mut taken: HashSet<String> = bindings.iter().map(keys_of).collect();
    for plugin_binding in &plugin_bindings {
        let Some(builtin) = baseline
            .iter()
            .find(|b| command(b) == Some(plugin_binding.action.as_str()))
        else {
            log::warn!(
                "plugins: {} binds {} to unknown action \"{}\"",
                plugin_binding.plugin,
                plugin_binding.key,
                plugin_binding.action
            );
            continue;
        };
        let Ok(binding) = KeyBinding::load(
            &plugin_binding.key,
            builtin.action().boxed_clone(),
            builtin.predicate(),
            false,
            builtin.action_input(),
            &gpui::DummyKeyboardMapper,
        ) else {
            log::warn!(
                "plugins: {} has an unreadable shortcut \"{}\"",
                plugin_binding.plugin,
                plugin_binding.key
            );
            continue;
        };
        if !taken.insert(keys_of(&binding)) {
            log::warn!(
                "plugins: {} shortcut {} is already in use; skipped",
                plugin_binding.plugin,
                plugin_binding.key
            );
            continue;
        }
        bindings.push(binding);
    }
    // Plugin commands bound in their views' own key contexts.
    bindings.extend(crate::plugin_views::surfaces::keys::bindings(cx));
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    let defaults = cx.global_mut::<Defaults>();
    defaults.applied = overrides.clone();
    defaults.applied_plugins = plugin_bindings;
}

/// The keystrokes of a binding as one comparable string.
fn keys_of(binding: &KeyBinding) -> String {
    binding
        .keystrokes()
        .iter()
        .map(|k| k.unparse())
        .collect::<Vec<_>>()
        .join(" ")
}
fn command(binding: &KeyBinding) -> Option<&'static str> {
    let keys = binding.keystrokes().first()?.unparse();
    Some(match binding.action().name() {
        "workspace::OpenCommandPalette" if keys.ends_with("-p") && !keys.contains("shift") => {
            "App: Command Palette"
        }
        "workspace::OpenSettings" => "App: Settings",
        "workspace::SearchEverywhere" => "App: Search",
        "workspace::FindInFiles" => "App: Find in Files",
        "workspace::ReplaceInFiles" => "App: Replace in Files",
        "workspace::OpenProject" => "App: Open Project",
        "workspace::ToggleSidebar" => "App: Toggle Sidebar",
        "workspace::ToggleRightPanel" => "App: Toggle Session Sidebar",
        "workspace::SwitchModel" => "App: Switch Model",
        "workspace::NewCodex" if keys.ends_with("-t") => "Tab: New",
        "workspace::NewBrowser" => "Tab: New Browser",
        "workspace::NewMobileEmulator" => "Tab: New Mobile Emulator",
        "workspace::CloseOtherTabs" => "Tab: Close Others",
        "workspace::CloseAllTabs" => "Tab: Close All",
        "workspace::ReopenClosedTab" => "Tab: Reopen Closed",
        "workspace::CycleNextTab" => "Tab: Cycle Next",
        "workspace::CyclePreviousTab" => "Tab: Cycle Previous",
        "workspace::NextTab" => "Tab: Next",
        "workspace::PreviousTab" => "Tab: Previous",
        "workspace::VisitBack" => "Tab: Back",
        "workspace::VisitForward" => "Tab: Forward",
        "workspace::CloseTab" => "Pane: Close",
        "workspace::ArchiveSession" => "Session: Archive",
        "workspace::PreviousSession" => "Session: Previous",
        "workspace::NextSession" => "Session: Next",
        "workspace::PreviousSessionInTab" => "Session: Previous in Current Tab",
        "workspace::NextSessionInTab" => "Session: Next in Current Tab",
        "workspace::PreviousProject" => "Project: Previous",
        "workspace::NextProject" => "Project: Next",
        "workspace::MoveProjectBack" => "Project: Move Back",
        "workspace::MoveProjectForward" => "Project: Move Forward",
        "workspace::SplitRight" => "Pane: Split Right",
        "workspace::SplitDown" => "Pane: Split Down",
        "workspace::FocusPaneLeft" => "Pane: Focus Left",
        "workspace::FocusPaneRight" => "Pane: Focus Right",
        "workspace::FocusPaneUp" => "Pane: Focus Up",
        "workspace::FocusPaneDown" => "Pane: Focus Down",
        "workspace::NewTerminal" => "Terminal: New",
        "workspace::SplitTerminal" => "Terminal: Split Right",
        "workspace::ToggleTerminal" => "Terminal: Toggle Dock",
        // One shortcut finds in a file and in a conversation.
        "file_editor::Find" | "transcript::Find" => "Editor: Find",
        "file_editor::NavigateBack" => "Editor: Back",
        "file_editor::NavigateForward" => "Editor: Forward",
        "file_editor::Replace" => "Editor: Replace",
        "commit_form::ShowDiff" => "Git: Show Diff",
        "workspace::ZoomIn" | "image_lightbox::ZoomIn" | "browser::ZoomIn" => "View: Zoom In",
        "workspace::ZoomOut" | "image_lightbox::ZoomOut" | "browser::ZoomOut" => "View: Zoom Out",
        "workspace::ResetZoom" | "image_lightbox::ResetZoom" | "browser::ResetZoom" => {
            "View: Reset Zoom"
        }
        "workspace::Reload" => "View: Reload",
        _ => return None,
    })
}
