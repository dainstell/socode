//! The Start dialog against the seeded board cache (no token, so the saved
//! card stands in for monday.com): the prefill from the remembered choices,
//! the live branch preview and its validation, Start disabled while the
//! choices do not hold, the chat target, Escape and "Continue there"; and
//! the pure parts (which Git step a plan asks for, which project binds a
//! board).
use super::*;
use crate::sprint_board::tests::{Seeded, seed};
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use socode_core::integrations::{
    sprint::SprintSource,
    start::{PeopleChange, StatusChange},
};
use std::{cell::RefCell, rc::Rc};

fn setup(seeded: &Seeded, chats: Vec<OpenChat>) -> Setup {
    let project = seeded.project_dir().to_string_lossy().into_owned();
    Setup {
        seed: Seed {
            provider: Provider::Monday,
            item_id: "1".into(),
            board_id: "201".into(),
            title: "Fix login redirect".into(),
            card: None,
            sprint: None,
            project: None,
        },
        data_dir: Some(seeded.data_dir()),
        projects: vec![project.clone()],
        active: "/elsewhere".into(),
        chats: HashMap::from([(project, chats)]),
        existing: None,
    }
}

type Events = Rc<RefCell<Vec<String>>>;

fn open(
    cx: &mut TestAppContext,
    setup: Setup,
) -> (WindowHandle<StartDialog>, VisualTestContext, Events) {
    cx.update(|cx| {
        crate::input::bind(cx);
        crate::popover::bind(cx);
        cx.set_reduce_motion(true);
    });
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| {
            cx.new(|cx| StartDialog::new(setup, cx))
        })
        .unwrap()
    });
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(px(1200.), px(1000.)));
    let events: Events = Rc::default();
    let seen = events.clone();
    window
        .update(&mut visual, |dialog, window, cx| {
            let me = cx.entity();
            window.focus(&dialog.initial_focus(cx), cx);
            cx.subscribe(&me, move |_, _, event: &DialogEvent, _| {
                seen.borrow_mut().push(match event {
                    DialogEvent::Start(launch) => format!(
                        "start {} {:?}",
                        launch.plan.branch.clone().unwrap_or_default(),
                        launch.chat
                    ),
                    DialogEvent::Continue(id) => format!("continue {id}"),
                    DialogEvent::Cancel => "cancel".into(),
                })
            })
            .detach();
        })
        .unwrap();
    visual.run_until_parked();
    visual.refresh().unwrap();
    (window, visual, events)
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is shown"));
    visual.simulate_click(bounds.center(), Default::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
}

fn type_name(window: WindowHandle<StartDialog>, visual: &mut VisualTestContext, text: &str) {
    let text = text.to_owned();
    window
        .update(visual, |dialog, _, cx| {
            dialog.name.update(cx, |input, cx| input.set_text(text, cx))
        })
        .unwrap();
    visual.run_until_parked();
    visual.refresh().unwrap();
}

#[gpui::test]
fn the_dialog_prefills_from_the_saved_card_and_the_remembered_choices(cx: &mut TestAppContext) {
    let seeded = seed();
    StartPrefs {
        name_prefix: "YCY/NewFeature".into(),
        worktree: true,
        assign_me: true,
        ..Default::default()
    }
    .save(&seeded.data_dir())
    .unwrap();
    let (window, mut visual, _) = open(cx, setup(&seeded, Vec::new()));
    let project = seeded.project_dir().to_string_lossy().into_owned();
    window
        .update(&mut visual, |dialog, _, cx| {
            // The open project whose binding names the board, not the active one.
            assert_eq!(dialog.project, project);
            assert_eq!(
                dialog.name.read(cx).content.as_str(),
                "YCY/NewFeature/FixLoginRedirect"
            );
            assert_eq!(dialog.choices.chat, ChatTarget::NewChat);
            assert!(dialog.choices.new_branch && dialog.choices.append_id);
            let (name, valid) = dialog.preview();
            assert_eq!(name, "YCY/NewFeature/FixLoginRedirect/#1");
            assert!(valid.is_ok());
            // Not a repository: no branch, so no worktree either.
            assert!(!dialog.effective_choices().new_branch);
            assert!(!dialog.effective_choices().worktree);
            let plan = dialog.validate().expect("a plan");
            assert_eq!(plan.branch, None);
            assert_eq!(
                plan.set_status,
                Some(StatusChange {
                    column: "status".into(),
                    label: "Working on it".into(),
                })
            );
            // The user is already on the card.
            assert_eq!(plan.assign, None::<PeopleChange>);
            assert!(plan.prompt.contains("Fix login redirect"));
        })
        .unwrap();
    for selector in [
        "start-dialog",
        "start-dialog-card",
        "start-dialog-title",
        "start-dialog-project",
        "start-dialog-new-chat",
        "start-dialog-open-chat",
        "start-dialog-new-branch",
        "start-dialog-in-progress",
        "start-dialog-assign",
        "start-dialog-update",
        "start-dialog-start",
    ] {
        assert!(visual.debug_bounds(selector).is_some(), "{selector}");
    }
}

#[gpui::test]
fn the_preview_follows_the_name_and_an_invalid_name_disables_start(cx: &mut TestAppContext) {
    let seeded = seed();
    git_repo(&seeded.project_dir());
    let (window, mut visual, events) = open(cx, setup(&seeded, Vec::new()));
    window
        .update(&mut visual, |dialog, _, _| {
            assert!(dialog.effective_choices().new_branch, "a repository");
            assert_eq!(dialog.choices.base.as_deref(), Some("main"));
        })
        .unwrap();
    for selector in [
        "start-dialog-base",
        "start-dialog-name",
        "start-dialog-append-id",
        "start-dialog-preview",
        "start-dialog-worktree",
    ] {
        assert!(visual.debug_bounds(selector).is_some(), "{selector}");
    }
    assert!(visual.debug_bounds("start-dialog-folder").is_none());

    type_name(window, &mut visual, "bad name");
    window
        .update(&mut visual, |dialog, _, _| {
            assert!(dialog.preview().1.is_err());
            assert!(!dialog.can_start());
        })
        .unwrap();
    assert!(visual.debug_bounds("start-dialog-name-error").is_some());
    click(&mut visual, "start-dialog-start");
    assert!(events.borrow().is_empty(), "Start is disabled");

    type_name(window, &mut visual, "YCY/Login/mssp");
    assert!(visual.debug_bounds("start-dialog-name-error").is_none());
    click(&mut visual, "start-dialog-worktree");
    assert!(visual.debug_bounds("start-dialog-folder").is_some());
    window
        .update(&mut visual, |dialog, _, _| {
            assert_eq!(dialog.preview().0, "YCY/Login/mssp/#1");
            let plan = dialog.validate().unwrap();
            assert_eq!(
                git_step(&plan),
                GitStep::Worktree {
                    folder: "YCY-Login-mssp-1".into(),
                    branch: "YCY/Login/mssp/#1".into(),
                    base: Some("main".into()),
                }
            );
        })
        .unwrap();
    // Without the id the name is as typed.
    click(&mut visual, "start-dialog-append-id");
    window
        .update(&mut visual, |dialog, _, _| {
            assert_eq!(dialog.preview().0, "YCY/Login/mssp")
        })
        .unwrap();
    click(&mut visual, "start-dialog-append-id");
    click(&mut visual, "start-dialog-start");
    assert_eq!(*events.borrow(), ["start YCY/Login/mssp/#1 None"]);
}

#[gpui::test]
fn adding_to_an_open_chat_picks_the_newest_and_escape_cancels(cx: &mut TestAppContext) {
    let seeded = seed();
    let chats = vec![
        OpenChat {
            id: 41,
            title: "Refactor auth".into(),
        },
        OpenChat {
            id: 12,
            title: "Older".into(),
        },
    ];
    let (window, mut visual, events) = open(cx, setup(&seeded, chats));
    assert!(visual.debug_bounds("start-dialog-chat").is_none());
    click(&mut visual, "start-dialog-open-chat");
    assert!(visual.debug_bounds("start-dialog-chat").is_some());
    window
        .update(&mut visual, |dialog, _, _| {
            assert_eq!(dialog.choices.chat, ChatTarget::OpenChat);
            assert_eq!(dialog.chat, Some(41));
            dialog.chat = None;
            assert!(!dialog.can_start(), "a chat must be chosen");
            dialog.chat = Some(12);
        })
        .unwrap();
    click(&mut visual, "start-dialog-start");
    assert_eq!(*events.borrow(), ["start  Some(12)"]);
    // Focus left with the branch field (no repository); the shell puts it back.
    window
        .update(&mut visual, |dialog, window, cx| {
            if let Some(focus) = dialog.lost_focus(window, cx) {
                window.focus(&focus, cx);
            }
        })
        .unwrap();
    visual.simulate_keystrokes("escape");
    assert_eq!(events.borrow().last().unwrap(), "cancel");
}

#[gpui::test]
fn a_card_already_started_offers_to_continue_there(cx: &mut TestAppContext) {
    let seeded = seed();
    let mut setup = setup(&seeded, Vec::new());
    setup.existing = Some((9, Some("YCY/Login/#1".into())));
    let (_, mut visual, events) = open(cx, setup);
    assert!(visual.debug_bounds("start-dialog-existing").is_some());
    click(&mut visual, "start-dialog-continue");
    assert_eq!(*events.borrow(), ["continue 9"]);
}

/// A repository on `main` with one commit, in a temporary folder.
pub(crate) fn git_repo(dir: &Path) {
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
        &["commit", "-q", "--allow-empty", "-m", "init"],
    ] {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }
}

fn plan(branch: Option<&str>, folder: Option<&str>) -> StartPlan {
    StartPlan {
        provider: Provider::Monday,
        item_id: "1".into(),
        board_id: "201".into(),
        chat: ChatTarget::NewChat,
        branch: branch.map(Into::into),
        base: Some("origin/main".into()),
        worktree_folder: folder.map(Into::into),
        set_status: None,
        assign: None,
        update: None,
        prompt: String::new(),
        prefs: StartPrefs::default(),
    }
}

#[test]
fn a_plan_asks_for_a_worktree_a_branch_or_nothing() {
    assert_eq!(
        git_step(&plan(Some("A/#1"), Some("A-1"))),
        GitStep::Worktree {
            folder: "A-1".into(),
            branch: "A/#1".into(),
            base: Some("origin/main".into()),
        }
    );
    assert_eq!(
        git_step(&plan(Some("A/#1"), None)),
        GitStep::Branch {
            name: "A/#1".into(),
            base: Some("origin/main".into()),
        }
    );
    assert_eq!(git_step(&plan(None, None)), GitStep::None);
}

#[test]
fn the_project_binding_the_board_is_where_a_card_starts() {
    let mut binding = TrackerBinding {
        board: "201".into(),
        extra_boards: vec!["400".into()],
        ..Default::default()
    };
    assert!(binding.works_from("201"));
    assert!(binding.works_from("400"));
    assert!(!binding.works_from("300"));
    binding.sprint_source = Some(SprintSource::BoardPerSprint {
        boards: vec!["200".into()],
        workspace: None,
        backlog_board: Some("300".into()),
    });
    assert!(binding.works_from("200") && binding.works_from("300"));
    binding.sprint_source = Some(SprintSource::DevBoards {
        sprints_board: "10".into(),
        tasks_board: "11".into(),
        sprint_column: "sprint".into(),
    });
    assert!(binding.works_from("11") && !binding.works_from("300"));

    assert_eq!(pick_project(Some("/a"), Some("/b"), "/c"), "/a");
    assert_eq!(pick_project(None, Some("/b"), "/c"), "/b");
    assert_eq!(pick_project(None, Some(""), "/c"), "/c");
}
