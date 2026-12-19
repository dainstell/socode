use super::*;
use gpui::{TestAppContext, WindowHandle};
use socode_core::db::ResultColumn;

fn open(cx: &mut TestAppContext, dir: &std::path::Path) -> WindowHandle<DatabaseView> {
    cx.update(input::bind);
    let dir = dir.to_path_buf();
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), move |_, cx| {
            cx.new(|cx| DatabaseView::new(dir, cx))
        })
        .unwrap()
    });
    cx.refresh().unwrap();
    window
}

fn local_source(name: &str) -> DataSource {
    let mut source = DataSource::new(name);
    source.user = "postgres".into();
    source
}

fn sample() -> QueryResult {
    QueryResult {
        statement: "select".into(),
        columns: ["id", "payload"]
            .iter()
            .map(|c| ResultColumn { name: (*c).into() })
            .collect(),
        rows: vec![
            vec![Some("1".into()), Some("{\"a\":[1,2]}".into())],
            vec![Some("2".into()), None],
        ],
        affected: Some(2),
        has_more: false,
        execution_ms: 1.,
        elapsed_ms: 2.,
    }
}

#[gpui::test]
fn a_new_source_gets_a_console_that_survives_a_restart(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    let id = window
        .update(cx, |view, _, cx| {
            assert!(view.sources.is_empty() && view.consoles.is_empty());
            view.save_source(local_source("prod"), None, cx);
            assert_eq!(view.consoles.len(), 1);
            let console = &view.consoles[0];
            console.editor.update(cx, |input, cx| {
                input.set_text("-- orders\nselect 1".into(), cx)
            });
            view.selected.clone().unwrap()
        })
        .unwrap();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.refresh().unwrap();
    let _ = window;

    let again = open(cx, dir.path());
    again
        .update(cx, |view, _, cx| {
            assert_eq!(view.sources.len(), 1);
            assert_eq!(view.selected.as_deref(), Some(id.as_str()));
            assert_eq!(view.consoles.len(), 1);
            let text = view.consoles[0].editor.read(cx).content.to_string();
            assert_eq!(text, "-- orders\nselect 1");
            assert_eq!(view.tab_title(&view.consoles[0], cx), "orders");
        })
        .unwrap();
}

#[gpui::test]
fn consoles_open_close_and_one_always_remains(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, window, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            view.new_console(window, cx);
            view.new_console(window, cx);
            assert_eq!(view.consoles.len(), 3);
            assert_eq!(view.active.get(&source), Some(&3));
            view.close_console(&source, 3, window, cx);
            assert_eq!(view.active.get(&source), Some(&1));
            view.close_console(&source, 1, window, cx);
            view.close_console(&source, 2, window, cx);
            assert_eq!(
                view.consoles.len(),
                1,
                "closing the last one opens a fresh console"
            );
            assert!(view.active_console().is_some());
        })
        .unwrap();
}

#[gpui::test]
fn removing_a_source_removes_its_consoles_and_picks_another(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let a = view.selected.clone().unwrap();
            view.save_source(local_source("b"), None, cx);
            let b = view.selected.clone().unwrap();
            assert_ne!(a, b);
            view.remove_source(&b, cx);
            assert_eq!(view.selected.as_deref(), Some(a.as_str()));
            assert!(view.consoles.iter().all(|c| c.source == a));
            assert!(view.console_store.list(&b).is_empty());
            assert_eq!(DataSourceStore::new(dir.path()).load().len(), 1);
        })
        .unwrap();
}

#[gpui::test]
fn the_grid_renders_selects_copies_and_previews_json(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let result = sample();
            let console = &mut view.consoles[0];
            console.widths = grid::column_widths(&result);
            console.numeric = grid::numeric_columns(&result);
            console.result = Some(Arc::new(result));
            console.selected = Some((0, 1));
        })
        .unwrap();
    cx.refresh().unwrap();
    window
        .update(cx, |view, window, cx| {
            view.grid_key(&key("c", false), cx);
            assert_eq!(
                cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
                Some("{\"a\":[1,2]}"),
                "copy takes the whole value"
            );
            view.grid_key(&key("c", true), cx);
            assert_eq!(
                cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
                Some("1\t{\"a\":[1,2]}")
            );
            view.grid_key(&key("down", false), cx);
            assert_eq!(view.consoles[0].selected, Some((1, 1)));
            view.grid_key(&key("down", false), cx);
            assert_eq!(
                view.consoles[0].selected,
                Some((1, 1)),
                "stops at the last row"
            );
            view.grid_key(&key("space", false), cx);
            assert_eq!(view.preview.as_ref().map(|p| p.1.as_str()), Some("NULL"));
            view.consoles[0].selected = Some((0, 1));
            view.grid_key(&key("space", false), cx);
            assert!(view.preview.as_ref().unwrap().1.contains("\n  \"a\": ["));
            let _ = window;
        })
        .unwrap();
    cx.refresh().unwrap();
}

#[gpui::test]
fn find_steps_through_the_console_text_and_the_loaded_rows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    let editor = window
        .update(cx, |view, window, cx| {
            view.save_source(local_source("a"), None, cx);
            let mut result = sample();
            result.rows.push(vec![Some("12".into()), Some("A1".into())]);
            let console = &mut view.consoles[0];
            console.widths = grid::column_widths(&result);
            console.numeric = grid::numeric_columns(&result);
            console.result = Some(Arc::new(result));
            let editor = console.editor.clone();
            editor.update(cx, |input, cx| {
                input.set_text("select 1, 1 from t".into(), cx);
                input.select_range(0..0, cx);
            });
            window.focus(&editor.focus_handle(cx), cx);
            editor
        })
        .unwrap();
    cx.refresh().unwrap();
    let m = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    let selection =
        |visual: &mut gpui::VisualTestContext| visual.read(|cx| editor.read(cx).selection_range());

    visual.simulate_keystrokes(&format!("{m}-f 1"));
    assert!(visual.debug_bounds("database-find-bar").is_some());
    assert_eq!(selection(visual), 7..8);
    visual.simulate_keystrokes("enter");
    assert_eq!(selection(visual), 10..11);
    visual.simulate_keystrokes("enter");
    assert_eq!(selection(visual), 7..8, "wraps around");
    visual.simulate_keystrokes("shift-enter");
    assert_eq!(selection(visual), 10..11);
    visual.simulate_keystrokes("escape");
    window
        .update(visual, |view, window, cx| {
            assert_eq!(view.find, None);
            assert!(editor.focus_handle(cx).is_focused(window));
            window.focus(&view.grid_focus, cx);
        })
        .unwrap();
    visual.run_until_parked();

    visual.simulate_keystrokes(&format!("{m}-f a 1"));
    let selected = |visual: &mut gpui::VisualTestContext| {
        window
            .update(visual, |view, _, _| view.consoles[0].selected)
            .unwrap()
    };
    assert_eq!(selected(visual), Some((2, 1)), "case is ignored");
    visual.simulate_keystrokes("backspace");
    assert_eq!(
        selected(visual),
        Some((2, 1)),
        "stays on a cell that matches"
    );
    visual.simulate_keystrokes(&format!("{m}-g"));
    assert_eq!(selected(visual), Some((0, 1)), "NULL is skipped");
    visual.simulate_keystrokes(&format!("{m}-shift-g"));
    assert_eq!(selected(visual), Some((2, 1)));
    window
        .update(visual, |view, _, cx| {
            assert_eq!(view.find_status, Some((2, 2)));

            // A page that replaces the result is searched without being asked.
            let mut next = sample();
            next.rows
                .insert(0, vec![Some("a".into()), Some("zzz".into())]);
            view.consoles[0].result = Some(Arc::new(next));
            view.consoles[0].selected = None;
            cx.notify();
        })
        .unwrap();
    visual.run_until_parked();
    assert_eq!(selected(visual), Some((0, 0)));
    visual.simulate_keystrokes("z z");
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.find_status, Some((0, 0)))
        })
        .unwrap();

    // Hiding the results moves the bar over the console.
    visual.simulate_keystrokes(&format!("{m}-j"));
    window
        .update(visual, |view, _, _| {
            assert_eq!(view.find, Some(find::FindTarget::Console))
        })
        .unwrap();
    visual.simulate_keystrokes("escape");
    window
        .update(visual, |view, window, cx| {
            assert_eq!(view.find, None);
            assert!(editor.focus_handle(cx).is_focused(window));
        })
        .unwrap();
}

fn key(name: &str, shift: bool) -> gpui::KeyDownEvent {
    gpui::KeyDownEvent {
        keystroke: gpui::Keystroke {
            modifiers: gpui::Modifiers {
                platform: name == "c",
                shift,
                ..Default::default()
            },
            key: name.into(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    }
}

fn long_result() -> QueryResult {
    let mut result = sample();
    result.columns = (0..30)
        .map(|i| ResultColumn {
            name: format!("column_{i}"),
        })
        .collect();
    result.rows = (0..500)
        .map(|r| {
            (0..30)
                .map(|c| Some(format!("value {r} {c} with some text")))
                .collect()
        })
        .collect();
    result
}

fn load(view: &mut DatabaseView, result: QueryResult) {
    let console = &mut view.consoles[0];
    console.widths = grid::column_widths(&result);
    console.numeric = grid::numeric_columns(&result);
    console.result = Some(Arc::new(result));
}

fn wheel(
    visual: &mut gpui::VisualTestContext,
    at: gpui::Point<gpui::Pixels>,
    dx: f32,
    dy: f32,
    shift: bool,
) {
    visual.simulate_event(gpui::ScrollWheelEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(dx), px(dy))),
        modifiers: gpui::Modifiers {
            shift,
            ..Default::default()
        },
        touch_phase: gpui::TouchPhase::Moved,
    });
}

#[gpui::test]
fn a_column_is_sized_by_its_edge_and_fitted_by_pressing_it_twice(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    let phase = "building index: loading tuples in tree, ".repeat(3);
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let mut result = long_result();
            result.rows[0][1] = Some(phase.clone());
            load(view, result);
            // The opening width is capped, so the long value is cut.
            view.consoles[0].widths[1] = 120.;
        })
        .unwrap();
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    let widths = |visual: &mut gpui::VisualTestContext| {
        window
            .read_with(visual, |v, _| {
                let console = &v.consoles[0];
                (console.widths[0], console.widths[1], console.widths[2])
            })
            .unwrap()
    };
    let (first, _, third) = widths(visual);
    let edge = visual
        .debug_bounds("database-column-edge-1")
        .expect("the column's edge")
        .center();
    let none = gpui::Modifiers::default();
    visual.simulate_mouse_down(edge, gpui::MouseButton::Left, none);
    visual.simulate_mouse_move(edge + gpui::point(px(80.), px(40.)), None, none);
    visual.simulate_mouse_up(
        edge + gpui::point(px(80.), px(40.)),
        gpui::MouseButton::Left,
        none,
    );
    visual.run_until_parked();
    assert_eq!(widths(visual), (first, 200., third));
    // Dragged far to the left it stays wide enough to take hold of again.
    let edge = visual
        .debug_bounds("database-column-edge-1")
        .unwrap()
        .center();
    visual.simulate_mouse_down(edge, gpui::MouseButton::Left, none);
    visual.simulate_mouse_move(edge - gpui::point(px(300.), px(0.)), None, none);
    visual.simulate_mouse_up(
        edge - gpui::point(px(300.), px(0.)),
        gpui::MouseButton::Left,
        none,
    );
    visual.run_until_parked();
    assert_eq!(widths(visual), (first, grid::dragged_width(0.), third));
    // Pressed twice, the edge fits the column to the longest value in it.
    let edge = visual
        .debug_bounds("database-column-edge-1")
        .unwrap()
        .center();
    visual.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: edge,
        modifiers: none,
        click_count: 2,
        first_mouse: false,
    });
    visual.simulate_mouse_up(edge, gpui::MouseButton::Left, none);
    visual.run_until_parked();
    let fitted = window
        .read_with(visual, |v, _| {
            grid::fitted_width(v.consoles[0].result.as_ref().unwrap(), 1)
        })
        .unwrap();
    assert!(fitted > 800., "{fitted}");
    assert_eq!(widths(visual), (first, fitted, third));
    // The same columns shown again keep the widths they were given.
    window
        .update(visual, |view, _, _| {
            let console = &mut view.consoles[0];
            console.all = vec![Arc::new(long_result())];
            console.select_result(0);
        })
        .unwrap();
    assert_eq!(widths(visual), (first, fitted, third));
}

#[gpui::test]
fn the_grid_scrolls_both_ways_and_stops_at_its_edges(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            load(view, long_result());
        })
        .unwrap();
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    let grid = visual.debug_bounds("database-grid").expect("grid");
    let at = grid.center();
    let state = |visual: &mut gpui::VisualTestContext| {
        window
            .read_with(visual, |v, _| {
                (v.consoles[0].scroll_x, v.consoles[0].scroll_y)
            })
            .unwrap()
    };
    assert_eq!(state(visual), (0., 0.));
    // GPUI wheel deltas are negative when content moves up/left.
    wheel(visual, at, 0., -100., false);
    assert_eq!(state(visual), (0., 100.));
    wheel(visual, at, -150., 0., false);
    assert_eq!(state(visual), (150., 100.));
    wheel(visual, at, 0., -40., true);
    assert_eq!(
        state(visual),
        (190., 100.),
        "shift turns the wheel sideways"
    );
    wheel(visual, at, 9999., 9999., false);
    assert_eq!(state(visual), (0., 0.), "never past the start");
    wheel(visual, at, -99999., -999999., false);
    let (x, y) = state(visual);
    let (max_x, max_y) = window
        .read_with(visual, |v, _| v.grid_max_scroll(0))
        .unwrap();
    assert_eq!((x, y), (max_x, max_y));
    assert!(max_x > 1000. && max_y > 5000.);
    // The last row exists and the first does not once scrolled to the end.
    let rows = window
        .read_with(visual, |v, _| {
            let body = v.grid_viewport.get().1 - grid::HEADER_HEIGHT - grid::BAR;
            grid::visible_rows(v.consoles[0].scroll_y, body, 500)
        })
        .unwrap();
    assert_eq!(rows.end, 500);
    assert!(rows.start > 400);
}

#[gpui::test]
fn a_closed_console_can_be_opened_again_from_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, window, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            view.consoles[0].editor.update(cx, |input, cx| {
                input.set_text("-- orders\nselect 1".into(), cx)
            });
            view.new_console(window, cx);
            view.close_console(&source, 1, window, cx);
            assert!(view.console_index(&source, 1).is_none(), "the tab is gone");
            assert!(
                view.saved[&source]
                    .iter()
                    .any(|(id, title)| *id == 1 && title == "orders"),
                "but the console is still listed"
            );
            view.expanded.insert(format!("s:{source}"));
            view.expanded.insert(format!("c:{source}"));
            let rows = view.rows();
            assert!(
                rows.iter()
                    .any(|r| matches!(r, TreeRow::SavedConsole(_, 1, t, false) if t == "orders"))
            );
            view.open_console(&source, 1, window, cx);
            assert_eq!(view.active.get(&source), Some(&1));
            let text = view
                .active_console()
                .unwrap()
                .editor
                .read(cx)
                .content
                .to_string();
            assert_eq!(text, "-- orders\nselect 1");
            view.delete_console(&source, 1, window, cx);
            assert!(!view.saved[&source].iter().any(|(id, _)| *id == 1));
            assert!(view.console_store.list(&source).iter().all(|id| *id != 1));
        })
        .unwrap();
}

#[gpui::test]
fn open_tabs_come_back_after_a_restart_and_closed_ones_stay_closed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    let source = window
        .update(cx, |view, window, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            view.consoles[0]
                .editor
                .update(cx, |i, cx| i.set_text("select 1".into(), cx));
            view.new_console(window, cx);
            view.consoles[1]
                .editor
                .update(cx, |i, cx| i.set_text("select 2".into(), cx));
            view.close_console(&source, 1, window, cx);
            view.save_state();
            source
        })
        .unwrap();
    let _ = window;
    let again = open(cx, dir.path());
    again
        .update(cx, |view, _, _| {
            let open: Vec<u32> = view.consoles.iter().map(|c| c.id).collect();
            assert_eq!(open, [2]);
            assert_eq!(view.saved[&source].len(), 2, "console 1 is still saved");
        })
        .unwrap();
}

#[gpui::test]
fn the_editor_is_coloured_as_sql_and_disconnect_forgets_the_tree(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            view.consoles[0].editor.update(cx, |i, cx| {
                i.replace_bytes(0..0, "select 'x' from t", 17, cx)
            });
            view.expanded.insert(format!("s:{source}"));
            view.nodes.insert(source.clone(), SourceNode::new());
            view.disconnect_source(&source, cx);
            assert!(!view.nodes.contains_key(&source));
            assert!(!view.expanded.contains(&format!("s:{source}")));
        })
        .unwrap();
    // The editor's change event is delivered once the update above has ended.
    window
        .update(cx, |view, _, cx| {
            let tokens = view.consoles[0]
                .editor
                .read(cx)
                .editor_analysis()
                .tokens
                .len();
            assert!(
                tokens >= 3,
                "keywords and the string are coloured, got {tokens}"
            );
        })
        .unwrap();
}

#[gpui::test]
fn the_loaded_rows_copy_as_csv_and_json(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            load(view, sample());
            view.copy_result(socode_core::db::ExportFormat::Csv, cx);
            assert_eq!(
                cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
                Some("id,payload\n1,\"{\"\"a\"\":[1,2]}\"\n2,\n")
            );
            view.copy_result(socode_core::db::ExportFormat::Json, cx);
            let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
            let json: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(json[0]["payload"]["a"][1], 2);
            assert!(json[1]["payload"].is_null());
            assert_eq!(
                view.consoles[0].note.as_deref(),
                Some("Copied 2 rows as JSON")
            );
        })
        .unwrap();
}

#[gpui::test]
fn typing_offers_tables_and_columns_from_the_catalog(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            *view.catalog_for(&source).write().unwrap() =
                sql::Catalog::from_entries(vec![socode_core::db::CatalogEntry {
                    schema: "public".into(),
                    table: "orders".into(),
                    kind: TableKind::Table,
                    column: "customer_id".into(),
                    type_name: "integer".into(),
                }]);
            view.consoles[0].editor.update(cx, |i, cx| {
                i.replace_bytes(0..0, "select * from ord", 17, cx);
                i.schedule_completion(true, cx);
            });
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            let labels = view.consoles[0].editor.read(cx).completion_labels();
            assert_eq!(labels, ["orders"]);
        })
        .unwrap();
}

#[gpui::test]
fn the_list_follows_typing_without_being_asked_for(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    let entry = |table: &str| socode_core::db::CatalogEntry {
        schema: "public".into(),
        table: table.into(),
        kind: TableKind::Table,
        column: "id".into(),
        type_name: "integer".into(),
    };
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            *view.catalog_for(&source).write().unwrap() =
                sql::Catalog::from_entries(vec![entry("orders"), entry("offers")]);
            view.consoles[0]
                .editor
                .update(cx, |i, cx| i.set_text("select * from ".into(), cx));
        })
        .unwrap();
    cx.run_until_parked();
    let type_text = |cx: &mut TestAppContext, text: &str| {
        window
            .update(cx, |view, window, cx| {
                view.consoles[0].editor.update(cx, |i, cx| {
                    gpui::EntityInputHandler::replace_text_in_range(i, None, text, window, cx);
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                view.consoles[0].editor.read(cx).completion_labels()
            })
            .unwrap()
    };
    assert_eq!(type_text(cx, "o"), ["offers", "orders"]);
    assert_eq!(type_text(cx, "r"), ["orders"]);
    // Another word, another list.
    assert_eq!(type_text(cx, "ders wh"), ["when", "where"]);
}

#[test]
fn table_pages_and_sorting_build_the_expected_sql() {
    let mut paging = Paging {
        schema: "public".into(),
        table: "Order Items".into(),
        page: 2,
        sort: None,
        redis: None,
    };
    assert_eq!(
        page_sql(&paging, 500),
        "select * from \"public\".\"Order Items\" limit 500 offset 1000"
    );
    paging.sort = Some(("total\"x".into(), true));
    assert_eq!(
        page_sql(&paging, 100),
        "select * from \"public\".\"Order Items\" order by \"total\"\"x\" desc limit 100 offset 200"
    );
    assert_eq!(
        table_sql(&paging),
        "select * from \"public\".\"Order Items\" order by \"total\"\"x\" desc",
        "exporting a table ignores the page"
    );
    let a = next_sort(None, "a".into());
    assert_eq!(a, Some(("a".into(), false)));
    let a = next_sort(a, "a".into());
    assert_eq!(a, Some(("a".into(), true)));
    assert_eq!(next_sort(a.clone(), "a".into()), None);
    assert_eq!(next_sort(a, "b".into()), Some(("b".into(), false)));
}

#[gpui::test]
fn history_statements_go_into_the_console_without_losing_what_is_there(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, window, cx| {
            view.save_source(local_source("a"), None, cx);
            view.history_open = true;
            view.insert_from_history("select 1", false, window, cx);
            assert!(!view.history_open);
            let text = view.consoles[0].editor.read(cx).content.to_string();
            assert_eq!(text, "select 1", "an empty console takes it as is");
            view.insert_from_history("select 2", false, window, cx);
            let text = view.consoles[0].editor.read(cx).content.to_string();
            assert_eq!(text, "select 1\n\nselect 2", "otherwise it is appended");
        })
        .unwrap();
}

fn details() -> TableDetails {
    use socode_core::db::{ConstraintInfo, IndexInfo};
    TableDetails {
        indexes: vec![
            IndexInfo {
                name: "orders_pkey".into(),
                definition: "CREATE UNIQUE INDEX orders_pkey ON public.orders USING btree (id)"
                    .into(),
                unique: true,
                primary: true,
            },
            IndexInfo {
                name: "orders_customer_idx".into(),
                definition:
                    "CREATE INDEX orders_customer_idx ON public.orders USING btree (customer_id)"
                        .into(),
                unique: false,
                primary: false,
            },
        ],
        constraints: vec![
            ConstraintInfo {
                name: "orders_pkey".into(),
                kind: 'p',
                definition: "PRIMARY KEY (id)".into(),
            },
            ConstraintInfo {
                name: "orders_customer_fk".into(),
                kind: 'f',
                definition: "FOREIGN KEY (customer_id) REFERENCES customers(id)".into(),
            },
        ],
        referenced_by: vec![(
            "order_items".into(),
            "item_order_fk FOREIGN KEY (order_id) REFERENCES orders(id)".into(),
        )],
        triggers: Vec::new(),
    }
}

#[test]
fn a_tables_groups_list_indexes_foreign_keys_and_what_references_it() {
    let columns = vec![ColumnInfo {
        name: "id".into(),
        type_name: "integer".into(),
        nullable: false,
        default: None,
        primary_key: true,
    }];
    let details = details();
    let leaf = |kind| group_rows(&columns, Some(&details), kind);
    let TreeRow::Leaf {
        label,
        detail,
        full,
        ..
    } = &leaf(GroupKind::Indexes)[0]
    else {
        panic!("an index row");
    };
    assert_eq!(label, "orders_pkey");
    assert_eq!(detail, "primary · btree (id)");
    assert!(full.starts_with("CREATE UNIQUE INDEX"));
    let TreeRow::Leaf { detail, .. } = &leaf(GroupKind::Indexes)[1] else {
        panic!();
    };
    assert_eq!(detail, "btree (customer_id)");
    let fks = leaf(GroupKind::ForeignKeys);
    assert_eq!(fks.len(), 1);
    let TreeRow::Leaf { detail, .. } = &fks[0] else {
        panic!()
    };
    assert_eq!(detail, "(customer_id) REFERENCES customers(id)");
    assert_eq!(
        leaf(GroupKind::Constraints).len(),
        1,
        "the foreign key is not repeated"
    );
    assert_eq!(leaf(GroupKind::ReferencedBy).len(), 1);
    assert!(leaf(GroupKind::Triggers).is_empty());
    assert_eq!(leaf(GroupKind::Columns).len(), 1);
    assert_eq!(group_rows(&columns, None, GroupKind::Indexes).len(), 0);
}

#[gpui::test]
fn an_expanded_table_shows_its_folders_and_hiding_results_survives_a_restart(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            let mut node = SourceNode::new();
            node.link = Link::Ready;
            node.schemas = Some(vec![SchemaNode {
                objects: Default::default(),
                name: "public".into(),
                tables: Some(vec![TableNode {
                    info: TableInfo {
                        name: "orders".into(),
                        kind: TableKind::Table,
                        estimated_rows: None,
                        comment: None,
                    },
                    columns: Some(vec![ColumnInfo {
                        name: "id".into(),
                        type_name: "integer".into(),
                        nullable: false,
                        default: None,
                        primary_key: true,
                    }]),
                    details: Some(details()),
                }]),
            }]);
            view.nodes.insert(source.clone(), node);
            for key in [
                format!("s:{source}"),
                format!("n:{source}/public"),
                folder_key(&source, "public", SchemaFolder::Tables),
                format!("t:{source}/public/orders"),
                group_key(&source, "public", "orders", GroupKind::Indexes),
            ] {
                view.expanded.insert(key);
            }
            let rows = view.rows();
            let groups: Vec<GroupKind> = rows
                .iter()
                .filter_map(|r| match r {
                    TreeRow::Group(_, _, _, kind) => Some(*kind),
                    _ => None,
                })
                .collect();
            assert_eq!(
                groups,
                [
                    GroupKind::Columns,
                    GroupKind::Indexes,
                    GroupKind::ForeignKeys,
                    GroupKind::Constraints,
                    GroupKind::ReferencedBy
                ],
                "empty folders (triggers) are left out"
            );
            let leaves = rows
                .iter()
                .filter(|r| matches!(r, TreeRow::Leaf { .. }))
                .count();
            assert_eq!(leaves, 2, "only the expanded folder lists its entries");
            assert!(
                !rows.iter().any(|r| matches!(r, TreeRow::Column(..))),
                "columns folder is collapsed"
            );
            view.toggle_results(cx);
            assert!(view.results_hidden);
        })
        .unwrap();
    let _ = window;
    let again = open(cx, dir.path());
    again
        .update(cx, |view, _, _| assert!(view.results_hidden))
        .unwrap();
}

#[gpui::test]
fn a_script_with_several_queries_gets_a_tab_per_result(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let console = &mut view.consoles[0];
            let mut first = sample();
            first.statement = "select 1".into();
            let mut second = long_result();
            second.statement = "select * from t".into();
            console.all = vec![Arc::new(first), Arc::new(second)];
            console.select_result(1);
            console.scroll_y = 500.;
            assert_eq!(
                console.result.as_ref().unwrap().statement,
                "select * from t"
            );
            assert_eq!(console.widths.len(), 30);
            console.select_result(0);
            assert_eq!(console.widths.len(), 2, "the grid follows the tab");
            assert_eq!(console.scroll_y, 0., "and starts at the top");
            console.select_result(9);
            assert_eq!(console.current, 0, "an unknown tab changes nothing");
        })
        .unwrap();
    cx.refresh().unwrap();
}

#[gpui::test]
fn a_console_can_be_renamed_and_the_name_sticks(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    let source = window
        .update(cx, |view, window, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            view.consoles[0].editor.update(cx, |i, cx| {
                i.set_text("-- from the comment\nselect 1".into(), cx)
            });
            // Typing saves the text after a short pause; do that now.
            let _ = view
                .console_store
                .save(&source, 1, "-- from the comment\nselect 1");
            assert_eq!(view.tab_title(&view.consoles[0], cx), "from the comment");
            view.open_rename(&source, 1, window, cx);
            assert!(view.rename.is_some());
            view.rename_input
                .update(cx, |i, cx| i.set_text("  Orders report ".into(), cx));
            view.commit_rename(cx);
            assert!(view.rename.is_none());
            assert_eq!(view.tab_title(&view.consoles[0], cx), "Orders report");
            assert!(
                view.saved[&source]
                    .iter()
                    .any(|(id, t)| *id == 1 && t == "Orders report")
            );
            source
        })
        .unwrap();
    let _ = window;
    let again = open(cx, dir.path());
    again
        .update(cx, |view, window, cx| {
            assert_eq!(
                view.tab_title(&view.consoles[0], cx),
                "Orders report",
                "the name survives a restart"
            );
            view.open_rename(&source, 1, window, cx);
            view.rename_input
                .update(cx, |i, cx| i.set_text(String::new(), cx));
            view.commit_rename(cx);
            assert_eq!(
                view.tab_title(&view.consoles[0], cx),
                "from the comment",
                "an empty name goes back to the automatic one"
            );
        })
        .unwrap();
}

fn read_only_source(name: &str) -> DataSource {
    let mut source = local_source(name);
    source.read_only = true;
    source
}

fn type_text(view: &mut DatabaseView, text: &str, cx: &mut Context<DatabaseView>) {
    let len = text.len();
    view.consoles[0]
        .editor
        .update(cx, |i, cx| i.replace_bytes(0..0, text, len, cx));
}

#[gpui::test]
fn a_write_on_a_read_only_source_is_refused_before_it_reaches_the_server(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(read_only_source("ro"), None, cx);
            type_text(view, "delete from orders where id = 1", cx);
        })
        .unwrap();
    // The editor's change event lands after the update that typed.
    window
        .update(cx, |view, _, cx| {
            let source = view.selected.clone().unwrap();
            view.run(&source, 1, true, cx);
            assert!(!view.consoles[0].running, "nothing was sent");
            let (error, statement) = view.consoles[0].error.clone().unwrap();
            assert!(error.message.contains("read-only"), "{}", error.message);
            assert!(statement.starts_with("delete"));
            assert!(view.pending.is_none());
        })
        .unwrap();
    window
        .update(cx, |view, _, cx| {
            let analysis = view.consoles[0].editor.read(cx).editor_analysis().clone();
            assert_eq!(analysis.diagnostics.len(), 1, "the statement is underlined");
            assert!(analysis.hints[0].text.starts_with('✗') && !analysis.hints[0].ok);
        })
        .unwrap();
    // Painting the note and the underline must not panic.
    cx.refresh().unwrap();
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
}

#[gpui::test]
fn a_statement_keeps_one_outcome_note_and_loses_it_when_text_follows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    let statement = "delete from orders where id = 1";
    let hints = |view: &DatabaseView, cx: &Context<DatabaseView>| {
        view.consoles[0]
            .editor
            .read(cx)
            .editor_analysis()
            .hints
            .iter()
            .map(|h| h.pos)
            .collect::<Vec<_>>()
    };
    let insert =
        |view: &mut DatabaseView, at: usize, text: &str, cx: &mut Context<DatabaseView>| {
            view.consoles[0].editor.update(cx, |i, cx| {
                i.replace_bytes(at..at, text, at + text.len(), cx)
            });
        };
    window
        .update(cx, |view, _, cx| {
            view.save_source(read_only_source("ro"), None, cx);
            type_text(view, statement, cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            let source = view.selected.clone().unwrap();
            view.run(&source, 1, true, cx);
            assert_eq!(hints(view, cx), [statement.len()]);
            // Edited inside and run again: the note of the first run is replaced.
            insert(view, "delete from orders".len(), "_old", cx);
        })
        .unwrap();
    cx.run_until_parked();
    let edited = statement.len() + "_old".len();
    window
        .update(cx, |view, _, cx| {
            let source = view.selected.clone().unwrap();
            view.run(&source, 1, true, cx);
            assert_eq!(hints(view, cx), [edited]);
            // A new line behind the statement leaves it as it ran.
            insert(view, edited, "\n", cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| {
            assert_eq!(hints(view, cx), [edited]);
            // More of the statement typed behind it: the note is of another one.
            insert(view, edited, " and total > 5", cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |view, _, cx| assert!(hints(view, cx).is_empty()))
        .unwrap();
}

#[gpui::test]
fn a_sweeping_write_asks_first_and_parameters_are_asked_for_and_bound(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            let mut writable = local_source("rw");
            writable.read_only = false;
            view.save_source(writable, None, cx);
            type_text(view, "update orders set total = 0", cx);
        })
        .unwrap();
    window
        .update(cx, |view, _, cx| {
            let source = view.selected.clone().unwrap();
            view.run(&source, 1, true, cx);
            assert!(matches!(&view.pending, Some(Pending::Confirm { reason, .. }) if reason.contains("every row")));
            assert!(!view.consoles[0].running, "it waits for an answer");
            view.pending = None;
        })
        .unwrap();
    window
        .update(cx, |view, _, cx| {
            let source = view.selected.clone().unwrap();
            // With parameters the dialog comes first; on a read-only source the bound
            // write is then refused without touching the network.
            view.save_source(read_only_source("ro"), None, cx);
            let ro = view.selected.clone().unwrap();
            assert_ne!(ro, source);
            let console = view.consoles.iter().position(|c| c.source == ro).unwrap();
            view.consoles[console].editor.update(cx, |i, cx| {
                i.replace_bytes(0..0, "update t set a = :v where id = $1", 33, cx)
            });
            let id = view.consoles[console].id;
            view.run(&ro, id, true, cx);
            let Some(Pending::Params { .. }) = &view.pending else {
                panic!("the parameter dialog should be open");
            };
            let names: Vec<&str> = view.param_inputs.iter().map(|(n, _)| n.as_str()).collect();
            assert_eq!(names, [":v", "$1"]);
            view.param_inputs[0]
                .1
                .update(cx, |i, cx| i.set_text("'x'".into(), cx));
            view.param_inputs[1]
                .1
                .update(cx, |i, cx| i.set_text("7".into(), cx));
            view.submit_params(cx);
            assert!(view.pending.is_none());
            assert_eq!(
                view.param_values[":v"], "'x'",
                "values are remembered for the next run"
            );
            let (error, bound) = view.consoles[console].error.clone().unwrap();
            assert!(error.message.contains("read-only"));
            assert_eq!(
                bound, "update t set a = 'x' where id = 7",
                "the statement was bound before it was vetted"
            );
        })
        .unwrap();
}

#[gpui::test]
fn format_rewrites_the_console_in_one_undoable_step(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            type_text(view, "select a,b from t where x=1 and y=2", cx);
            view.format_console(cx);
            let text = view.consoles[0].editor.read(cx).content.to_string();
            assert_eq!(
                text,
                "select a,\n       b\nfrom t\nwhere x = 1\n  and y = 2"
            );
            view.format_console(cx);
            let again = view.consoles[0].editor.read(cx).content.to_string();
            assert_eq!(again, text, "formatting is idempotent");
        })
        .unwrap();
}

#[gpui::test]
fn the_export_dialog_names_the_table_and_its_options_shape_the_copy(cx: &mut TestAppContext) {
    use socode_core::db::ExportFormat;
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let mut result = sample();
            result.statement = "select * from public.orders where id > 0".into();
            load(view, result);
            view.open_export(cx);
            assert!(view.export_menu);
            assert_eq!(view.export_table.read(cx).content.as_ref(), "public.orders");
            view.copy_result(ExportFormat::SqlInserts, cx);
            let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
            assert!(
                text.starts_with(
                    "INSERT INTO public.orders (id, payload) VALUES (1, '{\"a\":[1,2]}');"
                ),
                "{text}"
            );
            view.export_header = false;
            view.copy_result(ExportFormat::Markdown, cx);
            let md = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
            assert!(md.starts_with("|   |   |\n| --- | --- |\n| 1 |"), "{md}");
            view.export_transpose = true;
            view.export_header = true;
            view.copy_result(ExportFormat::Csv, cx);
            let csv = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
            assert_eq!(csv, "id,1,2\npayload,\"{\"\"a\"\":[1,2]}\",\n");
            // A table view names its own table.
            view.consoles[0].paging = Some(Paging {
                schema: "audit".into(),
                table: "Events".into(),
                page: 0,
                sort: None,
                redis: None,
            });
            view.open_export(cx);
            assert_eq!(
                view.export_table.read(cx).content.as_ref(),
                "audit.\"Events\""
            );
        })
        .unwrap();
    cx.refresh().unwrap();
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
}

fn schema_with_objects() -> SchemaNode {
    use socode_core::db::{RoutineInfo, SequenceInfo};
    let table = |name: &str, kind| TableNode {
        info: TableInfo {
            name: name.into(),
            kind,
            estimated_rows: None,
            comment: None,
        },
        columns: None,
        details: None,
    };
    SchemaNode {
        name: "public".into(),
        tables: Some(vec![
            table("orders", TableKind::Table),
            table("order_totals", TableKind::View),
            table("daily", TableKind::MaterializedView),
        ]),
        objects: SchemaObjects {
            routines: vec![
                RoutineInfo {
                    oid: "10".into(),
                    name: "add_one".into(),
                    arguments: "a integer".into(),
                    kind: RoutineKind::Function,
                    result: "integer".into(),
                },
                RoutineInfo {
                    oid: "11".into(),
                    name: "reset_all".into(),
                    arguments: String::new(),
                    kind: RoutineKind::Procedure,
                    result: String::new(),
                },
            ],
            sequences: vec![SequenceInfo {
                name: "ticket_seq".into(),
                data_type: "bigint".into(),
                start: "1".into(),
                increment: "5".into(),
            }],
        },
    }
}

#[gpui::test]
fn a_schema_groups_tables_views_functions_procedures_and_sequences(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            let mut node = SourceNode::new();
            node.link = Link::Ready;
            node.schemas = Some(vec![schema_with_objects()]);
            view.nodes.insert(source.clone(), node);
            view.expanded.insert(format!("s:{source}"));
            view.expanded.insert(format!("n:{source}/public"));
            let folders = |view: &DatabaseView| -> Vec<SchemaFolder> {
                view.rows()
                    .iter()
                    .filter_map(|r| match r {
                        TreeRow::Folder(_, _, f) => Some(*f),
                        _ => None,
                    })
                    .collect()
            };
            assert_eq!(
                folders(view),
                [
                    SchemaFolder::Tables,
                    SchemaFolder::Views,
                    SchemaFolder::MaterializedViews,
                    SchemaFolder::Functions,
                    SchemaFolder::Procedures,
                    SchemaFolder::Sequences
                ]
            );
            assert!(
                !view
                    .rows()
                    .iter()
                    .any(|r| matches!(r, TreeRow::Table(..) | TreeRow::Routine(..))),
                "folders start closed until opened"
            );
            for folder in SchemaFolder::ALL {
                view.expanded.insert(folder_key(&source, "public", folder));
            }
            let rows = view.rows();
            let count = |f: fn(&TreeRow) -> bool| rows.iter().filter(|r| f(r)).count();
            assert_eq!(count(|r| matches!(r, TreeRow::Table(..))), 3);
            assert_eq!(count(|r| matches!(r, TreeRow::Routine(..))), 2);
            assert_eq!(count(|r| matches!(r, TreeRow::Sequence(..))), 1);
            // Names as SQL would write them.
            let routine = rows
                .iter()
                .find(|r| matches!(r, TreeRow::Routine(_, _, 0)))
                .unwrap();
            assert_eq!(view.reference(routine).as_deref(), Some("public.add_one"));
            let table = rows
                .iter()
                .find(|r| matches!(r, TreeRow::Table(_, _, 1)))
                .unwrap();
            assert_eq!(
                view.reference(table).as_deref(),
                Some("public.order_totals")
            );
            let Some(DdlTarget::Routine { oid, label }) = view.routine_target(&source, "public", 1)
            else {
                panic!("a routine target");
            };
            assert_eq!((oid.as_str(), label.as_str()), ("11", "public.reset_all()"));
            assert!(view.routine_target(&source, "public", 9).is_none());
            assert!(view.sequence_target(&source, "public", 0).is_some());
        })
        .unwrap();
}

#[gpui::test]
fn a_right_click_menu_offers_what_fits_the_row_and_copies_names(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, window, cx| {
            view.save_source(local_source("a"), None, cx);
            let source = view.selected.clone().unwrap();
            let mut node = SourceNode::new();
            node.link = Link::Ready;
            node.schemas = Some(vec![schema_with_objects()]);
            view.nodes.insert(source.clone(), node);
            let table = TreeRow::Table(source.clone(), "public".into(), 0);
            view.open_menu(table.clone(), gpui::point(px(40.), px(40.)), window, cx);
            assert!(view.menu.is_some());
            view.run_menu_action("copy-name", &table, window, cx);
            assert_eq!(
                cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
                Some("public.orders")
            );
            // Select-in-console puts the statement in the active console.
            view.run_menu_action("select-console", &table, window, cx);
            let text = view.consoles[0].editor.read(cx).content.to_string();
            assert_eq!(text, "select * from public.orders limit 100;");
            // A new console from the source row.
            view.run_menu_action("console", &TreeRow::Source(source.clone()), window, cx);
            assert_eq!(view.consoles.len(), 2);
            // Removing asks first.
            view.run_menu_action("remove", &TreeRow::Source(source.clone()), window, cx);
            assert_eq!(view.confirm_remove.as_deref(), Some(source.as_str()));
            // Duplicating makes a second data source with its own id.
            view.run_menu_action("duplicate", &TreeRow::Source(source.clone()), window, cx);
            assert_eq!(view.sources.len(), 2);
            assert_ne!(view.sources[0].id, view.sources[1].id);
            assert!(view.sources[1].name.ends_with("(copy)"));
        })
        .unwrap();
    cx.refresh().unwrap();
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
}

fn listed(view: &DatabaseView) -> Vec<String> {
    view.rows()
        .into_iter()
        .filter_map(|row| match row {
            TreeRow::Source(id) => view.source(&id).map(|s| s.name.clone()),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn each_project_lists_its_sources_and_comes_back_to_the_one_it_showed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = ("/work/a", "/work/b");
    let projects = vec![a.to_string(), b.to_string()];
    let window = open(cx, dir.path());
    let (shared, mine) = window
        .update(cx, |view, _, cx| {
            let shared = local_source("shared");
            let mut mine = local_source("mine");
            mine.projects = vec![a.into()];
            view.save_source(shared.clone(), None, cx);
            view.save_source(mine.clone(), None, cx);
            assert_eq!(listed(view), ["shared", "mine"], "unscoped lists all");
            view.set_scope(Some(b.into()), projects.clone(), cx);
            assert_eq!(listed(view), ["shared"]);
            assert_eq!(view.selected.as_ref(), Some(&shared.id));
            view.set_scope(Some(a.into()), projects.clone(), cx);
            assert_eq!(listed(view), ["shared", "mine"]);
            view.select_source(&mine.id, cx);
            let ix = view.active_index().unwrap();
            view.consoles[ix]
                .editor
                .update(cx, |input, cx| input.set_text("select 'kept'".into(), cx));
            // Away and back: the console and its text stay, the selection returns.
            view.set_scope(Some(b.into()), projects.clone(), cx);
            assert_eq!(view.selected.as_ref(), Some(&shared.id));
            assert_eq!(view.console_texts(&mine.id, cx), ["select 'kept'"]);
            view.set_scope(Some(a.into()), projects.clone(), cx);
            assert_eq!(view.selected.as_ref(), Some(&mine.id));
            (shared, mine)
        })
        .unwrap();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let again = open(cx, dir.path());
    again
        .update(cx, |view, _, cx| {
            view.set_scope(Some(b.into()), projects.clone(), cx);
            assert_eq!(view.selected.as_ref(), Some(&shared.id));
            view.set_scope(Some(a.into()), projects.clone(), cx);
            assert_eq!(
                view.selected.as_ref(),
                Some(&mine.id),
                "remembered per project"
            );
            // Given to B only, it leaves A's tree and the selection moves on.
            let mut moved = mine.clone();
            moved.projects = vec![b.into()];
            view.save_source(moved, None, cx);
            assert_eq!(listed(view), ["shared"]);
            assert_eq!(view.selected.as_ref(), Some(&shared.id));
        })
        .unwrap();
}

#[gpui::test]
fn a_new_source_in_a_project_belongs_to_it_and_the_dialog_switches_projects(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = ("/work/a", "/work/b");
    let window = open(cx, dir.path());
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    let assigned = |visual: &mut gpui::VisualTestContext| {
        window
            .update(visual, |view, _, cx| {
                let (dialog, _) = view.dialog.as_ref().unwrap();
                dialog.read(cx).source.projects.clone()
            })
            .unwrap()
    };
    window
        .update(visual, |view, window, cx| {
            view.set_scope(Some(b.into()), vec![a.into(), b.into()], cx);
            view.open_dialog(None, window, cx);
        })
        .unwrap();
    visual.run_until_parked();
    assert_eq!(assigned(visual), [b]);
    let click = |visual: &mut gpui::VisualTestContext, id: &'static str| {
        visual.refresh().unwrap();
        visual.run_until_parked();
        let at = visual.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
        visual.simulate_click(at.center(), Default::default());
        visual.run_until_parked();
    };
    click(visual, "database-project-0");
    assert_eq!(assigned(visual), [b, a]);
    click(visual, "database-project-1");
    assert_eq!(assigned(visual), [a]);
    // The last project stays: none would mean every project.
    click(visual, "database-project-0");
    assert_eq!(assigned(visual), [a]);
    click(visual, "database-all-projects");
    assert!(assigned(visual).is_empty());
    visual.refresh().unwrap();
    visual.run_until_parked();
    assert!(visual.debug_bounds("database-project-0").is_none());
    click(visual, "database-all-projects");
    assert_eq!(assigned(visual), [a]);
}

#[gpui::test]
fn the_new_source_dialog_floats_and_saves_the_password_by_default(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    let edge = |visual: &mut gpui::VisualTestContext| {
        visual.refresh().unwrap();
        visual.run_until_parked();
        visual.debug_bounds("database-main").expect("main")
    };
    let before = edge(visual);
    window
        .update(visual, |view, window, cx| {
            view.open_dialog(None, window, cx)
        })
        .unwrap();
    visual.run_until_parked();
    // The dialog floats over the view; it does not squeeze what is behind it.
    assert_eq!(edge(visual), before);
    let saves = window
        .update(visual, |view, _, cx| {
            let (dialog, _) = view.dialog.as_ref().unwrap();
            dialog.read(cx).source.save_password
        })
        .unwrap();
    assert!(saves, "a new source keeps its password across restarts");
}

fn mongo_source(name: &str, read_only: bool) -> DataSource {
    let mut source = DataSource::new_of(DbKind::MongoDb, name);
    source.database = "shop".into();
    source.read_only = read_only;
    source
}

#[gpui::test]
fn a_mongodb_console_reads_shell_statements_and_guards_writes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(mongo_source("mongo-ro", true), None, cx);
            // A chained statement over several lines is one statement, and
            // `$1` is not a parameter here.
            type_text(
                view,
                "db.users\n  .updateMany({ a: $1 }, { $set: { b: 1 } })\n",
                cx,
            );
        })
        .unwrap();
    window
        .update(cx, |view, _, cx| {
            let source = view.selected.clone().unwrap();
            view.run(&source, 1, false, cx);
            assert!(
                view.pending.is_none(),
                "no parameter dialog in a MongoDB console"
            );
            assert!(!view.consoles[0].running, "nothing was sent");
            let (error, statement) = view.consoles[0].error.clone().unwrap();
            assert!(error.message.contains("read-only"), "{}", error.message);
            assert_eq!(
                statement,
                "db.users\n  .updateMany({ a: $1 }, { $set: { b: 1 } })"
            );
        })
        .unwrap();
    window
        .update(cx, |view, _, cx| {
            view.save_source(mongo_source("mongo-rw", false), None, cx);
            let source = view.selected.clone().unwrap();
            let ix = view
                .consoles
                .iter()
                .position(|c| c.source == source)
                .unwrap();
            let text = "// cleanup\ndb.users.deleteMany({})";
            view.consoles[ix]
                .editor
                .update(cx, |i, cx| i.replace_bytes(0..0, text, text.len(), cx));
        })
        .unwrap();
    window
        .update(cx, |view, _, cx| {
            let source = view.selected.clone().unwrap();
            let id = view.consoles.iter().find(|c| c.source == source).unwrap().id;
            view.run(&source, id, true, cx);
            assert!(
                matches!(&view.pending, Some(Pending::Confirm { reason, .. }) if reason.contains("every document")),
                "deleteMany({{}}) asks first"
            );
            let ix = view.console_index(&source, id).unwrap();
            assert_eq!(view.tab_title(&view.consoles[ix], cx), "cleanup", "a // comment names it");
            view.pending = None;
        })
        .unwrap();
    // Painting a MongoDB console (pills, labels) must not panic.
    cx.refresh().unwrap();
}

#[gpui::test]
fn a_mongodb_source_names_its_tree_pages_and_sent_text_in_its_own_terms(cx: &mut TestAppContext) {
    assert_eq!(
        SchemaFolder::Tables.label_for(DbKind::MongoDb),
        "Collections"
    );
    assert_eq!(SchemaFolder::Tables.label_for(DbKind::Postgres), "Tables");
    assert_eq!(GroupKind::Columns.label_for(DbKind::MongoDb), "Fields");
    assert_eq!(
        GroupKind::Constraints.label_for(DbKind::MongoDb),
        "Validation"
    );
    let paging = Paging {
        schema: "shop".into(),
        table: "orders".into(),
        page: 1,
        sort: Some(("total".into(), true)),
        redis: None,
    };
    assert_eq!(
        page_statement(DbKind::MongoDb, &paging, 100),
        "db.getSiblingDB(\"shop\").orders.find({}).sort({ total: -1 }).skip(100).limit(100)"
    );
    assert_eq!(
        page_statement(DbKind::Postgres, &paging, 100),
        page_sql(&paging, 100)
    );
    assert_eq!(
        table_statement(DbKind::MongoDb, &paging),
        "db.getSiblingDB(\"shop\").orders.find({}).sort({ total: -1 })"
    );

    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(mongo_source("mongo", false), None, cx);
            let id = view.selected.clone().unwrap();
            let origin = Origin {
                path: "/p/seed.js".into(),
                label: "seed.js".into(),
                name: "seed.js".into(),
            };
            view.send_text(&id, &origin, "db.t.insertOne({ a: 1 })", None, cx)
                .unwrap();
            let texts = view.console_texts(&id, cx);
            assert!(
                texts
                    .iter()
                    .any(|t| t.starts_with("// from seed.js\ndb.t.insertOne")),
                "{texts:?}"
            );
        })
        .unwrap();
}

#[gpui::test]
fn agents_statements_land_in_an_agent_console_with_their_result(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            view.save_source(local_source("prod"), None, cx);
            let id = view.selected.clone().unwrap();
            let users = view.consoles.len();
            view.show_agent_statement(&id, "select 1", "db_query", Some(sample()), None, cx);
            view.show_agent_statement(
                &id,
                "select oops",
                "db_query",
                None,
                Some("syntax error".into()),
                cx,
            );
            // One Agent console, beside the user's own, which stays in front.
            assert_eq!(view.consoles.len(), users + 1);
            let agent = view
                .consoles
                .iter()
                .find(|c| c.name.as_deref() == Some("Agent"))
                .expect("an Agent console");
            let text = agent.editor.read(cx).content.to_string();
            assert!(
                text.contains("-- db_query")
                    && text.contains("select 1;")
                    && text.contains("select oops;"),
                "{text}"
            );
            assert_eq!(agent.result.as_ref().map(|r| r.rows.len()), Some(2));
            assert_eq!(
                agent.error.as_ref().map(|e| e.0.message.as_str()),
                Some("syntax error")
            );
            assert_ne!(view.active.get(&id), Some(&agent.id));
        })
        .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn imported_sources_are_saved_with_their_passwords_and_agent_access_changes(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            let mut found = local_source("db_prod");
            found.port = 5599;
            found.tunnel = Some(socode_core::db::Tunnel {
                kind: socode_core::db::TunnelKind::AlloyDb,
                instance: "projects/p/locations/r/clusters/c/instances/i".into(),
                public_ip: true,
                ..Default::default()
            });
            let id = found.id.clone();
            assert_eq!(view.import(vec![(found, None)], cx), 1);
            assert_eq!(view.link_state(&id), LinkState::Idle);
            view.set_mcp_access(&id, socode_core::db::AgentAccess::Write, cx);
            let saved = DataSourceStore::new(dir.path()).load();
            assert_eq!(saved.len(), 1);
            assert_eq!(saved[0].mcp, socode_core::db::McpAccess::Write);
            // Writes ask first unless "never ask" is picked.
            assert!(!saved[0].mcp_write_unasked);
            view.set_mcp_access(&id, socode_core::db::AgentAccess::WriteUnasked, cx);
            let saved = DataSourceStore::new(dir.path()).load();
            assert_eq!(saved[0].mcp, socode_core::db::McpAccess::Write);
            assert!(saved[0].mcp_write_unasked);
            assert_eq!(
                saved[0].tunnel.as_ref().unwrap().instance,
                "projects/p/locations/r/clusters/c/instances/i"
            );
        })
        .unwrap();
}

#[gpui::test]
fn a_closed_tunnel_is_asked_about_before_it_opens(cx: &mut TestAppContext) {
    // Accepting connects for real (and fails) on the database runtime's
    // threads, which wake this test's tasks from outside the scheduler.
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            // Nothing listens on port 1, so the connect fails without a server.
            let mut source = local_source("a");
            source.port = 1;
            view.save_source(source, None, cx);
            let source = view.selected.clone().unwrap();
            // Declining folds the source back up and connects nothing.
            view.expanded.insert(format!("s:{source}"));
            view.confirm_tunnel = Some(source.clone());
            view.answer_tunnel(false, cx);
            assert!(view.confirm_tunnel.is_none());
            assert!(!view.expanded.contains(&format!("s:{source}")));
            assert!(!view.nodes.contains_key(&source));
            // Accepting connects (which opens the tunnel).
            view.expanded.insert(format!("s:{source}"));
            view.confirm_tunnel = Some(source.clone());
            view.answer_tunnel(true, cx);
            assert!(view.confirm_tunnel.is_none());
            assert!(view.nodes.contains_key(&source));
        })
        .unwrap();
    cx.refresh().unwrap();
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
}

#[gpui::test]
fn a_redis_source_lists_databases_folders_and_keys(cx: &mut TestAppContext) {
    use socode_core::db::redis::{Database, KeyInfo};
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, window, cx| {
            view.save_source(DataSource::new_of(DbKind::Redis, "cache"), None, cx);
            let id = view.selected.clone().unwrap();
            // Connected, as `connect_source` leaves it, without a server.
            view.nodes.insert(
                id.clone(),
                SourceNode {
                    conn: None,
                    link: Link::Ready,
                    schemas: Some(Vec::new()),
                },
            );
            view.set_redis_dbs(
                &id,
                vec![
                    Database {
                        index: 0,
                        keys: 40,
                        expires: 1,
                    },
                    Database {
                        index: 1,
                        keys: 0,
                        expires: 0,
                    },
                    Database {
                        index: 5,
                        keys: 2,
                        expires: 0,
                    },
                ],
            );
            let key = |name: &str, kind: &str, ttl_ms: i64| KeyInfo {
                raw: name.as_bytes().to_vec(),
                name: name.into(),
                kind: kind.into(),
                ttl_ms,
            };
            let db0 = view
                .redis
                .get_mut(&id)
                .unwrap()
                .dbs
                .iter_mut()
                .find(|d| d.index == 0)
                .unwrap();
            db0.keys = vec![
                key("user:2:name", "string", -1),
                key("user:1", "hash", -1),
                key("plain", "list", 7_200_000),
            ];
            db0.tree = redis::build_tree(&db0.keys, ":");
            db0.scanned = true;
            // The scan stopped early: more keys remain.
            db0.cursor = 17;
            view.expanded.insert(format!("s:{id}"));

            let shown = |view: &DatabaseView| -> Vec<(String, Option<String>)> {
                view.rows()
                    .iter()
                    .filter(|r| r.is_redis())
                    .map(|r| {
                        let (_, _, _, label, detail, _) = view.redis_row_parts(r);
                        (label, detail)
                    })
                    .collect()
            };
            // The empty db1 is hidden; db0 and db5 show their counts.
            let rows = shown(view);
            let labels: Vec<&str> = rows.iter().map(|(l, _)| l.as_str()).collect();
            assert_eq!(labels, ["Server", "db0", "db5"]);
            assert_eq!(rows[1].1.as_deref(), Some("3 of 40"));

            let row = |view: &DatabaseView, label: &str| {
                view.rows()
                    .into_iter()
                    .find(|r| r.is_redis() && view.redis_row_parts(r).3 == label)
                    .unwrap()
            };
            let db = row(view, "db0");
            view.click_row(&db, 1, window, cx);
            let labels: Vec<String> = shown(view).into_iter().map(|(l, _)| l).collect();
            assert_eq!(
                labels,
                ["Server", "db0", "user", "plain", "Load more keys", "db5"]
            );
            assert_eq!(
                shown(view)
                    .iter()
                    .find(|(l, _)| l == "plain")
                    .unwrap()
                    .1
                    .as_deref(),
                Some("list · 2h")
            );
            let user = row(view, "user");
            view.click_row(&user, 1, window, cx);
            let labels: Vec<String> = shown(view).into_iter().map(|(l, _)| l).collect();
            assert_eq!(
                labels,
                [
                    "Server",
                    "db0",
                    "user",
                    "2",
                    "1",
                    "plain",
                    "Load more keys",
                    "db5"
                ]
            );
            let server = row(view, "Server");
            view.click_row(&server, 1, window, cx);
            assert!(shown(view).iter().any(|(l, _)| l == "Slow log"));
            // Menus: a key offers its edits only when the source writes.
            let plain = row(view, "plain");
            let ids = |items: Vec<MenuItem>| -> Vec<String> {
                items
                    .into_iter()
                    .filter_map(|i| match i {
                        MenuItem::Action(a) => Some(a.id.to_string()),
                        _ => None,
                    })
                    .collect()
            };
            let read_only = ids(view.redis_menu(&plain));
            assert!(read_only.contains(&"redis-copy-key".to_owned()));
            assert!(!read_only.contains(&"redis-delete".to_owned()));
            view.sources[0].read_only = false;
            let writable = ids(view.redis_menu(&plain));
            assert!(writable.contains(&"redis-delete".to_owned()));
            assert!(writable.contains(&"redis-ttl".to_owned()));
        })
        .unwrap();
    cx.refresh().unwrap();
}

#[test]
fn a_redis_key_page_reads_its_slice() {
    let paging = Paging {
        schema: "db3".into(),
        table: "queue".into(),
        page: 2,
        sort: None,
        redis: Some(redis::KeyPage {
            db: 3,
            raw: b"queue".to_vec(),
            kind: "list".into(),
            length: Some(5000),
        }),
    };
    assert_eq!(
        page_statement(DbKind::Redis, &paging, 500),
        "SELECT 3\nLRANGE queue 1000 1499"
    );
    assert_eq!(
        table_statement(DbKind::Redis, &paging),
        "SELECT 3\nLRANGE queue 0 -1"
    );
}

#[gpui::test]
fn a_production_redis_source_wants_a_sweeping_command_typed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(cx, dir.path());
    window
        .update(cx, |view, _, cx| {
            let mut source = DataSource::new_of(DbKind::Redis, "prod cache");
            // Nothing listens on port 1: nothing could ever reach a server.
            source.port = 1;
            source.read_only = false;
            source.production = true;
            view.save_source(source, None, cx);
            let ix = view.active_index().unwrap();
            let (src, id) = (view.consoles[ix].source.clone(), view.consoles[ix].id);
            view.consoles[ix]
                .editor
                .update(cx, |input, cx| input.set_text("FLUSHDB".into(), cx));
            view.run(&src, id, false, cx);
            let expect = match &view.pending {
                Some(Pending::Confirm { expect, .. }) => expect.clone(),
                _ => panic!("FLUSHDB asks first"),
            };
            assert_eq!(expect.as_deref(), Some("FLUSHDB"));
            // Not typed, or typed wrong: it stays a question.
            view.confirm_run(cx);
            assert!(view.pending.is_some());
            view.confirm_input
                .update(cx, |input, cx| input.set_text("flush".into(), cx));
            view.confirm_run(cx);
            assert!(view.pending.is_some());
            assert!(!view.consoles[ix].running);
        })
        .unwrap();
    cx.refresh().unwrap();
}
