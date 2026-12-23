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
