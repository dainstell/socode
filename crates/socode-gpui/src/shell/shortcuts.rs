//! Workspace fallback for orphaned GPUI focus and embedded AppKit previews.
//! Normal focused inputs keep the keymap's context ordering. Resolve from the
//! live keymap, including user overrides, rather than maintaining another list
//! of physical shortcuts.
use super::*;
use gpui::{Action, KeyContext, Keystroke, WeakEntity};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
mod macos;

#[derive(Default)]
struct Forwarding {
    native: Cell<bool>,
    handled: Cell<bool>,
    /// The native view is composing text with an input method.
    composing: Cell<bool>,
    chord_deadline: Cell<Option<Instant>>,
}
pub(super) struct Shortcuts {
    _keys: Subscription,
    #[cfg(target_os = "macos")]
    _native: Option<macos::NativeKeys>,
}

fn workspace_action(action: &dyn Action) -> bool {
    let name = action.name();
    (name.starts_with("workspace::")
        && !matches!(
            name,
            "workspace::FocusNext" | "workspace::FocusPrevious" | "workspace::DismissMenu"
        ))
        || name == "application::Quit"
}

/// A browser page's own shortcuts (⌘L, ⌘R, ⌘F, page zoom), which also reach
/// it while Chromium has the keyboard.
fn browser_action(action: &dyn Action) -> bool {
    action.name().starts_with("browser::")
}

/// Whether a key-down that a native view (a Chromium page, a web preview, a
/// video) has the keyboard for stays with it instead of running an app
/// shortcut. The app's ⌘ and ⌃
/// shortcuts win, except the editing and text-navigation keys a text field
/// needs, and anything typed while an input method is composing.
fn native_keeps(stroke: &Keystroke, composing: bool) -> bool {
    if composing {
        return true;
    }
    let m = &stroke.modifiers;
    let key = stroke.key.as_str();
    // ⌘C/V/X/A/Z and ⇧⌘Z.
    if m.platform && !m.control && !m.alt {
        let editing = matches!(key, "c" | "v" | "x" | "a" | "z");
        if editing && (!m.shift || key == "z") {
            return true;
        }
    }
    // Caret moves and deletes, with ⇧ to select: ⌘ for line and document
    // ends, ⌥ for words and paragraphs.
    let caret = matches!(
        key,
        "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown"
    ) || matches!(key, "backspace" | "delete");
    if caret && !m.control && !(m.platform && m.alt) {
        return true;
    }
    // Cocoa's Emacs keys in text fields: ⌃A/E line ends, ⌃B/F/N/P moves,
    // ⌃D/H/K deletes, ⌃Y yank, ⌃T transpose, ⌃O open line.
    m.control
        && !m.platform
        && !m.alt
        && matches!(
            key,
            "a" | "e" | "b" | "f" | "n" | "p" | "d" | "h" | "k" | "y" | "t" | "o"
        )
}

/// The app shortcuts that still run while a page's docked DevTools have the
/// keyboard: closing the tab, the DevTools themselves (⌥⌘I), switching tabs
/// and quitting. Every other key is DevTools': ⌘F searches the panel, ⌘P
/// opens a file, ⇧⌘P runs a command, ⌘K clears the console, ⌘[ / ⌘]
/// switch panels and ⌘R reloads the page, as in Chrome.
fn devtools_lets_app(action: &dyn Action) -> bool {
    matches!(
        action.name(),
        "workspace::CloseTab"
            | "workspace::ToggleBrowserDevTools"
            | "browser::InspectElements"
            | "browser::JavaScriptConsole"
            | "workspace::ActivateTab"
            | "workspace::NextTab"
            | "workspace::PreviousTab"
            | "workspace::CycleNextTab"
            | "workspace::CyclePreviousTab"
            | "workspace::BrowseCloseTab"
            | "workspace::BrowseActivateTab"
            | "workspace::BrowseNextTab"
            | "workspace::BrowsePreviousTab"
            | "workspace::SwitchMode"
            | "workspace::BrowseNextUser"
            | "workspace::BrowsePreviousUser"
            | "application::Quit"
    )
}

/// What has the keyboard, for [`candidates`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum Keys {
    Workspace,
    /// A browser page, whose bindings outrank the workspace's (page zoom
    /// over interface zoom).
    Page,
    /// A page's docked DevTools: only [`devtools_lets_app`] shortcuts.
    DevTools,
}

/// Keymap owns precedence, disabled bindings, physical-key matching and chords.
fn candidates(keys: &[Keystroke], focus: Keys, browser_mode: bool, cx: &App) -> Vec<KeyBinding> {
    // Browser mode's keys (⌘T, ⌘W, ⌘[ …) take over while it is on screen.
    let workspace = if browser_mode {
        "Workspace BrowserMode"
    } else {
        "Workspace"
    };
    let mut contexts = vec![KeyContext::parse(workspace).expect("static workspace key context")];
    // DevTools are inside their page: its DevTools keys (⌥⌘C, ⌥⌘J, F12)
    // reach them too.
    if matches!(focus, Keys::Page | Keys::DevTools) {
        contexts.push(KeyContext::parse(BROWSER_CONTEXT).expect("static browser key context"));
    }
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let (complete, _) = keymap.bindings_for_input(keys, &contexts);
    complete
        .into_iter()
        .chain(keymap.possible_next_bindings_for_input(keys, &contexts))
        .filter(|binding| {
            let action = binding.action();
            match focus {
                Keys::Workspace => workspace_action(action),
                Keys::Page => workspace_action(action) || browser_action(action),
                Keys::DevTools => devtools_lets_app(action),
            }
        })
        .collect()
}

/// What the focused context stack says has the keyboard.
fn keys_in(stack: &[KeyContext]) -> Keys {
    if stack.iter().any(|c| c.contains(DEVTOOLS_CONTEXT)) {
        Keys::DevTools
    } else if stack.iter().any(|c| c.contains(BROWSER_CONTEXT)) {
        Keys::Page
    } else {
        Keys::Workspace
    }
}

const BROWSER_CONTEXT: &str = crate::browser::KEY_CONTEXT;
const DEVTOOLS_CONTEXT: &str = crate::browser::DEVTOOLS_KEY_CONTEXT;

pub(super) fn install(owner: WeakEntity<Shell>, window: &Window, cx: &mut App) -> Shortcuts {
    let window_id = window.window_handle().window_id();
    let forwarding = Rc::new(Forwarding::default());
    #[cfg(target_os = "macos")]
    let native = macos::NativeKeys::new(window, forwarding.clone());
    let pending = RefCell::new(Vec::<Keystroke>::new());
    let keys = cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle().window_id() != window_id {
            return;
        }
        let Some(owner) = owner.upgrade() else {
            return;
        };
        let root = owner.read(cx).focus.clone();
        let native = forwarding.native.get();
        let now = Instant::now();
        if forwarding
            .chord_deadline
            .get()
            .is_some_and(|until| now >= until)
        {
            pending.borrow_mut().clear();
            forwarding.chord_deadline.set(None);
        }
        if !native && root.contains_focused(window, cx) && pending.borrow().is_empty() {
            return;
        }
        // Modifier release observations are not strokes in a shortcut chord.
        if matches!(
            event.keystroke.key.as_str(),
            "control" | "platform" | "alt" | "shift" | "function"
        ) {
            return;
        }
        if native
            && pending.borrow().is_empty()
            && native_keeps(&event.keystroke, forwarding.composing.get())
        {
            // The monitor re-delivers the original event to the native view.
            cx.stop_propagation();
            return;
        }
        // GPUI focus follows a browser page, or its docked DevTools, that
        // takes the keyboard, so its context is in the focused stack while
        // Chromium has the keys.
        let stack = window.context_stack();
        let focus = keys_in(&stack);
        let browser_mode = owner.read(cx).browser_mode()
            || stack
                .iter()
                .any(|c| c.contains(super::modes::BROWSER_MODE_CONTEXT));
        let mut sequence = pending.borrow_mut();
        sequence.push(event.keystroke.clone());
        let mut matches = candidates(&sequence, focus, browser_mode, cx);
        if matches.is_empty() && sequence.len() > 1 {
            sequence.clear();
            sequence.push(event.keystroke.clone());
            matches = candidates(&sequence, focus, browser_mode, cx);
        }
        let action = matches
            .iter()
            .find(|binding| binding.match_keystrokes(sequence.as_slice()) == Some(false))
            .map(|binding| binding.action().boxed_clone());
        let partial = action.is_none() && !matches.is_empty();
        if !partial {
            sequence.clear();
        }
        drop(sequence);
        forwarding
            .chord_deadline
            .set(partial.then(|| now + Duration::from_secs(1)));
        if let Some(action) = action {
            if browser_action(action.as_ref()) {
                // From the focused page, which handles it.
                if let Some(focused) = window.focused(cx) {
                    focused.dispatch_action(action.as_ref(), window, cx);
                }
                forwarding.handled.set(true);
                cx.stop_propagation();
                return;
            }
            if !native && !root.contains_focused(window, cx) {
                // Repair lost GPUI focus without disturbing an embedded native
                // view's selection or its first-responder ownership.
                owner.update(cx, |shell, cx| shell.focus_workspace(window, cx));
            }
            owner.update(cx, |shell, _| shell.native_shortcut = native);
            root.dispatch_action(action.as_ref(), window, cx);
            owner.update(cx, |shell, _| shell.native_shortcut = false);
            forwarding.handled.set(true);
            cx.stop_propagation();
        } else if partial {
            forwarding.handled.set(true);
            cx.stop_propagation();
        } else if native {
            // The monitor re-delivers the original event to AppKit. Prevent
            // the stale GPUI input from processing Copy, typing, IME, etc.
            cx.stop_propagation();
        }
    });
    Shortcuts {
        _keys: keys,
        #[cfg(target_os = "macos")]
        _native: native,
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Focusable, Keystroke, TestAppContext};

    #[test]
    fn a_native_view_keeps_editing_and_caret_keys_and_ime_input() {
        let keeps = |stroke: &str| super::native_keeps(&Keystroke::parse(stroke).unwrap(), false);
        for stroke in [
            "cmd-c",
            "cmd-v",
            "cmd-x",
            "cmd-a",
            "cmd-z",
            "cmd-shift-z",
            "cmd-left",
            "cmd-right",
            "cmd-shift-left",
            "cmd-shift-right",
            "cmd-up",
            "cmd-down",
            "cmd-shift-up",
            "cmd-shift-down",
            "cmd-backspace",
            "cmd-delete",
            "alt-left",
            "alt-shift-right",
            "alt-up",
            "alt-backspace",
            "shift-left",
            "home",
            "pagedown",
            "ctrl-a",
            "ctrl-e",
            "ctrl-k",
            "ctrl-shift-e",
        ] {
            assert!(keeps(stroke), "{stroke} should stay with the page");
        }
        for stroke in [
            "cmd-shift-c",
            "cmd-shift-a",
            "cmd-alt-c",
            "cmd-l",
            "cmd-r",
            "cmd-shift-r",
            "cmd-f",
            "cmd-=",
            "cmd--",
            "cmd-0",
            "cmd-w",
            "cmd-t",
            "cmd-1",
            "cmd-[",
            "cmd-alt-left",
            "ctrl-left",
            "ctrl-tab",
            "ctrl-c",
            "cmd-ctrl-a",
        ] {
            assert!(!keeps(stroke), "{stroke} should run the app's shortcut");
        }
        // Nothing is taken while an input method composes.
        assert!(super::native_keeps(
            &Keystroke::parse("cmd-w").unwrap(),
            true
        ));
    }

    #[gpui::test]
    fn a_browser_page_outranks_the_workspace_while_chromium_has_the_keys(cx: &mut TestAppContext) {
        cx.update(|cx| {
            super::super::bind_keys(cx);
            let first = |stroke: &str, browser: bool| {
                let keys = [Keystroke::parse(stroke).unwrap()];
                let focus = if browser {
                    super::Keys::Page
                } else {
                    super::Keys::Workspace
                };
                super::candidates(&keys, focus, false, cx)
                    .first()
                    .map(|b| b.action().name())
            };
            let m = if cfg!(target_os = "macos") {
                "cmd"
            } else {
                "ctrl"
            };
            assert_eq!(first(&format!("{m}-="), false), Some("workspace::ZoomIn"));
            assert_eq!(first(&format!("{m}-="), true), Some("browser::ZoomIn"));
            assert_eq!(first(&format!("{m}-0"), true), Some("browser::ResetZoom"));
            assert_eq!(
                first(&format!("{m}-shift-r"), false),
                Some("workspace::ReplaceInFiles")
            );
            assert_eq!(
                first(&format!("{m}-shift-r"), true),
                Some("browser::ReloadIgnoringCache")
            );
            assert_eq!(first(&format!("{m}-r"), true), Some("browser::Reload"));
            assert_eq!(
                first(&format!("{m}-l"), true),
                Some("browser::FocusAddress")
            );
            assert_eq!(first(&format!("{m}-f"), true), Some("browser::Find"));
            // ⌘P prints the page; the command palette stays on ⇧⌘P there.
            assert_eq!(first(&format!("{m}-p"), true), Some("browser::Print"));
            assert_eq!(
                first(&format!("{m}-p"), false),
                Some("workspace::OpenCommandPalette")
            );
            assert_eq!(
                first(&format!("{m}-shift-p"), true),
                Some("workspace::OpenCommandPalette")
            );
            assert_eq!(first(&format!("{m}-r"), false), None);
            // Workspace shortcuts keep working from a page.
            assert_eq!(first(&format!("{m}-w"), true), Some("workspace::CloseTab"));
            assert_eq!(first(&format!("{m}-["), true), Some("workspace::VisitBack"));
            // DevTools and View Source, over the workspace's Git Update.
            assert_eq!(first("f12", true), Some("workspace::ToggleBrowserDevTools"));
            assert_eq!(
                first(&format!("{m}-alt-c"), true),
                Some("browser::InspectElements")
            );
            assert_eq!(
                first(&format!("{m}-alt-u"), true),
                Some("browser::ViewSource")
            );
        });
    }

    #[gpui::test]
    fn docked_devtools_keep_their_shortcuts_but_a_few_of_the_apps(cx: &mut TestAppContext) {
        cx.update(|cx| {
            super::super::bind_keys(cx);
            let first = |stroke: &str| {
                let keys = [Keystroke::parse(stroke).unwrap()];
                super::candidates(&keys, super::Keys::DevTools, false, cx)
                    .first()
                    .map(|b| b.action().name())
            };
            let m = if cfg!(target_os = "macos") {
                "cmd"
            } else {
                "ctrl"
            };
            // DevTools' own: search, open file, command menu, clear console,
            // panel switching, reload, zoom; and nothing of the page's.
            for key in [
                "f", "p", "shift-p", "k", "[", "]", "r", "shift-r", "l", "=", "-", "0", "b", "t",
                "shift-f", "d", "j",
            ] {
                assert_eq!(first(&format!("{m}-{key}")), None, "{m}-{key}");
            }
            assert_eq!(first(&format!("{m}-w")), Some("workspace::CloseTab"));
            assert_eq!(
                first(&format!("{m}-alt-i")),
                Some("workspace::ToggleBrowserDevTools")
            );
            assert_eq!(first(&format!("{m}-1")), Some("workspace::ActivateTab"));
            assert_eq!(first(&format!("{m}-shift-]")), Some("workspace::NextTab"));
            // The DevTools commands reach them; View Source does not.
            assert_eq!(first("f12"), Some("workspace::ToggleBrowserDevTools"));
            assert_eq!(
                first(&format!("{m}-alt-c")),
                Some("browser::InspectElements")
            );
            assert_eq!(
                first(&format!("{m}-alt-j")),
                Some("browser::JavaScriptConsole")
            );
            assert_eq!(first(&format!("{m}-alt-u")), None);
        });
    }

    #[test]
    fn the_focused_context_stack_tells_page_devtools_and_workspace_apart() {
        use gpui::KeyContext;
        let stack = |names: &[&str]| -> Vec<KeyContext> {
            names
                .iter()
                .map(|n| KeyContext::parse(n).unwrap())
                .collect()
        };
        assert_eq!(
            super::keys_in(&stack(&["Workspace"])),
            super::Keys::Workspace
        );
        assert_eq!(
            super::keys_in(&stack(&["Workspace", "BrowserPage"])),
            super::Keys::Page
        );
        assert_eq!(
            super::keys_in(&stack(&["Workspace", "BrowserPage", "BrowserDevTools"])),
            super::Keys::DevTools
        );
    }

    #[gpui::test]
    fn lost_focus_shortcuts_follow_live_remaps_and_disabled_bindings(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::input::bind(cx);
            super::super::bind_keys(cx);
            cx.set_reduce_motion(true);
        });
        let (window, _, _) = super::super::tests::window(cx);
        cx.refresh().unwrap();
        // In Classic, Toggle Sidebar shows and hides the project rail.
        let orphan = window
            .update(cx, |shell, window, cx| {
                shell.workspace.project_rail_open = true;
                let orphan = cx.focus_handle();
                window.focus(&orphan, cx);
                orphan
            })
            .unwrap();
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.simulate_keystrokes(window.into(), &format!("{modifier}-b"));
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert!(!shell.workspace.project_rail_open)
            })
            .unwrap();
        for (binding, stroke, expected) in [
            (None, format!("{modifier}-b"), false),
            (
                Some(format!("{modifier}-alt-b")),
                format!("{modifier}-b"),
                false,
            ),
            (
                Some(format!("{modifier}-alt-b")),
                format!("{modifier}-alt-b"),
                true,
            ),
            (
                Some(format!("{modifier}-alt-y {modifier}-alt-b")),
                format!("{modifier}-alt-y {modifier}-alt-b"),
                false,
            ),
        ] {
            window
                .update(cx, |shell, window, cx| {
                    shell
                        .workspace
                        .preferences
                        .keybindings
                        .insert("App: Toggle Sidebar".into(), binding);
                    crate::settings::apply_keybindings(&shell.workspace.preferences, cx);
                    window.focus(&orphan, cx);
                })
                .unwrap();
            cx.simulate_keystrokes(window.into(), &stroke);
            cx.run_until_parked();
            window
                .update(cx, |shell, _, _| {
                    assert_eq!(shell.workspace.project_rail_open, expected)
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn cmd_shift_r_opens_replace_modal_with_project_or_editor_file_scope(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::input::bind(cx);
            crate::file_editor::bind(cx);
            super::super::bind_keys(cx);
            cx.set_reduce_motion(true);
        });
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let target = root.join("target.rs");
        let sibling = root.join("other.rs");
        std::fs::write(&target, "let needle = 1;\n").unwrap();
        std::fs::write(&sibling, "let needle = 2;\n").unwrap();
        let cwd = root.to_string_lossy().into_owned();
        let target_path = target.to_string_lossy().into_owned();

        let (window, _, id) = super::super::tests::window(cx);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |shell, w, cx| {
                shell
                    .git
                    .update(cx, |git, cx| git.set_project(cwd.clone(), cx));
                shell.open(id, w, cx);
                shell.focus_workspace(w, cx);
            })
            .unwrap();
        visual.run_until_parked();

        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        // From the workspace, Cmd+Shift+R opens Replace in Files with In Project scope.
        visual.simulate_keystrokes(&format!("{modifier}-shift-r"));
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                let open = shell
                    .replace_in_files
                    .as_ref()
                    .expect("replace modal should open");
                let dialog = open.view.read(cx);
                assert_eq!(dialog.scope(), crate::replace_in_files::Scope::Project);
                assert_eq!(dialog.target_file(), None);
            })
            .unwrap();
        assert!(visual.debug_bounds("replace-in-files-modal").is_some());

        // Escape closes it.
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(shell.replace_in_files.is_none());
            })
            .unwrap();

        // From a focused file editor, Cmd+Shift+R opens with This File scope for that file.
        window
            .update(visual, |shell, w, cx| {
                shell.open_review(
                    crate::review::ReviewTab::File {
                        cwd: cwd.clone(),
                        path: target_path.clone(),
                    },
                    w,
                    cx,
                );
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |shell, w, cx| {
                let pane_id = shell.workspace.active.unwrap();
                let editor = shell.reviews[&pane_id]
                    .read(cx)
                    .active_editor()
                    .expect("file editor open");
                let input_focus = editor.read(cx).input.focus_handle(cx);
                w.focus(&input_focus, cx);
            })
            .unwrap();
        visual.run_until_parked();

        if cfg!(target_os = "macos") {
            visual.simulate_keystrokes("cmd-shift-r");
        } else {
            visual.dispatch_action(super::super::ReplaceInFiles);
        }
        visual.run_until_parked();

        let dialog = window
            .update(visual, |shell, _, cx| {
                let open = shell
                    .replace_in_files
                    .as_ref()
                    .expect("replace modal should open from file editor");
                let view = open.view.clone();
                view.update(cx, |d, cx| {
                    assert_eq!(d.scope(), crate::replace_in_files::Scope::File);
                    assert_eq!(d.target_file(), Some(target_path.as_str()));
                    d.set_query("needle".into(), cx);
                });
                view
            })
            .unwrap();

        for _ in 0..300 {
            visual
                .executor()
                .advance_clock(std::time::Duration::from_millis(100));
            visual.run_until_parked();
            if visual.update(|_, cx| {
                let d = dialog.read(cx);
                !d.is_loading() && !d.result_paths().is_empty()
            }) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        visual.update(|_, cx| {
            assert_eq!(
                dialog.read(cx).result_paths(),
                vec![target_path.clone()],
                "This File scope searches only the focused editor's file"
            );
        });

        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(shell.replace_in_files.is_none());
            })
            .unwrap();
    }
}
