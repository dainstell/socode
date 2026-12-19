//! The onboarding view on its own: its steps and what Done would apply.
use super::*;
use gpui::{
    Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowHandle, WindowOptions, point,
    size,
};
use socode_core::db::source::{DataSource, DbKind};
use socode_core::project_scan::{FoundDatabase, Scan};

const PROJECT: &str = "/work/shop";

fn window(mode: Mode, cx: &mut TestAppContext) -> WindowHandle<OnboardingView> {
    let window = cx.update(|cx| {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1200.), px(860.)),
                ))),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    OnboardingView::new(
                        Setting {
                            mode,
                            saved: Saved {
                                prefs: crate::settings::Preferences::fresh_install(),
                                projects: vec![PROJECT.into()],
                                browser: true,
                                ..Saved::default()
                            },
                            data_dir: None,
                            home: PathBuf::from("/nowhere"),
                            recent: Vec::new(),
                            discover: false,
                        },
                        cx,
                    )
                })
            },
        )
        .unwrap()
    });
    cx.run_until_parked();
    window
}

/// A database found in the project's `.env` without its password.
fn found_without_password() -> FoundDatabase {
    let mut source = DataSource::new_of(DbKind::MongoDb, "analytics");
    source.host = "localhost".into();
    source.database = "analytics".into();
    source.user = "app".into();
    FoundDatabase {
        source,
        password: None,
        origin: "api/.env.local - MONGO_URL".into(),
        missing: vec![Missing::Password],
    }
}

#[gpui::test]
fn onboard_database_with_a_missing_password_opens_only_its_fix_fields(cx: &mut TestAppContext) {
    let window = window(Mode::Project(PROJECT.into()), cx);
    window
        .update(cx, |view, _, cx| {
            assert_eq!(view.step(), Step::Setup);
            view.set_scan(
                PROJECT,
                Scan {
                    databases: vec![found_without_password()],
                    ..Scan::default()
                },
                cx,
            );
        })
        .unwrap();
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    let mark = visual
        .debug_bounds("onboard-db-missing-0")
        .expect("the orange mark names what is missing");
    assert!(visual.debug_bounds("onboard-fix").is_none());
    visual.simulate_click(mark.center(), Default::default());
    visual.run_until_parked();
    assert!(visual.debug_bounds("onboard-fix").is_some());
    assert!(visual.debug_bounds("onboard-fix-password").is_some());
    for other in ["onboard-fix-database", "onboard-fix-user"] {
        assert!(visual.debug_bounds(other).is_none(), "{other}");
    }
    assert!(visual.debug_bounds("onboard-fix-test").is_some());
    // Typing the password and Done fills the source in.
    window
        .update(visual, |view, _, cx| {
            let input = view.fix.as_ref().unwrap().fields[0].1.clone();
            input.update(cx, |input, cx| input.set_text("s3cret".into(), cx));
            view.apply_fix(cx);
            let pick = &view.draft.setups[PROJECT].databases[0];
            assert!(pick.found.missing.is_empty());
            let changes = view.changes();
            match changes.as_slice() {
                [
                    Change::AddDatabase {
                        source,
                        password,
                        project,
                        ..
                    },
                ] => {
                    assert_eq!(project, PROJECT);
                    assert_eq!(password.as_deref(), Some("s3cret"));
                    // Passwords always go to the Keychain.
                    assert!(source.save_password);
                    assert_eq!(source.projects, [PROJECT]);
                }
                other => panic!("{other:?}"),
            }
        })
        .unwrap();
    visual.run_until_parked();
    assert!(visual.debug_bounds("onboard-fix").is_none());
    assert!(visual.debug_bounds("onboard-db-missing-0").is_none());
}

#[gpui::test]
fn onboard_every_step_draws_and_back_and_skip_move_along(cx: &mut TestAppContext) {
    let window = window(Mode::First, cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    // Welcome fills the card: its way in, and no step rail beside it.
    assert!(visual.debug_bounds("onboard-start").is_some());
    assert!(visual.debug_bounds("onboard-step-welcome").is_none());
    for step in Step::ALL {
        window
            .update(visual, |view, _, cx| view.go(step, cx))
            .unwrap();
        visual.run_until_parked();
        let selector = match step {
            Step::Welcome => "onboard-start",
            Step::Appearance => "onboard-step-appearance",
            Step::Agents => "onboard-step-agents",
            Step::Performance => "onboard-step-performance",
            Step::Projects => "onboard-step-projects",
            Step::Setup => "onboard-step-setup",
            Step::Connections => "onboard-step-connections",
            Step::Layout => "onboard-step-layout",
            Step::Done => "onboard-step-done",
        };
        assert!(visual.debug_bounds(selector).is_some(), "{selector}");
    }
    window
        .update(visual, |view, _, cx| {
            view.go(Step::Agents, cx);
            view.back(cx);
            assert_eq!(view.step(), Step::Appearance);
            view.next(cx);
            view.next(cx);
            assert_eq!(view.step(), Step::Performance);
            view.next(cx);
            assert_eq!(view.step(), Step::Projects);
        })
        .unwrap();
}

#[gpui::test]
fn onboard_performance_choices_are_clicked_into_changes(cx: &mut TestAppContext) {
    let window = window(Mode::Again, cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |view, _, cx| view.go(Step::Performance, cx))
        .unwrap();
    visual.run_until_parked();
    assert!(visual.debug_bounds("onboard-step-performance").is_some());
    for selector in [
        "onboard-idle-agents-choice-10",
        "onboard-idle-timeout-choice-0",
    ] {
        let bounds = visual.debug_bounds(selector).expect(selector);
        visual.simulate_click(bounds.center(), Default::default());
        visual.run_until_parked();
    }
    window
        .update(visual, |view, _, _| {
            assert_eq!(
                view.changes(),
                [Change::IdleAgents(10), Change::IdleTimeout(0)]
            );
        })
        .unwrap();
}

#[gpui::test]
fn onboard_layout_choices_become_changes(cx: &mut TestAppContext) {
    let window = window(Mode::Again, cx);
    window
        .update(cx, |view, _, cx| {
            assert!(view.changes().is_empty(), "{:?}", view.changes());
            view.draft
                .set_place("redis", crate::settings::SidebarPlace::Top);
            view.draft.browser = false;
            view.go(Step::Layout, cx);
            assert_eq!(
                view.changes(),
                [
                    Change::Place {
                        app: "redis".into(),
                        to: crate::settings::SidebarPlace::Top
                    },
                    Change::Browser(false)
                ]
            );
        })
        .unwrap();
}
