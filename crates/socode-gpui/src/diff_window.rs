//! A standalone OS window showing one changed file's side-by-side diff against
//! HEAD, opened from the Commit panel or the Commit dialog.
use crate::{
    change_tree::basename,
    commit_dialog::load_head_diff,
    diff_view::DiffView,
    file_editor::OpenPath,
    right_panel::{stroke, tabular},
    shell::{MinimizeWindow, Shell, ZoomWindow},
    theme::{self, background_base, content, icon_button_enabled},
    window_state::WindowState,
};
use gpui::{
    AnyWindowHandle, App, Bounds, Context, DisplayId, FocusHandle, Focusable, KeyBinding, Pixels,
    SharedString, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowHandle,
    WindowOptions, actions, div, point, prelude::*, px, size,
};
use std::{path::PathBuf, sync::Mutex};

/// The size and mode of the diff window whose bounds changed last in this app run.
static REMEMBERED_WINDOW: Mutex<Option<WindowState>> = Mutex::new(None);

const KEY_CONTEXT: &str = "DiffWindow";
const MIN_WIDTH: f32 = 640.;
const MIN_HEIGHT: f32 = 420.;
const SCREEN_FRACTION: f32 = 0.8;

actions!(diff_window, [Close]);

pub(crate) fn bind(cx: &mut App) {
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.bind_keys([
        KeyBinding::new(&format!("{modifier}-w"), Close, Some(KEY_CONTEXT)),
        KeyBinding::new("escape", Close, Some(KEY_CONTEXT)),
    ]);
}

pub(crate) fn window_title(relative: &str) -> String {
    format!("{} — Diff", basename(relative))
}

/// Centered at 80% of the display `window` sits on (or the primary display).
fn window_bounds(window: &Window, cx: &App) -> (Option<DisplayId>, Bounds<Pixels>) {
    let display = window.display(cx).or_else(|| cx.primary_display());
    match display {
        Some(display) => {
            let area = display.visible_bounds();
            let width = (area.size.width * SCREEN_FRACTION)
                .max(px(MIN_WIDTH))
                .min(area.size.width);
            let height = (area.size.height * SCREEN_FRACTION)
                .max(px(MIN_HEIGHT))
                .min(area.size.height);
            let origin = point(
                area.origin.x + (area.size.width - width) / 2.,
                area.origin.y + (area.size.height - height) / 2.,
            );
            (Some(display.id()), Bounds::new(origin, size(width, height)))
        }
        None => (None, Bounds::centered(None, size(px(1180.), px(800.)), cx)),
    }
}

fn resolved_window_bounds(window: &Window, cx: &App) -> (Option<DisplayId>, WindowBounds) {
    let remembered = *REMEMBERED_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(state) = remembered {
        return state.bounds_on_display(
            window.display(cx),
            size(px(MIN_WIDTH), px(MIN_HEIGHT)),
            cx,
        );
    }
    let (display_id, bounds) = window_bounds(window, cx);
    (display_id, WindowBounds::Windowed(bounds))
}

fn window_options(relative: &str, window: &Window, cx: &App) -> WindowOptions {
    let (display_id, bounds) = resolved_window_bounds(window, cx);
    let title = window_title(relative);
    let window_background = theme::window_backdrop(!theme::is_light());
    WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
        display_id,
        app_id: Some("dev.socode.desktop".into()),
        window_background,
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn record_window_bounds(bounds: WindowBounds) {
    let mut guard = REMEMBERED_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_mut() {
        Some(state) => {
            state.update(bounds);
        }
        None => {
            *guard = WindowState::from_bounds(bounds);
        }
    }
}

fn save_window_bounds(window: &Window) {
    let bounds = window.inner_window_bounds();
    // X11 can report Windowed bounds while tracking fullscreen separately.
    let bounds = if window.is_fullscreen() {
        WindowBounds::Fullscreen(bounds.get_bounds())
    } else {
        bounds
    };
    record_window_bounds(bounds);
}

/// Opens a new OS window showing `files[index]`'s diff against HEAD in `cwd`,
/// with controls to step through all `files`.
/// Deferred so callers inside entity updates or menus release their leases first.
pub(crate) fn open(cwd: String, files: Vec<String>, index: usize, window: &Window, cx: &mut App) {
    let Some(relative) = files.get(index).cloned() else {
        return;
    };
    let origin = window.window_handle();
    let options = window_options(&relative, window, cx);
    cx.defer(move |cx| {
        let _ = open_window(cwd, files, index, Some(origin), options, cx);
    });
}

fn open_window(
    cwd: String,
    files: Vec<String>,
    index: usize,
    origin: Option<AnyWindowHandle>,
    options: WindowOptions,
    cx: &mut App,
) -> gpui::Result<WindowHandle<DiffWindow>> {
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| DiffWindow::new(cwd, files, index, origin, window, cx))
    })
}

pub(crate) struct DiffWindow {
    cwd: String,
    files: Vec<String>,
    current: usize,
    diff_view: gpui::Entity<DiffView>,
    origin: Option<AnyWindowHandle>,
    focus: FocusHandle,
    _diff_task: Task<()>,
    _bounds_observation: Subscription,
}

impl Focusable for DiffWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiffWindow {
    fn new(
        cwd: String,
        files: Vec<String>,
        index: usize,
        origin: Option<AnyWindowHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let current = index.min(files.len().saturating_sub(1));
        let relative = files[current].clone();
        let diff_view = cx.new(DiffView::new);
        diff_view.update(cx, |view, cx| {
            view.allow_split = true;
            view.source_root = Some(cwd.clone());
            view.set_split(true, cx);
        });
        window.set_window_title(&window_title(&relative));
        let id: SharedString = format!("diff-window-{relative}").into();
        let diff_task = load_head_diff(diff_view.clone(), PathBuf::from(&cwd), id, relative, cx);
        window.focus(&diff_view.focus_handle(cx), cx);
        window.activate_window();
        let bounds_observation = cx.observe_window_bounds(window, |_, window, _| {
            save_window_bounds(window);
        });
        Self {
            cwd,
            files,
            current,
            diff_view,
            origin,
            focus: cx.focus_handle(),
            _diff_task: diff_task,
            _bounds_observation: bounds_observation,
        }
    }

    pub(crate) fn can_previous(&self) -> bool {
        self.current > 0
    }

    pub(crate) fn can_next(&self) -> bool {
        self.current + 1 < self.files.len()
    }

    pub(crate) fn counter(&self) -> String {
        format!("{}/{} files", self.current + 1, self.files.len())
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.current.checked_add_signed(delta) else {
            return;
        };
        if next >= self.files.len() || next == self.current {
            return;
        }
        self.current = next;
        let relative = self.files[self.current].clone();
        window.set_window_title(&window_title(&relative));
        let id: SharedString = format!("diff-window-{relative}").into();
        self._diff_task = load_head_diff(
            self.diff_view.clone(),
            PathBuf::from(&self.cwd),
            id,
            relative,
            cx,
        );
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn diff_view(&self) -> &gpui::Entity<DiffView> {
        &self.diff_view
    }

    fn open_path(&mut self, event: &OpenPath, _: &mut Window, cx: &mut Context<Self>) {
        let windows = cx.windows();
        let shell = self
            .origin
            .and_then(|handle| handle.downcast::<Shell>())
            .filter(|handle| windows.contains(&(*handle).into()))
            .or_else(|| {
                windows
                    .iter()
                    .copied()
                    .find_map(|handle| handle.downcast::<Shell>())
            });
        let path = event.0.clone();
        if let Some(shell) = shell {
            cx.defer(move |cx| {
                let _ = shell.update(cx, |shell, window, cx| {
                    window.activate_window();
                    shell.open_path(path, window, cx);
                });
            });
        } else if let Some(origin) = self.origin.filter(|handle| windows.contains(handle)) {
            cx.defer(move |cx| {
                let _ = origin.update(cx, |_, window, cx| {
                    window.activate_window();
                    window.dispatch_action(Box::new(OpenPath(path)), cx);
                });
            });
        }
    }

    fn quit(cx: &mut App) {
        let shell = cx
            .windows()
            .into_iter()
            .find_map(|handle| handle.downcast::<Shell>());
        if let Some(shell) = shell {
            cx.defer(move |cx| {
                let _ = shell.update(cx, |shell, window, cx| shell.request_quit(window, cx));
            });
        } else {
            crate::quit(cx);
        }
    }
}

impl Render for DiffWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can_prev = self.can_previous();
        let can_next = self.can_next();
        let header = div()
            .id("diff-window-header")
            .h(px(34.))
            .px_2()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(stroke())
            .child(
                icon_button_enabled(
                    "diff-window-prev",
                    "Previous File",
                    "arrow-left-2",
                    can_prev,
                )
                .debug_selector(|| "diff-window-prev".into())
                .when(!can_prev, |d| d.cursor_default())
                .when(can_prev, |d| {
                    d.on_click(cx.listener(|this, _, window, cx| this.step(-1, window, cx)))
                }),
            )
            .child(
                div()
                    .id("diff-window-counter")
                    .debug_selector(|| "diff-window-counter".into())
                    .px_1()
                    .text_size(px(12.))
                    .text_color(content(0.7))
                    .font_features(tabular())
                    .child(self.counter()),
            )
            .child(
                icon_button_enabled("diff-window-next", "Next File", "arrow-right-2", can_next)
                    .debug_selector(|| "diff-window-next".into())
                    .when(!can_next, |d| d.cursor_default())
                    .when(can_next, |d| {
                        d.on_click(cx.listener(|this, _, window, cx| this.step(1, window, cx)))
                    }),
            );
        div()
            .id("diff-window")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Close, window, _| window.remove_window()))
            .on_action(cx.listener(Self::open_path))
            .on_action(|_: &MinimizeWindow, window, _| window.minimize_window())
            .on_action(|_: &ZoomWindow, window, _| window.zoom_window())
            .on_action(cx.listener(|_, _: &crate::Quit, _, cx| Self::quit(cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(background_base())
            .text_color(content(1.))
            .font_family(crate::fonts::UI)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(self.diff_view.clone()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{EmptyView, VisualTestContext};
    use std::{cell::RefCell, rc::Rc};

    fn settle(cx: &mut gpui::TestAppContext) {
        for _ in 0..5 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(300));
            cx.run_until_parked();
        }
    }

    #[test]
    fn window_title_uses_file_basename_and_em_dash() {
        assert_eq!(
            window_title("crates/socode-core/src/store/backup.rs"),
            "backup.rs — Diff"
        );
        assert_eq!(window_title("a.txt"), "a.txt — Diff");
    }

    #[gpui::test]
    fn escape_and_close_shortcut_close_the_diff_window_without_affecting_main_window(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(bind);
        let dir = crate::commit_form::tests::repo();
        let cwd = dir.path().to_string_lossy().to_string();
        let main = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| cx.new(|_| EmptyView))
                .unwrap()
        });
        main.update(cx, |_, window, cx| {
            open(cwd.clone(), vec!["a.txt".into()], 0, window, cx);
            open(cwd.clone(), vec!["b.txt".into()], 0, window, cx);
        })
        .unwrap();
        settle(cx);

        let diff_windows: Vec<WindowHandle<DiffWindow>> = cx.update(|cx| {
            cx.windows()
                .into_iter()
                .filter_map(|w| w.downcast::<DiffWindow>())
                .collect()
        });
        assert_eq!(diff_windows.len(), 2);

        // Escape closes the first diff window only.
        {
            let visual = &mut VisualTestContext::from_window(diff_windows[0].into(), cx);
            visual.simulate_keystrokes("escape");
            visual.run_until_parked();
        }
        let remaining = cx.update(|cx| cx.windows());
        assert!(remaining.contains(&main.into()));
        assert!(!remaining.contains(&diff_windows[0].into()));
        assert!(remaining.contains(&diff_windows[1].into()));

        // Cmd+W (Ctrl+W off macOS) closes the second diff window only.
        {
            let close_key = if cfg!(target_os = "macos") {
                "cmd-w"
            } else {
                "ctrl-w"
            };
            let visual = &mut VisualTestContext::from_window(diff_windows[1].into(), cx);
            visual.simulate_keystrokes(close_key);
            visual.run_until_parked();
        }
        let remaining = cx.update(|cx| cx.windows());
        assert_eq!(remaining, vec![main.into()]);
    }

    #[gpui::test]
    fn jump_to_source_forwards_open_path_to_the_origin_window(cx: &mut gpui::TestAppContext) {
        struct Receiver {
            focus: FocusHandle,
            opened: Rc<RefCell<Vec<String>>>,
        }
        impl Render for Receiver {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .id("origin")
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, event: &OpenPath, _, _| {
                        this.opened.borrow_mut().push(event.0.clone());
                    }))
            }
        }

        let dir = crate::commit_form::tests::repo();
        let cwd = dir.path().to_string_lossy().to_string();
        let opened: Rc<RefCell<Vec<String>>> = Default::default();
        let captured = opened.clone();
        let origin = cx.update(|cx| {
            cx.open_window(Default::default(), move |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    Receiver {
                        focus,
                        opened: captured,
                    }
                })
            })
            .unwrap()
        });
        origin
            .update(cx, |_, window, cx| {
                open(cwd.clone(), vec!["a.txt".into()], 0, window, cx);
            })
            .unwrap();
        settle(cx);

        let diff_window = cx
            .update(|cx| {
                cx.windows()
                    .into_iter()
                    .find_map(|w| w.downcast::<DiffWindow>())
            })
            .expect("diff window opened");
        let target = diff_window
            .update(cx, |view, _, cx| {
                view.diff_view()
                    .read(cx)
                    .source_target(0)
                    .expect("source target")
            })
            .unwrap();
        diff_window
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(OpenPath(target.clone())), cx);
            })
            .unwrap();
        settle(cx);

        assert_eq!(*opened.borrow(), vec![target]);
    }

    #[gpui::test]
    fn stepping_through_commit_files_updates_diff_counter_title_and_keeps_view_mode(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::{
            commit_form::{CommitForm, Row, Surface},
            git_status::ProjectGit,
        };
        use gpui::MouseButton;

        cx.update(crate::input::bind);
        cx.update(bind);
        let dir = crate::commit_form::tests::repo();
        let cwd = dir.path().to_string_lossy().to_string();
        let form_window = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let git = cx.new(|cx| ProjectGit::new(cwd.clone(), cx));
                cx.new(|cx| CommitForm::new(git, window, cx))
            })
            .unwrap()
        });
        settle(cx);

        // Open the diff window on the second file ("b.txt") of [a.txt, b.txt, loose.txt].
        form_window
            .update(cx, |form, window, cx| {
                let file_ix = form
                    .files
                    .iter()
                    .position(|f| f.relative == "b.txt")
                    .unwrap();
                let row = form
                    .rows
                    .iter()
                    .position(|r| {
                        matches!(
                            r,
                            Row::Tree(crate::change_tree::TreeRow::File { ix, .. }) if *ix == file_ix
                        )
                    })
                    .unwrap();
                form.run_menu_action("diff", Surface::Panel, row, window, cx);
            })
            .unwrap();
        settle(cx);

        let diff_window = cx
            .update(|cx| {
                cx.windows()
                    .into_iter()
                    .find_map(|w| w.downcast::<DiffWindow>())
            })
            .expect("diff window opened");

        // Starts at 2/3 files (b.txt), both buttons enabled, split mode on.
        diff_window
            .update(cx, |win, _, cx| {
                assert_eq!(win.counter(), "2/3 files");
                assert!(win.can_previous());
                assert!(win.can_next());
                let view = win.diff_view().read(cx);
                assert!(view.is_split());
                assert_eq!(view.files().len(), 1);
                assert_eq!(view.files()[0].path, "b.txt");
            })
            .unwrap();

        // Switch to unified mode so we verify view mode survives navigation.
        diff_window
            .update(cx, |win, _, cx| {
                win.diff_view()
                    .update(cx, |view, cx| view.set_split(false, cx));
            })
            .unwrap();

        let click = |visual: &mut VisualTestContext, selector: &'static str| {
            let at = visual
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing button {selector}"))
                .center();
            visual.simulate_mouse_down(at, MouseButton::Left, Default::default());
            visual.simulate_mouse_up(at, MouseButton::Left, Default::default());
            for _ in 0..5 {
                visual
                    .executor()
                    .advance_clock(std::time::Duration::from_millis(300));
                visual.run_until_parked();
            }
            visual.refresh().unwrap();
        };

        let visual = &mut VisualTestContext::from_window(diff_window.into(), cx);
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert_eq!(visual.window_title().as_deref(), Some("b.txt — Diff"));

        // Next -> 3/3 files (loose.txt), title updated, Next disabled, unified mode preserved.
        click(visual, "diff-window-next");
        assert_eq!(visual.window_title().as_deref(), Some("loose.txt — Diff"));
        diff_window
            .update(visual, |win, _, cx| {
                assert_eq!(win.counter(), "3/3 files");
                assert!(win.can_previous());
                assert!(!win.can_next());
                let view = win.diff_view().read(cx);
                assert!(!view.is_split(), "unified mode must survive Next");
                assert_eq!(view.files().len(), 1);
                assert_eq!(view.files()[0].path, "loose.txt");
            })
            .unwrap();

        // Clicking Next again at the end does not wrap around.
        click(visual, "diff-window-next");
        diff_window
            .update(visual, |win, _, cx| {
                assert_eq!(win.counter(), "3/3 files");
                assert_eq!(win.diff_view().read(cx).files()[0].path, "loose.txt");
            })
            .unwrap();

        // Previous twice -> b.txt then a.txt (1/3 files), Previous disabled.
        click(visual, "diff-window-prev");
        assert_eq!(visual.window_title().as_deref(), Some("b.txt — Diff"));
        diff_window
            .update(visual, |win, _, cx| {
                assert_eq!(win.counter(), "2/3 files");
                assert_eq!(win.diff_view().read(cx).files()[0].path, "b.txt");
            })
            .unwrap();

        click(visual, "diff-window-prev");
        assert_eq!(visual.window_title().as_deref(), Some("a.txt — Diff"));
        diff_window
            .update(visual, |win, _, cx| {
                assert_eq!(win.counter(), "1/3 files");
                assert!(!win.can_previous());
                assert!(win.can_next());
                let view = win.diff_view().read(cx);
                assert!(!view.is_split(), "unified mode must survive Previous");
                assert_eq!(view.files().len(), 1);
                assert_eq!(view.files()[0].path, "a.txt");
            })
            .unwrap();

        // Clicking Previous again at the start does not wrap around.
        click(visual, "diff-window-prev");
        diff_window
            .update(visual, |win, _, cx| {
                assert_eq!(win.counter(), "1/3 files");
                assert_eq!(win.diff_view().read(cx).files()[0].path, "a.txt");
            })
            .unwrap();
    }

    #[gpui::test]
    fn slow_load_for_previous_file_does_not_overwrite_current_file(cx: &mut gpui::TestAppContext) {
        use gpui::MouseButton;

        let dir = crate::commit_form::tests::repo();
        let cwd = dir.path().to_string_lossy().to_string();
        let origin = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| cx.new(|_| EmptyView))
                .unwrap()
        });
        origin
            .update(cx, |_, window, cx| {
                open(
                    cwd.clone(),
                    vec!["a.txt".into(), "b.txt".into()],
                    0,
                    window,
                    cx,
                );
            })
            .unwrap();
        settle(cx);

        let diff_window = cx
            .update(|cx| {
                cx.windows()
                    .into_iter()
                    .find_map(|w| w.downcast::<DiffWindow>())
            })
            .expect("diff window opened");

        // Simulate an in-flight slow load for the file about to be left behind.
        diff_window
            .update(cx, |win, _, cx| {
                let diff_view = win.diff_view.clone();
                let stale = crate::commit_dialog::load_head_diff_file(
                    std::path::Path::new(&cwd),
                    "diff-window-a.txt".into(),
                    "a.txt",
                );
                win._diff_task = cx.spawn(async move |_, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(5))
                        .await;
                    diff_view.update(cx, |view, cx| {
                        view.set_files(vec![stale], cx);
                    });
                });
            })
            .unwrap();

        let visual = &mut VisualTestContext::from_window(diff_window.into(), cx);
        visual.run_until_parked();
        visual.refresh().unwrap();

        // Step to b.txt; its load finishes well before the 5-second stale timer.
        let at = visual
            .debug_bounds("diff-window-next")
            .expect("next button")
            .center();
        visual.simulate_mouse_down(at, MouseButton::Left, Default::default());
        visual.simulate_mouse_up(at, MouseButton::Left, Default::default());
        for _ in 0..5 {
            visual
                .executor()
                .advance_clock(std::time::Duration::from_millis(300));
            visual.run_until_parked();
        }
        diff_window
            .update(visual, |win, _, cx| {
                assert_eq!(win.diff_view().read(cx).files()[0].path, "b.txt");
            })
            .unwrap();

        // Advance well past the stale load's timer: b.txt must still be shown.
        visual
            .executor()
            .advance_clock(std::time::Duration::from_secs(10));
        visual.run_until_parked();
        diff_window
            .update(visual, |win, _, cx| {
                let view = win.diff_view().read(cx);
                assert_eq!(view.files().len(), 1);
                assert_eq!(view.files()[0].path, "b.txt");
            })
            .unwrap();
    }

    static SIZE_TESTS: Mutex<()> = Mutex::new(());

    struct ResetRemembered;
    impl ResetRemembered {
        fn lock() -> (std::sync::MutexGuard<'static, ()>, Self) {
            let guard = SIZE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
            *REMEMBERED_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = None;
            (guard, Self)
        }
    }
    impl Drop for ResetRemembered {
        fn drop(&mut self) {
            *REMEMBERED_WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    #[gpui::test]
    fn diff_window_remembers_last_resized_size_and_mode_and_defaults_to_eighty_percent(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_serial, _reset) = ResetRemembered::lock();
        let dir = crate::commit_form::tests::repo();
        let cwd = dir.path().to_string_lossy().to_string();
        let origin = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| cx.new(|_| EmptyView))
                .unwrap()
        });

        // With nothing remembered, window_options uses the default 80% centered bounds.
        let (default_display, default_bounds) = origin
            .update(cx, |_, window, cx| {
                let expected = window_bounds(window, cx);
                let options = window_options("a.txt", window, cx);
                assert_eq!(options.display_id, expected.0);
                assert_eq!(
                    options.window_bounds,
                    Some(WindowBounds::Windowed(expected.1))
                );
                expected
            })
            .unwrap();

        // Open first diff window and resize it.
        origin
            .update(cx, |_, window, cx| {
                open(cwd.clone(), vec!["a.txt".into()], 0, window, cx);
            })
            .unwrap();
        settle(cx);

        let first = cx
            .update(|cx| {
                cx.windows()
                    .into_iter()
                    .find_map(|w| w.downcast::<DiffWindow>())
            })
            .expect("first diff window");

        let resized = size(px(910.), px(630.));
        {
            let visual = &mut VisualTestContext::from_window(first.into(), cx);
            visual.simulate_resize(resized);
            visual.run_until_parked();
        }

        // WindowOptions for a new diff window now carry the remembered size, centered on origin display.
        origin
            .update(cx, |_, window, cx| {
                let options = window_options("b.txt", window, cx);
                assert_eq!(options.display_id, default_display);
                match options.window_bounds {
                    Some(WindowBounds::Windowed(bounds)) => {
                        assert_eq!(bounds.size, resized);
                        assert_ne!(bounds.size, default_bounds.size);
                    }
                    other => panic!("expected remembered windowed bounds, got {other:?}"),
                }
            })
            .unwrap();

        // Opening a second diff window actually opens with the remembered size.
        origin
            .update(cx, |_, window, cx| {
                open(cwd.clone(), vec!["b.txt".into()], 0, window, cx);
            })
            .unwrap();
        settle(cx);

        let second = cx
            .update(|cx| {
                cx.windows()
                    .into_iter()
                    .filter_map(|w| w.downcast::<DiffWindow>())
                    .find(|w| *w != first)
            })
            .expect("second diff window");
        second
            .update(cx, |_, window, _| {
                assert_eq!(window.inner_window_bounds().get_bounds().size, resized);
                assert!(!window.is_fullscreen());
            })
            .unwrap();

        // Make the second diff window full screen and trigger a bounds update.
        second
            .update(cx, |_, window, _| {
                window.toggle_fullscreen();
            })
            .unwrap();
        {
            let visual = &mut VisualTestContext::from_window(second.into(), cx);
            visual.simulate_resize(resized);
            visual.run_until_parked();
        }
        settle(cx);

        // Next diff window opens in full screen while preserving the remembered windowed restore size.
        origin
            .update(cx, |_, window, cx| {
                let options = window_options("loose.txt", window, cx);
                match options.window_bounds {
                    Some(WindowBounds::Fullscreen(bounds)) => {
                        assert_eq!(bounds.size, resized);
                    }
                    other => panic!("expected remembered fullscreen bounds, got {other:?}"),
                }
                open(cwd.clone(), vec!["loose.txt".into()], 0, window, cx);
            })
            .unwrap();
        settle(cx);

        let third = cx
            .update(|cx| {
                cx.windows()
                    .into_iter()
                    .filter_map(|w| w.downcast::<DiffWindow>())
                    .find(|w| *w != first && *w != second)
            })
            .expect("third diff window");
        third
            .update(cx, |_, window, _| {
                assert!(window.is_fullscreen());
                assert_eq!(window.inner_window_bounds().get_bounds().size, resized);
            })
            .unwrap();

        // Maximized mode is also carried in WindowOptions (TestWindow::zoom is unimplemented on TestPlatform).
        record_window_bounds(WindowBounds::Maximized(default_bounds));
        origin
            .update(cx, |_, window, cx| {
                let options = window_options("a.txt", window, cx);
                match options.window_bounds {
                    Some(WindowBounds::Maximized(bounds)) => {
                        assert_eq!(bounds.size, resized);
                    }
                    other => panic!("expected remembered maximized bounds, got {other:?}"),
                }
            })
            .unwrap();
    }
}
