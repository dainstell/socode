use super::*;
use gpui::{EntityInputHandler, TestAppContext};

#[gpui::test]
fn replace_is_one_undo_and_autosave_formats_with_original_encoding(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join(format!(
        "monocode-editor-parity-{}.json",
        std::process::id()
    ));
    let original = "\u{feff}{\"word\":\"hello\",\"other\":\"hello\"}\r\n";
    std::fs::write(&path, original).unwrap();
    cx.update(|cx| cx.set_global(crate::settings::Preferences::default()));
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| {
            let git = cx
                .new(|cx| ProjectGit::new(std::env::temp_dir().to_string_lossy().into_owned(), cx));
            cx.new(|cx| FileEditor::new(path.to_string_lossy().into_owned(), git, cx))
        })
        .unwrap()
    });
    cx.run_until_parked();
    window
        .update(cx, |e, w, cx| {
            e.open_search(w, cx);
            e.search.update(cx, |i, cx| i.set_text("hello".into(), cx));
            e.replacement
                .update(cx, |i, cx| i.set_text("world".into(), cx));
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |e, _, cx| {
            assert_eq!(e.matches.len(), 2);
            e.replace_matches(true, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    window
        .update(cx, |e, w, cx| {
            assert!(e.dirty);
            e.dismiss_search(w, cx);
            w.dispatch_action(Box::new(input::Undo), cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |e, w, cx| {
            assert!(!e.dirty);
            e.open_search(w, cx);
            e.find_matches(true, cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |e, _, cx| {
            assert_eq!(e.matches.len(), 2);
            e.replace_matches(true, cx);
        })
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| cx.update_global::<crate::settings::Preferences, _>(|p, _| p.autosave = true));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(999));
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "\u{feff}{ \"word\": \"world\", \"other\": \"world\" }\r\n"
    );
    window
        .update(cx, |e, _, _| assert!(!e.dirty && !e.saving))
        .unwrap();
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn autosave_refuses_external_edits_even_before_the_file_poll(cx: &mut TestAppContext) {
    let path = std::env::temp_dir().join(format!(
        "monocode-autosave-conflict-{}.txt",
        std::process::id()
    ));
    std::fs::write(&path, "original\n").unwrap();
    cx.update(|cx| {
        cx.set_global(crate::settings::Preferences {
            autosave: true,
            ..Default::default()
        })
    });
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| {
            let git = cx
                .new(|cx| ProjectGit::new(std::env::temp_dir().to_string_lossy().into_owned(), cx));
            cx.new(|cx| FileEditor::new(path.to_string_lossy().into_owned(), git, cx))
        })
        .unwrap()
    });
    cx.run_until_parked();
    window
        .update(cx, |e, w, cx| {
            e.input
                .update(cx, |i, cx| i.replace_text_in_range(None, "draft ", w, cx))
        })
        .unwrap();
    cx.run_until_parked();
    std::fs::write(&path, "external\n").unwrap();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    window
        .update(cx, |e, _, _| {
            assert!(e.dirty);
            assert!(e.error.as_ref().unwrap().contains("changed on disk"));
        })
        .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "external\n");
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn saving_a_clean_file_still_applies_the_format_on_save_preference(cx: &mut TestAppContext) {
    let path =
        std::env::temp_dir().join(format!("monocode-clean-format-{}.json", std::process::id()));
    std::fs::write(&path, "{\"value\":1}").unwrap();
    cx.update(|cx| cx.set_global(crate::settings::Preferences::default()));
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| {
            let git = cx
                .new(|cx| ProjectGit::new(std::env::temp_dir().to_string_lossy().into_owned(), cx));
            cx.new(|cx| FileEditor::new(path.to_string_lossy().into_owned(), git, cx))
        })
        .unwrap()
    });
    cx.run_until_parked();
    window
        .update(cx, |e, _, cx| {
            assert!(!e.dirty);
            e.save(cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{ \"value\": 1 }\n"
    );
    std::fs::remove_file(path).unwrap();
}

#[gpui::test]
fn web_pages_open_in_the_browser_saved_first(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(dir.path())
        .unwrap()
        .join("my page.html");
    std::fs::write(&path, "<p>old</p>\n").unwrap();
    cx.update(|cx| cx.set_global(crate::settings::Preferences::default()));
    let (editor, cx) = cx.add_window_view(|_, cx| {
        let git = cx.new(|cx| ProjectGit::new(dir.path().to_string_lossy().into_owned(), cx));
        FileEditor::new(path.to_string_lossy().into_owned(), git, cx)
    });
    cx.run_until_parked();
    let url = url::Url::from_file_path(&path).unwrap().to_string();
    let queued = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| crate::shell::browser_links::queued(cx))
    };
    let click = |cx: &mut gpui::VisualTestContext| {
        let bounds = cx
            .debug_bounds("file-open-in-browser")
            .expect("an HTML file has Open in Browser");
        cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    };
    click(cx);
    assert_eq!(queued(cx), vec![url.clone()]);
    cx.update(|_, cx| {
        cx.default_global::<crate::shell::browser_links::LinkQueue>()
            .0
            .clear()
    });

    // Unsaved changes are saved before the page opens.
    editor.update(cx, |e, cx| {
        e.input
            .update(cx, |i, cx| i.replace_bytes(0..0, "<h1>new</h1>", 0, cx));
    });
    cx.run_until_parked();
    assert!(editor.read_with(cx, |e, _| e.dirty));
    click(cx);
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("<h1>new</h1>")
    );
    assert_eq!(queued(cx), vec![url]);

    // Other files have no such button.
    let other = path.with_file_name("main.rs");
    std::fs::write(&other, "fn main() {}\n").unwrap();
    let (_, cx) = cx.add_window_view(|_, cx| {
        let git = cx.new(|cx| ProjectGit::new(dir.path().to_string_lossy().into_owned(), cx));
        FileEditor::new(other.to_string_lossy().into_owned(), git, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("file-open-in-browser").is_none());
}

#[gpui::test]
fn a_long_path_never_runs_under_the_header_controls(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path())
        .unwrap()
        .join("application/utils/config_scripts/one_time_sql_scripts");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("update_brand_protection_flow_type_option_texts.html");
    std::fs::write(&path, "<p>page</p>\n").unwrap();
    cx.update(|cx| cx.set_global(crate::settings::Preferences::default()));
    let (_, cx) = cx.add_window_view(|_, cx| {
        let git = cx.new(|cx| ProjectGit::new(dir.path().to_string_lossy().into_owned(), cx));
        FileEditor::new(path.to_string_lossy().into_owned(), git, cx)
    });
    for width in [900., 600., 420., 300.] {
        cx.simulate_resize(gpui::size(px(width), px(600.)));
        cx.run_until_parked();
        let path = cx.debug_bounds("file-breadcrumbs-path").unwrap();
        let control = cx.debug_bounds("file-open-in-browser").unwrap();
        assert!(
            path.right() <= control.left(),
            "at {width}px the path ends at {:?}, past the control at {:?}",
            path.right(),
            control.left()
        );
    }
}

struct DiffFixture {
    _dir: tempfile::TempDir,
    git: Entity<ProjectGit>,
    window: gpui::WindowHandle<FileEditor>,
}

fn run_git(dir: &std::path::Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn lines_file(count: usize) -> Vec<String> {
    (1..=count)
        .map(|n| format!("const item_{n} = {n};\n"))
        .collect()
}

fn open_diff_fixture(
    cx: &mut TestAppContext,
    name: &str,
    committed: Option<&str>,
    current: &str,
    show_diff: bool,
    deferred: bool,
    arm_jump: bool,
) -> DiffFixture {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    run_git(&root, &["init"]);
    let path = root.join(name);
    if let Some(base) = committed {
        std::fs::write(&path, base).unwrap();
        run_git(&root, &["add", "."]);
        run_git(&root, &["commit", "-m", "base"]);
    }
    std::fs::write(&path, current).unwrap();
    let path_str = path.to_string_lossy().into_owned();
    let root_str = root.to_string_lossy().into_owned();
    let mut git_entity = None;
    let window = cx.update(|cx| {
        cx.set_global(crate::settings::Preferences::default());
        input::bind(cx);
        bind(cx);
        cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                    gpui::point(px(0.), px(0.)),
                    gpui::size(px(520.), px(300.)),
                ))),
                ..Default::default()
            },
            |_, cx| {
                let git = cx.new(|cx| ProjectGit::new(root_str, cx));
                git_entity = Some(git.clone());
                cx.new(|cx| {
                    let mut editor = if deferred {
                        FileEditor::new_deferred(path_str.clone(), git, cx)
                    } else {
                        FileEditor::new(path_str.clone(), git, cx)
                    };
                    editor.show_diff = show_diff;
                    if arm_jump {
                        editor.jump_to_first_change(cx);
                    }
                    editor
                })
            },
        )
        .unwrap()
    });
    DiffFixture {
        _dir: dir,
        git: git_entity.unwrap(),
        window,
    }
}

fn settle_diff(visual: &mut gpui::VisualTestContext) {
    visual.run_until_parked();
    visual.executor().advance_clock(Duration::from_millis(200));
    visual.run_until_parked();
    visual.refresh().unwrap();
}

#[gpui::test]
fn opening_diff_lands_on_first_change_with_context_and_next_steps_to_second(
    cx: &mut TestAppContext,
) {
    let base = lines_file(320);
    let mut current = base.clone();
    current[199] = "const item_200 = 2000;\nconst item_200_extra = 2001;\n".into();
    current[289] = "const item_290 = 2900;\n".into();
    let fixture = open_diff_fixture(
        cx,
        "long.js",
        Some(&base.concat()),
        &current.concat(),
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(fixture.window.into(), cx);
    fixture
        .window
        .update(visual, |e, _, cx| e.set_visible(true, cx))
        .unwrap();
    settle_diff(visual);

    let first_scroll = fixture
        .window
        .update(visual, |e, _, cx| {
            assert!(!crate::code_editor::hub(cx).read(cx).history().can_back());
            let input = e.input.read(cx);
            let changes = &input.editor_analysis().changes;
            assert_eq!(changes.len(), 2);
            assert_eq!(e.change_index, 0);
            assert_eq!(input.caret(), changes[0].from);
            assert!(e.pending_change_jump.is_none());
            assert!(!e.dirty);
            let scroll = input.scroll_top();
            let viewport = input.viewport_height();
            let first_top = input.row_top(199);
            let second_line_bottom = input.row_top(201);
            // One deleted row (20px) sits above row 199, plus about four unchanged lines (80px).
            assert!(scroll > 0., "view scrolled from top: {scroll}");
            assert!(
                first_top - scroll >= 80. && first_top - scroll <= 120.,
                "context above first change: first_top={first_top}, scroll={scroll}"
            );
            assert!(
                second_line_bottom <= scroll + viewport,
                "first change fits in view: end={second_line_bottom}, bottom={}",
                scroll + viewport
            );
            e.step_change(false, cx);
            scroll
        })
        .unwrap();
    settle_diff(visual);

    fixture
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            let changes = &input.editor_analysis().changes;
            assert_eq!(e.change_index, 1);
            assert_eq!(input.caret(), changes[1].from);
            let scroll = input.scroll_top();
            let viewport = input.viewport_height();
            let second_top = input.row_top(290);
            assert!(scroll > first_scroll);
            assert!(
                second_top - scroll >= 80. && second_top - scroll <= 120.,
                "context above second change: second_top={second_top}, scroll={scroll}"
            );
            assert!(second_top + 20. <= scroll + viewport);
            e.step_change(true, cx);
        })
        .unwrap();
    settle_diff(visual);

    fixture
        .window
        .update(visual, |e, _, cx| {
            assert_eq!(e.change_index, 0);
            assert_eq!(e.input.read(cx).scroll_top(), first_scroll);
        })
        .unwrap();

    // An untracked file (one change from line 1) and an unchanged file both stay at the top.
    let untracked = open_diff_fixture(
        cx,
        "new.js",
        None,
        &lines_file(320).concat(),
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(untracked.window.into(), cx);
    untracked
        .window
        .update(visual, |e, _, cx| e.set_visible(true, cx))
        .unwrap();
    settle_diff(visual);
    untracked
        .window
        .update(visual, |e, _, cx| {
            assert!(e.pending_change_jump.is_none());
            assert_eq!(e.input.read(cx).scroll_top(), 0.);
            assert_eq!(e.input.read(cx).caret(), 0);
        })
        .unwrap();

    let clean = open_diff_fixture(
        cx,
        "clean.js",
        Some(&base.concat()),
        &base.concat(),
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(clean.window.into(), cx);
    clean
        .window
        .update(visual, |e, _, cx| e.set_visible(true, cx))
        .unwrap();
    settle_diff(visual);
    clean
        .window
        .update(visual, |e, _, cx| {
            assert!(e.pending_change_jump.is_none());
            assert!(e.input.read(cx).editor_analysis().changes.is_empty());
            assert_eq!(e.input.read(cx).scroll_top(), 0.);
        })
        .unwrap();
}

#[gpui::test]
fn diff_placement_handles_pure_deletions_word_wrap_and_last_line_changes(cx: &mut TestAppContext) {
    // 1. Pure deletion deep in the file: deleted rows and caret line are visible with context above.
    let base = lines_file(320);
    let mut deleted = base.clone();
    deleted.drain(209..212);
    let fixture = open_diff_fixture(
        cx,
        "del.js",
        Some(&base.concat()),
        &deleted.concat(),
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(fixture.window.into(), cx);
    fixture
        .window
        .update(visual, |e, _, cx| e.set_visible(true, cx))
        .unwrap();
    settle_diff(visual);
    fixture
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            let changes = &input.editor_analysis().changes;
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].kind, "del");
            assert_eq!(input.caret(), changes[0].from);
            let scroll = input.scroll_top();
            let viewport = input.viewport_height();
            let row_top = input.row_top(209);
            let deleted_top = row_top - 3. * 20.;
            assert!(
                scroll < deleted_top,
                "deleted lines and context above them are visible: scroll={scroll}, deleted_top={deleted_top}"
            );
            assert!(
                deleted_top - scroll >= 60.,
                "context above deleted rows: deleted_top={deleted_top}, scroll={scroll}"
            );
            assert!(
                row_top + 20. <= scroll + viewport,
                "row below deletion is visible: row_top={row_top}, bottom={}",
                scroll + viewport
            );
        })
        .unwrap();

    // 2. Word wrap on with long wrapped lines above the change.
    let mut wrapped_base = lines_file(320);
    for line in &mut wrapped_base[180..205] {
        *line = format!("const long_value = \"{}\";\n", "abcdefghij ".repeat(24));
    }
    let mut wrapped_current = wrapped_base.clone();
    wrapped_current[209] = "const changed_after_wrapped = true;\n".into();
    let fixture = open_diff_fixture(
        cx,
        "wrapped.js",
        Some(&wrapped_base.concat()),
        &wrapped_current.concat(),
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(fixture.window.into(), cx);
    fixture
        .window
        .update(visual, |e, _, cx| e.set_visible(true, cx))
        .unwrap();
    settle_diff(visual);
    fixture
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            assert!(input.word_wrap());
            let scroll = input.scroll_top();
            let viewport = input.viewport_height();
            let row_top = input.row_top(209);
            assert!(
                row_top > 209. * 20. + 400.,
                "wrapped lines pushed row 209 down: {row_top}"
            );
            assert!(
                scroll < row_top && row_top + 20. <= scroll + viewport,
                "wrapped change is in view: row_top={row_top}, scroll={scroll}, viewport={viewport}"
            );
            assert!(
                row_top - scroll >= 60.,
                "context above wrapped change: row_top={row_top}, scroll={scroll}"
            );
        })
        .unwrap();

    // 3. Change on the last line of the file.
    let mut last_current = base.clone();
    last_current[319] = "const item_320 = 9999;\n".into();
    let fixture = open_diff_fixture(
        cx,
        "last.js",
        Some(&base.concat()),
        &last_current.concat(),
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(fixture.window.into(), cx);
    fixture
        .window
        .update(visual, |e, _, cx| e.set_visible(true, cx))
        .unwrap();
    settle_diff(visual);
    fixture
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            let changes = &input.editor_analysis().changes;
            assert_eq!(changes.len(), 1);
            assert_eq!(input.caret(), changes[0].from);
            let scroll = input.scroll_top();
            let viewport = input.viewport_height();
            let row_top = input.row_top(319);
            assert!(scroll > 0. && scroll < row_top);
            assert!(
                row_top + 20. <= scroll + viewport,
                "last line is in view: row_top={row_top}, bottom={}",
                scroll + viewport
            );
        })
        .unwrap();
}

#[gpui::test]
fn first_change_jump_works_whether_git_finishes_before_or_after_load(cx: &mut TestAppContext) {
    let base = lines_file(320);
    let mut current = base.clone();
    current[219] = "const item_220 = 2200;\n".into();
    let base_text = base.concat();
    let current_text = current.concat();

    // Document answers before Git.
    let doc_first = open_diff_fixture(
        cx,
        "doc_first.js",
        Some(&base_text),
        &current_text,
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(doc_first.window.into(), cx);
    settle_diff(visual);
    doc_first
        .window
        .update(visual, |e, _, cx| {
            assert!(e.document.is_some());
            assert!(e.git_original.is_none());
            assert!(e.pending_change_jump.is_some());
            assert_eq!(e.input.read(cx).scroll_top(), 0.);
            e.set_visible(true, cx);
        })
        .unwrap();
    settle_diff(visual);
    doc_first
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            assert!(e.pending_change_jump.is_none());
            assert_eq!(input.caret(), input.editor_analysis().changes[0].from);
            let row_top = input.row_top(219);
            let scroll = input.scroll_top();
            assert!(
                scroll > 0.
                    && scroll < row_top
                    && row_top + 20. <= scroll + input.viewport_height()
            );
        })
        .unwrap();

    // Git answers before the document loads: must not fire on the empty buffer's analysis.
    let git_first = open_diff_fixture(
        cx,
        "git_first.js",
        Some(&base_text),
        &current_text,
        true,
        true,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(git_first.window.into(), cx);
    git_first
        .window
        .update(visual, |e, _, cx| e.refresh_git(cx))
        .unwrap();
    settle_diff(visual);
    git_first
        .window
        .update(visual, |e, _, cx| {
            assert!(e.document.is_none());
            assert!(e.git_original.is_some());
            // Even if an analysis runs against the unloaded empty buffer,
            // it must not fire the jump.
            e.schedule_analysis(cx);
        })
        .unwrap();
    settle_diff(visual);
    git_first
        .window
        .update(visual, |e, _, cx| {
            assert!(e.document.is_none());
            assert!(!e.input.read(cx).editor_analysis().changes.is_empty());
            assert!(
                e.pending_change_jump.is_some(),
                "must stay pending until the document itself loads"
            );
            assert_eq!(e.input.read(cx).scroll_top(), 0.);
            e.load(false, cx);
        })
        .unwrap();
    settle_diff(visual);
    git_first
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            assert!(e.pending_change_jump.is_none());
            assert_eq!(input.caret(), input.editor_analysis().changes[0].from);
            let row_top = input.row_top(219);
            let scroll = input.scroll_top();
            assert!(
                scroll > 0.
                    && scroll < row_top
                    && row_top + 20. <= scroll + input.viewport_height()
            );
        })
        .unwrap();
}

#[gpui::test]
fn plain_file_tabs_stay_at_the_top(cx: &mut TestAppContext) {
    let base = lines_file(320);
    let mut current = base.clone();
    current[219] = "const item_220 = 2200;\n".into();
    let fixture = open_diff_fixture(
        cx,
        "plain.js",
        Some(&base.concat()),
        &current.concat(),
        false,
        false,
        false,
    );
    let visual = &mut gpui::VisualTestContext::from_window(fixture.window.into(), cx);
    fixture
        .window
        .update(visual, |e, _, cx| e.set_visible(true, cx))
        .unwrap();
    settle_diff(visual);
    fixture
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            assert_eq!(input.editor_analysis().changes.len(), 1);
            assert_eq!(input.caret(), 0);
            assert_eq!(input.scroll_top(), 0.);
        })
        .unwrap();
}

#[gpui::test]
fn view_never_jumps_back_after_initial_change_jump(cx: &mut TestAppContext) {
    let base = lines_file(320);
    let mut current = base.clone();
    current[219] = "const item_220 = 2200;\n".into();
    let fixture = open_diff_fixture(
        cx,
        "stay.js",
        Some(&base.concat()),
        &current.concat(),
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(fixture.window.into(), cx);
    fixture
        .window
        .update(visual, |e, _, cx| e.set_visible(true, cx))
        .unwrap();
    settle_diff(visual);
    fixture
        .window
        .update(visual, |e, _, cx| {
            assert!(e.input.read(cx).scroll_top() > 0.);
            e.input.update(cx, |i, cx| i.set_scroll_top(0., cx));
        })
        .unwrap();
    visual.refresh().unwrap();

    // Advance past several 2-second polls.
    for _ in 0..3 {
        visual.executor().advance_clock(Duration::from_secs(3));
        visual.run_until_parked();
        visual.refresh().unwrap();
        fixture
            .window
            .update(visual, |e, _, cx| {
                assert_eq!(e.input.read(cx).scroll_top(), 0.)
            })
            .unwrap();
    }

    // Emit a Git change, edit near the top, and hide/show the editor.
    fixture.git.update(visual, |git, cx| git.changed(cx));
    settle_diff(visual);
    fixture
        .window
        .update(visual, |e, _, cx| {
            assert_eq!(e.input.read(cx).scroll_top(), 0.);
            e.input
                .update(cx, |i, cx| i.replace_bytes(0..0, "// note\n", 8, cx));
        })
        .unwrap();
    settle_diff(visual);
    fixture
        .window
        .update(visual, |e, _, cx| {
            assert_eq!(e.input.read(cx).scroll_top(), 0.);
            e.set_visible(false, cx);
            e.set_visible(true, cx);
        })
        .unwrap();
    settle_diff(visual);
    fixture
        .window
        .update(visual, |e, _, cx| {
            assert_eq!(e.input.read(cx).scroll_top(), 0.);
        })
        .unwrap();
}

#[gpui::test]
fn scrolling_or_explicit_navigation_drops_a_pending_change_jump(cx: &mut TestAppContext) {
    let base = lines_file(320);
    let mut current = base.clone();
    current[219] = "const item_220 = 2200;\n".into();
    let base_text = base.concat();
    let current_text = current.concat();

    // Scrolling before Git answers drops the pending jump.
    let scrolled = open_diff_fixture(
        cx,
        "scroll_drops.js",
        Some(&base_text),
        &current_text,
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(scrolled.window.into(), cx);
    settle_diff(visual);
    scrolled
        .window
        .update(visual, |e, _, cx| {
            assert!(e.pending_change_jump.is_some());
            e.input.update(cx, |i, cx| i.set_scroll_top(400., cx));
        })
        .unwrap();
    visual.run_until_parked();
    scrolled
        .window
        .update(visual, |e, _, cx| {
            assert!(e.pending_change_jump.is_none());
            e.set_visible(true, cx);
        })
        .unwrap();
    settle_diff(visual);
    scrolled
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            assert_eq!(input.editor_analysis().changes.len(), 1);
            assert_eq!(input.scroll_top(), 400.);
        })
        .unwrap();

    // Explicit navigate wins over a pending jump.
    let navigated = open_diff_fixture(
        cx,
        "nav_wins.js",
        Some(&base_text),
        &current_text,
        true,
        false,
        true,
    );
    let visual = &mut gpui::VisualTestContext::from_window(navigated.window.into(), cx);
    navigated
        .window
        .update(visual, |e, _, cx| {
            e.navigate(50, 1, cx);
            assert!(e.pending_change_jump.is_none());
            e.set_visible(true, cx);
        })
        .unwrap();
    settle_diff(visual);
    navigated
        .window
        .update(visual, |e, _, cx| {
            let input = e.input.read(cx);
            assert_eq!(input.editor_analysis().changes.len(), 1);
            assert_eq!(input.cursor_location().0, 50);
            let row_top = input.row_top(49);
            let scroll = input.scroll_top();
            assert!(row_top >= scroll && row_top + 20. <= scroll + input.viewport_height());
        })
        .unwrap();
}
