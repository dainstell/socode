mod accounts;
mod actions;
mod app_commands;
mod app_views;
mod archive;
mod automation_runs;
mod browse_copilot;
mod browse_little;
mod browse_media;
mod browse_organize;
mod browse_peek;
mod browse_split;
mod browse_users;
mod browse_watch;
pub(crate) mod browser_agent;
mod browser_audio;
pub(crate) mod browser_extensions;
mod browser_grab;
mod browser_history;
mod browser_lifecycle;
pub(crate) mod browser_links;
mod browser_panes;
mod browser_presence;
mod chats;
mod chats_import;
#[cfg(test)]
mod chats_tests;
mod classic_sidebar;
#[cfg(test)]
mod classic_surface_tests;
mod classic_surfaces;
mod clone;
#[cfg(test)]
#[path = "code_insight/shell_tests.rs"]
mod code_insight_tests;
#[cfg(feature = "selftest")]
mod code_selftest;
mod code_shell;
#[cfg(test)]
mod code_shell_tests;
mod command_bar;
mod connect_session;
mod database_ask;
mod database_footer;
mod database_send;
mod empty_workspace;
// The mobile emulator's hub and tool jobs (P2), and its panes (P5).
pub(crate) mod emulator_agent;
mod emulator_panes;
#[cfg(feature = "selftest")]
mod emulator_selftest;
mod everywhere;
mod file_panes;
mod fork_session;
mod group_strip;
mod harness_footer;
mod idle_agents;
#[cfg(test)]
mod image_lightbox_tests;
mod image_notes;
mod keep_awake;
mod layout;
mod live_agents;
mod memory_sources;
pub(crate) mod modes;
mod modes_ui;
mod mono_panes;
pub(crate) mod monos;
mod new_chat_choice;
pub(crate) use new_chat_choice::resolve as resolve_new_chat_choice;
#[cfg(test)]
mod new_chat_choice_tests;
mod notifications;
mod onboard;
mod orchestration;
mod overlay_window;
mod picker_preferences;
mod pinned_tabs;
mod plugin_agents;
mod plugin_terminals;
mod plugin_usage;
mod plugin_worktrees;
mod pr_conflicts;
mod project_rail;
mod project_rail_drag;
mod project_rail_subagents;
mod project_rail_tree;
mod project_rail_worktrees;
mod project_removal;
mod project_settings;
mod project_sleep;
mod quick_composer;
mod rails;
mod remote_control;
mod resume_session;
#[cfg(test)]
mod scratches_tests;
mod search;
mod session_close;
mod session_filters;
mod session_folders;
mod session_groups;
mod session_loading;
mod session_preview;
mod session_shortcuts;
mod settings;
mod settings_dialog;
mod shortcuts;
mod sidebar_list;
mod sidebar_peek;
mod site_controls;
mod space_reorder;
mod sprint_mode;
mod start_card;
mod tab_router;
mod tab_switcher;
mod tool_bar;
use tab_router::OpenIn;
mod terminal_dock;
mod terminal_panes;
mod terminal_setup;
use terminal_panes::terminal_drag_ghost;
mod title_tabs;
mod usage_counts;
mod view_panes;
mod whats_new;
pub(crate) use whats_new::{FeatureTour, WhatsNew};
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod window_chrome;
mod worktree_create;
pub(crate) use worktree_create::SetupChoice;
mod worktree_app;
mod worktree_delete;
mod worktree_dialog;
pub(crate) use worktree_app::{AppReply, WorktreeCall};
mod worktree_merge;
mod worktrees;

use crate::{
    conversation::{Conversation, SessionChanged},
    input,
    memory_panel::MemoryPanel,
    notes::Notes,
    pane_layout::{Edge, LayoutLeaf, Rect, SplitDir},
    pane_motion::PaneSlide,
    pickers::{ProjectPicked, ProjectPicker},
    popover::{
        Align, Anchor, AnchorSlot, Flyout, Menu, MenuAction, MenuEvent, MenuItem, MenuStyle, Side,
        menu_popover, popover,
    },
    response_actions::Transfer,
    right_panel::{PanelEvent, RightPanel},
    runtime::{Database, locked},
    session_mark::{SessionMark, State as MarkState},
    tab_tile::{Face, TAB_TILE, TAB_TILE_GAP},
    terminal::{Terminal, TerminalEvent},
    theme::*,
    usage_footer::UsageFooter,
    workspace::{DockSide, TitleTab, VisitHistory, Workspace, project_name},
};
use gpui::{
    AnyElement, App, Bounds, BoxShadow, ClipboardItem, Context, CursorStyle, DispatchPhase, Entity,
    FocusHandle, Focusable, FontWeight, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathPromptOptions, Pixels, Point, Role, ScrollHandle, SharedString,
    StyleRefinement, Subscription, Window, WindowControlArea, actions, canvas, div, prelude::*, px,
    rgb, rgba,
};
use group_strip::GroupDrop;
use session_groups::local_reminder_label;
use socode_core::{provider::Kind, scm::UpdateMethod, store::Session};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

actions!(
    workspace,
    [
        NewCodex,
        NewClaude,
        OpenProject,
        CloneRepository,
        CloseTab,
        CloseAllTabs,
        ArchiveSession,
        ShowArchive,
        VisitBack,
        VisitForward,
        DismissMenu,
        NextTab,
        PreviousTab,
        CycleNextTab,
        CyclePreviousTab,
        ToggleSidebar,
        FocusSearch,
        SearchFiles,
        ReplaceInFiles,
        FocusNext,
        FocusPrevious,
        CloseOtherTabs,
        PreviousSession,
        NextSession,
        PreviousSessionInTab,
        NextSessionInTab,
        PreviousProject,
        NextProject,
        MoveProjectBack,
        MoveProjectForward,
        SleepProject,
        SleepOtherProjects,
        SwitchModel,
        ToggleRightPanel,
        SplitRight,
        SplitDown,
        FocusPaneLeft,
        FocusPaneRight,
        FocusPaneUp,
        FocusPaneDown,
        ToggleTerminal,
        NewTerminal,
        NewBrowser,
        NewMobileEmulator,
        SplitTerminal,
        OpenSettings,
        GoToFile,
        OpenCommandPalette,
        SearchEverywhere,
        FindInFiles,
        SearchAgents,
        SwitchProject,
        OpenInbox,
        OpenNotes,
        OpenSprintBoard,
        ToggleMySprint,
        RefreshSprint,
        GitCommit,
        GitNewPullRequest,
        GitUpdate,
        GitUpdateRebase,
        GitFetch,
        GitPull,
        GitPush,
        GitBranches,
        GitMerge,
        GitStash,
        GitUnstash,
        MinimizeWindow,
        ZoomWindow,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        Reload,
        SidebarAppearance,
        ReopenClosedTab,
        About
    ]
);

#[derive(Clone, Copy)]
enum ChromeKind {
    Sidebar,
    Projects,
}
struct Chrome {
    owner: gpui::WeakEntity<Shell>,
    kind: ChromeKind,
    renders: usize,
}
impl Render for Chrome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let kind = self.kind;
        self.owner
            .update(cx, |shell, cx| match kind {
                ChromeKind::Sidebar => {
                    let sidebar = shell.sidebar(cx);
                    if shell.spaces_nudge.is_some() || shell.classic_tabs.animating() {
                        window.request_animation_frame();
                    }
                    sidebar
                }
                ChromeKind::Projects => {
                    let rail = shell.project_rail(cx);
                    if shell.project_rail_animating() {
                        window.request_animation_frame();
                    }
                    rail
                }
            })
            .unwrap_or_else(|_| div().into_any())
    }
}

/// `Tab: Activate 1–8` with the slot, or `Tab: Activate Last` with -1.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = workspace, no_json)]
pub(crate) struct ActivateTab(pub isize);

/// The workspace's keys, after TitleBar/App's `tabCommand` and the settings
/// keybinding table: tabs, history, sessions, projects and the sidebar.
pub(crate) fn bind_keys(cx: &mut App) {
    session_groups::bind(cx);
    crate::sprint_board::bind(cx);
    crate::settings::bind(cx);
    session_folders::bind(cx);
    crate::browser::bind(cx);
    crate::database::bind(cx);
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    // Scoped to the shell, so the focused composer, menus and pickers outrank
    // these: GPUI ranks an unscoped binding above every context.
    let context = Some("Workspace");
    cx.bind_keys([
        KeyBinding::new(&format!("{modifier}-n"), NewCodex, context),
        KeyBinding::new(&format!("{modifier}-t"), NewCodex, context),
        KeyBinding::new(&format!("{modifier}-shift-n"), NewClaude, context),
        KeyBinding::new(&format!("{modifier}-o"), OpenProject, context),
        // ⌘P runs commands; searching anything is ⇧⇧ (or ⌘K).
        KeyBinding::new(&format!("{modifier}-p"), OpenCommandPalette, context),
        KeyBinding::new(&format!("{modifier}-shift-p"), OpenCommandPalette, context),
        KeyBinding::new(&format!("{modifier}-,"), OpenSettings, context),
        KeyBinding::new(&format!("{modifier}-alt-k"), GitCommit, context),
        KeyBinding::new(&format!("{modifier}-alt-u"), GitUpdate, context),
        KeyBinding::new(&format!("{modifier}-w"), CloseTab, context),
        KeyBinding::new(&format!("{modifier}-shift-w"), CloseAllTabs, context),
        KeyBinding::new(&format!("{modifier}-shift-t"), ReopenClosedTab, context),
        KeyBinding::new(
            &format!("{modifier}-y"),
            crate::browser::history_view::ShowBrowserHistory,
            context,
        ),
        KeyBinding::new(
            &format!("{modifier}-shift-a"),
            ArchiveSession,
            Some("Session > (Composer || TranscriptSelection) && !CodeEditor && !Completion && !PopoverMenu && !Prompt"),
        ),
        KeyBinding::new(&format!("{modifier}-["), VisitBack, context),
        KeyBinding::new(&format!("{modifier}-]"), VisitForward, context),
        KeyBinding::new("escape", DismissMenu, context),
        KeyBinding::new(&format!("{modifier}-b"), ToggleSidebar, context),
        KeyBinding::new(&format!("{modifier}-k"), SearchEverywhere, context),
        // Find in files is Search Everywhere on its Content tab; the Explorer's
        // search panel is in the menu and the palette, without a key.
        KeyBinding::new(&format!("{modifier}-shift-f"), FindInFiles, context),
        KeyBinding::new(&format!("{modifier}-alt-t"), CloseOtherTabs, context),
        KeyBinding::new(&format!("{modifier}-shift-]"), NextTab, context),
        KeyBinding::new(&format!("{modifier}-}}"), NextTab, context),
        KeyBinding::new(&format!("{modifier}-shift-["), PreviousTab, context),
        KeyBinding::new(&format!("{modifier}-{{"), PreviousTab, context),
        KeyBinding::new(&format!("{modifier}-1"), ActivateTab(0), context),
        KeyBinding::new(&format!("{modifier}-2"), ActivateTab(1), context),
        KeyBinding::new(&format!("{modifier}-3"), ActivateTab(2), context),
        KeyBinding::new(&format!("{modifier}-4"), ActivateTab(3), context),
        KeyBinding::new(&format!("{modifier}-5"), ActivateTab(4), context),
        KeyBinding::new(&format!("{modifier}-6"), ActivateTab(5), context),
        KeyBinding::new(&format!("{modifier}-7"), ActivateTab(6), context),
        KeyBinding::new(&format!("{modifier}-8"), ActivateTab(7), context),
        KeyBinding::new(&format!("{modifier}-9"), ActivateTab(-1), context),
        KeyBinding::new(&format!("{modifier}-shift-up"), PreviousSession, context),
        KeyBinding::new(&format!("{modifier}-shift-down"), NextSession, context),
        KeyBinding::new(&format!("{modifier}-up"), PreviousSessionInTab, context),
        KeyBinding::new(&format!("{modifier}-down"), NextSessionInTab, context),
        KeyBinding::new(&format!("{modifier}-shift-left"), PreviousProject, context),
        KeyBinding::new(&format!("{modifier}-shift-right"), NextProject, context),
        KeyBinding::new(&format!("{modifier}-alt-shift-left"), MoveProjectBack, context),
        KeyBinding::new(&format!("{modifier}-alt-shift-right"), MoveProjectForward, context),
        KeyBinding::new(&format!("{modifier}-."), SwitchModel, context),
        KeyBinding::new(&format!("{modifier}-shift-b"), ToggleRightPanel, context),
        KeyBinding::new(&format!("{modifier}-d"), SplitRight, context),
        KeyBinding::new(&format!("{modifier}-j"), ToggleTerminal, context),
        KeyBinding::new(&format!("{modifier}-shift-j"), SplitTerminal, context),
        KeyBinding::new(&format!("{modifier}-`"), NewTerminal, context),
        KeyBinding::new(&format!("{modifier}-alt-n"), NewBrowser, context),
        KeyBinding::new(&format!("{modifier}-alt-shift-e"), NewMobileEmulator, context),
        KeyBinding::new(&format!("{modifier}-shift-d"), SplitDown, context),
        KeyBinding::new(&format!("{modifier}-="), ZoomIn, context),
        KeyBinding::new(&format!("{modifier}-+"), ZoomIn, context),
        KeyBinding::new(&format!("{modifier}--"), ZoomOut, context),
        KeyBinding::new(&format!("{modifier}-0"), ResetZoom, context),
        KeyBinding::new(&format!("{modifier}-shift-r"), ReplaceInFiles, context),
        KeyBinding::new(
            &format!("{modifier}-alt-i"),
            crate::browser::ToggleBrowserDevTools,
            context,
        ),
        KeyBinding::new(&format!("{modifier}-alt-left"), FocusPaneLeft, context),
        KeyBinding::new(&format!("{modifier}-alt-right"), FocusPaneRight, context),
        KeyBinding::new(&format!("{modifier}-alt-up"), FocusPaneUp, context),
        KeyBinding::new(&format!("{modifier}-alt-down"), FocusPaneDown, context),
        KeyBinding::new("ctrl-tab", CycleNextTab, context),
        KeyBinding::new("ctrl-shift-tab", CyclePreviousTab, context),
        KeyBinding::new("tab", FocusNext, context),
        KeyBinding::new("shift-tab", FocusPrevious, context),
    ]);
    // The emulator screen's own keys (open question 24).
    crate::emulator::bind_keys(cx);
    // Last: Browser mode's keys outrank these at the same depth.
    modes::bind(cx);
    browse_split::bind(cx);
    browse_peek::bind(cx);
    browse_little::bind(cx);
}

/// Windows has no caption of its own (`appears_transparent`), so the app
/// draws the window controls. Test windows keep the captionless geometry
/// that Linux tests get from server decorations.
#[cfg(target_os = "windows")]
const WINDOWS_CONTROLS: bool = cfg!(not(test));

pub(crate) fn client_controls_width(window: &Window) -> f32 {
    #[cfg(target_os = "linux")]
    if !window.is_fullscreen()
        && matches!(
            window.window_decorations(),
            gpui::Decorations::Client { .. }
        )
    {
        return window_chrome::CONTROLS_WIDTH;
    }
    #[cfg(target_os = "windows")]
    if WINDOWS_CONTROLS && !window.is_fullscreen() {
        return window_chrome::CONTROLS_WIDTH;
    }
    let _ = window;
    0.
}

/// Client-drawn window controls that hold the corner's right end, inside the
/// bar: Windows only. Client-decorated Linux shifts the whole bar left of its
/// controls instead (`titlebar_controls_space`).
pub(crate) fn corner_controls_width(window: &Window) -> f32 {
    if cfg!(target_os = "windows") {
        client_controls_width(window)
    } else {
        0.
    }
}

/// macOS must receive button clicks as app content. Only blank titlebar
/// regions initiate native dragging or the system double-click action.
/// Client-decorated Linux windows also need explicit native drag requests.
/// Windows hit-tests the drag area as the caption, which drags, snaps and
/// maximizes on double-click natively.
pub(crate) fn titlebar_drag_area() -> gpui::Div {
    let bounds = AnchorSlot::default();
    div()
        .relative()
        .h_full()
        .child(bounds.probe())
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if (cfg!(target_os = "macos")
                || (cfg!(target_os = "linux")
                    && matches!(
                        window.window_decorations(),
                        gpui::Decorations::Client { .. }
                    )))
                && bounds.get().is_some_and(|b| b.contains(&event.position))
            {
                // Check the measured spacer as well as GPUI's cached hit test:
                // native gestures must never start over a neighboring control.
                cx.stop_propagation();
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else if event.click_count == 1 {
                    window.start_window_move();
                }
            }
        })
}

/// tabKeys.ts's `adjacentItemId`: the next or previous item, wrapping; from
/// outside the list, the first or last.
fn adjacent<T: PartialEq + Clone>(items: &[T], current: Option<&T>, step: isize) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let len = items.len() as isize;
    match current.and_then(|c| items.iter().position(|item| item == c)) {
        Some(ix) => Some(items[(ix as isize + step.signum()).rem_euclid(len) as usize].clone()),
        None if step < 0 => items.last().cloned(),
        None => items.first().cloned(),
    }
}

#[derive(Clone, PartialEq)]
pub(crate) enum MenuTarget {
    Session(i64),
    Folder(String),
    /// The sidebar project header's menu.
    Header,
    /// The original project rail's local or remote folder menu.
    ProjectRailAdd,
    CompactProjectPicker,
    /// The compact rail's sessions, as the tree lists them.
    RailSessions,
    ProjectRailGroup(String),
    SessionFilter,
    SidebarOptions,
    /// A project's actions; `rail` adds the project rail's grouping and pinning.
    Project {
        path: String,
        rail: bool,
    },
    /// The rail project row's `+` menu.
    ProjectNew {
        path: String,
    },
    /// A worktree row of the rail tree: `path` is a worktree of `project`.
    RailWorktree {
        project: String,
        path: String,
    },
    /// ProjectTerminalDock's Move Terminal menu.
    TerminalDock,
    /// A dock terminal tab's context menu.
    TerminalTab(usize),
    /// The footer chip's list of terminals running a process.
    RunningTerminals,
    /// The list of a footer chip a code feature contributed, by the chip's id.
    FooterChip(&'static str),
    /// The footer Actions button's list of saved commands.
    Actions,
    /// The footer Databases button's data sources.
    Databases,
    /// The footer Keep computer awake button's modes.
    KeepAwake,
    /// The footer harness updates chip's list of waiting updates.
    HarnessUpdates,
    /// The tool window bar's icons, to add and take off.
    ToolBar,
    /// Connections found elsewhere, offered for import.
    DatabaseImport,
    /// A tab in a group's strip.
    GroupTab(i64),
    /// A group strip's `+`, by the group's visible tab.
    GroupAdd(i64),
    /// A group strip's `⋯`, by the group's visible tab.
    GroupMore(i64),
    /// A mode button of the bar (docs/native/modes.md).
    Mode(crate::modes::AppMode),
    /// A tab of Browser mode's sidebar, by its pane.
    BrowseTab(i64),
    /// The empty room of Browser mode's sidebar.
    BrowseSidebar,
    /// A folder of Browser mode's pinned tabs.
    BrowseFolder(u64),
    /// The user card at the foot of Browser mode's sidebar.
    BrowseUser,
}
pub(crate) struct ShellMenu {
    pub(crate) target: MenuTarget,
    anchor: Anchor,
    menu: Entity<Menu>,
    _events: Vec<Subscription>,
}
/// The gap the traffic lights take in the title bar (`w-[78px]`, or `w-2.5`
/// where the window has none, as in macOS fullscreen).
const TRAFFIC_LIGHTS: f32 = if cfg!(target_os = "macos") { 78. } else { 10. };
const NO_TRAFFIC_LIGHTS: f32 = 10.;
// The tab strip's padding; the trailing side also has the 2px gap before the
// strip's drag area.
const STRIP_LEAD: f32 = 6.;
const STRIP_TRAIL: f32 = 6.;
const STRIP_PAD: f32 = STRIP_LEAD + STRIP_TRAIL;
/// The selected title tab shrinks with the others only down to this.
const SELECTED_TAB_MIN_WIDTH: f32 = 112.;
/// Narrower tabs drop their close button.
const TAB_CLOSE_MIN_WIDTH: f32 = 72.;
const CORNER_TABS_LEAD: f32 = 7.;
const CORNER_CONTROL_GAP: f32 = 4.;
const CORNER_BUTTONS_WIDTH: f32 = 48. + 2. * CORNER_CONTROL_GAP;
// TitleBar.tsx's labels, with their shortcuts.
const TOGGLE_SIDEBAR_LABEL: &str = if cfg!(target_os = "macos") {
    "Toggle Sidebar (⌘B)"
} else {
    "Toggle Sidebar (Ctrl+B)"
};
const BACK_LABEL: &str = if cfg!(target_os = "macos") {
    "Back (⌘[)"
} else {
    "Back (Ctrl+[)"
};
const FORWARD_LABEL: &str = if cfg!(target_os = "macos") {
    "Forward (⌘])"
} else {
    "Forward (Ctrl+])"
};
const TOGGLE_RIGHT_PANEL_LABEL: &str = if cfg!(target_os = "macos") {
    "Toggle right sidebar (⌘⇧B)"
} else {
    "Toggle right sidebar (Ctrl+Shift+B)"
};
const TOGGLE_RIGHT_PANEL_DOT_LABEL: &str = if cfg!(target_os = "macos") {
    "Toggle right sidebar (⌘⇧B, uncommitted changes)"
} else {
    "Toggle right sidebar (Ctrl+Shift+B, uncommitted changes)"
};
const MOD: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl+"
};
const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else if cfg!(target_os = "windows") {
    "Reveal in File Explorer"
} else {
    "Open Containing Folder"
};

/// What a pane drop carries: a group tab pulled out of its strip, or a
/// sidebar session.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DragSource {
    Pane(i64),
    Session(i64),
    /// A dock terminal pulled off the dock's strip; it has no pane yet.
    DockTerminal(usize),
}
impl DragSource {
    fn session(self) -> i64 {
        match self {
            DragSource::Pane(id) | DragSource::Session(id) => id,
            DragSource::DockTerminal(_) => i64::MIN,
        }
    }
}
/// PaneTree.tsx's pane drag and the external drops from TitleBar/Sidebar.
struct PaneDrag {
    source: DragSource,
    start: Point<Pixels>,
    position: Point<Pixels>,
    active: bool,
    over: Option<(i64, Edge)>,
    /// Joining a group, in its strip or onto its body's middle.
    group: Option<GroupDrop>,
}
struct SashDrag {
    tab: i64,
    path: Vec<usize>,
    index: usize,
    dir: SplitDir,
    group: Rect,
}
/// Something the user resizes by dragging its edge.
#[derive(Clone, PartialEq)]
enum ResizeTarget {
    Sidebar,
    Projects,
    RightPanel,
    Dock(String),
    /// A pane sash, with its group's length in pixels.
    Sash {
        tab: i64,
        path: Vec<usize>,
        index: usize,
        span: f32,
    },
}
/// A pane split into the tree pushes in from its edge while its neighbours
/// follow; a closed pane's neighbours grow back over its room.
struct PaneMotion {
    tab: i64,
    from: HashMap<i64, Rect>,
    entering: HashMap<i64, Edge>,
    /// Closed panes riding their edge out: the old leaf, its edge and the
    /// collapsed rect it ends at.
    leaving: Vec<(LayoutLeaf, Edge, Rect)>,
    /// What a closed file, terminal, browser, view or Mono pane keeps
    /// showing while it slides out: its maps let go of it as it closes.
    leaving_bodies: HashMap<i64, gpui::AnyView>,
    slide: PaneSlide,
}
#[derive(Clone)]
enum PaneMark {
    /// The provider, with the session id when its mark is lit.
    Session(String, Option<i64>),
    /// A file's name, or `None` for changes and commits.
    File(Option<String>),
    /// A Mono's mascot and colour.
    Mono(String, u32),
    /// A terminal pulled out of its dock.
    Terminal,
    /// A browser page.
    Browser,
    /// An app view or Search, by its icon.
    View(&'static str),
}
/// useAnimatedReorder: `--motion-reorder-duration` with `--motion-ease-out`.
const REORDER_DURATION: f32 = 0.16;
/// A tab easing from one horizontal offset to another.
#[derive(Clone, Copy)]
struct TabShift {
    from: f32,
    to: f32,
    start: std::time::Instant,
}
impl TabShift {
    fn at(&self, now: std::time::Instant) -> (f32, bool) {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / REORDER_DURATION;
        if t >= 1. {
            return (self.to, true);
        }
        let eased = crate::reveal::bezier(t, 0.22, 1., 0.36, 1.);
        (self.from + (self.to - self.from) * eased, false)
    }
}
/// Below this a chat column stops being comfortable to read.
const MIN_CHAT_WIDTH: f32 = 420.;
/// A sideways tab drag sags; only a deliberate pull below the strip
/// targets a pane (TitleBar's PANE_DROP_PULL).
const PANE_DROP_PULL: f32 = 32.;

struct SessionPreview {
    id: i64,
    data: Option<socode_core::store::SessionPreviewData>,
    anchor: AnchorSlot,
    surface: AnchorSlot,
}

struct ReplaceOpen {
    view: Entity<crate::replace_in_files::ReplaceInFilesDialog>,
    restore: Option<FocusHandle>,
    _events: Subscription,
}

pub(crate) struct Shell {
    monos: Option<Entity<crate::monos::Monos>>,
    /// Search Everywhere (⇧⇧, ⌘K).
    everywhere: Option<everywhere::EverywhereOpen>,
    /// Its query and tab when it last closed.
    saved_everywhere: Option<(String, crate::everywhere::Tab)>,
    /// Replace in Files modal (⌘⇧R).
    replace_in_files: Option<ReplaceOpen>,
    /// Its last query when it closed.
    saved_replace_query: String,
    /// The command palette (⌘P).
    palette: Option<everywhere::PaletteOpen>,
    /// The recent tabs list held open by ctrl-tab.
    tab_switcher: Option<tab_switcher::TabSwitcher>,
    /// The shortcut running now came from a native view that has the
    /// keyboard (a browser page): this window sees none of its modifiers.
    native_shortcut: bool,
    /// The browser's history window (⌘Y).
    browser_history: Option<browser_history::HistoryOpen>,
    /// The archive window (a project's "Show archived…").
    archive: Option<archive::ArchiveOpen>,
    shift_taps: everywhere::ShiftTaps,
    /// Typed into the composer of the next conversation created.
    next_session_draft: Option<String>,
    image_lightbox: Option<(
        Entity<crate::image_lightbox::ImageLightbox>,
        [Subscription; 2],
    )>,
    app_bridge: Option<socode_core::mono::bridge::Server>,
    app_results: HashMap<(i64, String), (String, Result<serde_json::Value, String>)>,
    app_pending: HashSet<(i64, String)>,
    orchestrations: HashMap<i64, orchestration::Run>,
    /// Each lead's last orchestration, whose agents hang under it in the sidebar.
    orchestration_summaries: HashMap<i64, socode_core::orchestration::Summary>,
    /// Sessions an /operator thread started, by the session that started them.
    started_by: HashMap<i64, i64>,
    /// The sidebar rails under orchestrators and /operator threads.
    rails: rails::Rails,
    usage_footer: Entity<UsageFooter>,
    /// The footer's Memory item and its panel (`memory_panel`).
    memory: Entity<MemoryPanel>,
    sidebar_frame: Entity<Chrome>,
    projects_frame: Entity<Chrome>,
    project_rail_list: project_rail::ProjectRailList,
    project_rail_drag: Option<project_rail::ProjectRailDrag>,
    /// A session or folder dragged in the project tree.
    tree_drag: Option<project_rail_drag::TreeDrag>,
    /// The press that ended a tree drag must not click its row.
    tree_skip_click: bool,
    /// Scrolls the tree while a drag waits at its edge.
    tree_scroll: Option<gpui::Task<()>>,
    space_reorder: space_reorder::SpaceReorder,
    project_resize: Option<(Pixels, f32)>,
    classic_sidebar_tab: classic_sidebar::ClassicSidebarTab,
    classic_tabs: classic_sidebar::WorkspaceTabs,
    classic_session_search: Entity<input::Input>,
    classic_worktree_picker: Option<classic_sidebar::WorktreePicker>,
    sidebar_list: sidebar_list::SidebarList,
    sidebar_slide: Option<PaneSlide>,
    sidebar_fraction: f32,
    /// Settings' own nav collapse, apart from the project sidebar's saved
    /// state; every visit to Settings starts with it open.
    settings_nav_visible: bool,
    /// The collapsed inset sidebar peeking out over the workspace.
    sidebar_peek: Option<sidebar_peek::SidebarPeek>,
    peek_animating: bool,
    peek_close: Option<gpui::Task<()>>,
    peek_toggle_bounds: AnchorSlot,
    /// useTrafficLightsVisible: fullscreen hides the native buttons, so the
    /// title bar takes their room back.
    fullscreen: bool,
    /// `corner_controls_width` as of this render, for the corner's layout.
    window_controls: f32,
    /// The narrowest right panel whose header holds the corner's tools
    /// beside client-drawn window controls.
    right_panel_min: f32,
    #[cfg(target_os = "linux")]
    client_decorations: bool,
    store: Database,
    sessions: HashMap<i64, Entity<Conversation>>,
    /// Lightweight history index; only opened or previewed chats own GPUI entities.
    session_summaries: HashMap<i64, Session>,
    draft_sessions: HashSet<i64>,
    history_recency: HashMap<i64, u64>,
    history_clock: u64,
    session_marks: HashMap<i64, Entity<SessionMark>>,
    /// Sessions whose running subagents the tree lists. Child lists start
    /// collapsed so a spawning subagent cannot shift the rail; a reload
    /// folds them again.
    expanded_subagents: HashSet<i64>,
    /// The tree's subagent spinners, by subagent id.
    subagent_marks: HashMap<String, Entity<SessionMark>>,
    tab_marks: HashMap<i64, Entity<SessionMark>>,
    /// The live agents card's spinners, apart from the sidebar rows' marks.
    live_marks: HashMap<i64, Entity<SessionMark>>,
    live_agents_expanded: bool,
    /// Repaints the live agents card when one of its elapsed times changes.
    live_tick: Option<gpui::Task<()>>,
    /// Milliseconds until the next elapsed label in the live agents card changes.
    live_next_change: u64,
    busy_sessions: HashSet<i64>,
    notification_state: notifications::State,
    quick: crate::quick_composer::Controller,
    unseen_finished: HashSet<i64>,
    /// The question a session tab's close asks, while it is open.
    close_dialog: Option<session_close::CloseDialog>,
    archiving: HashSet<i64>,
    archive_shortcut_held: bool,
    /// Editors offered by a project's "Open in editor"; `None` while scanning.
    external_editors: Option<Vec<socode_core::external_editor::ExternalEditor>>,
    groups: HashMap<String, socode_core::session_groups::Groups>,
    reminders: Vec<socode_core::store::Reminder>,
    renaming: Option<session_groups::Renaming>,
    /// Browser mode's Command Bar, while it is open.
    command_bar: Option<command_bar::CommandBar>,
    browse_media: browse_media::MediaCard,
    /// The window this shell draws in, for actions picked in a child window.
    main_window: Option<gpui::AnyWindowHandle>,
    /// Browser mode's child window for menus and the Command Bar, open or
    /// on its way (`shell/overlay_window.rs`).
    browse_overlay: Option<overlay_window::BrowseOverlay>,
    browse_overlay_opening: bool,
    after_browse_overlay: Option<overlay_window::AfterOverlay>,
    /// A Browser mode page's popover or Capture is open, as the last frame
    /// found: it draws in the child window too.
    browse_page_popover: bool,
    /// Browser mode's Peek, split drop preview and icon anchors
    /// (`shell/browse_peek.rs`).
    browse_live: browse_peek::BrowseLive,
    /// Where the open session menu came from, so its Rename edits the
    /// title in that row rather than in the sidebar.
    menu_rename_host: session_groups::RenameHost,
    link_dialog: Option<session_groups::LinkDialog>,
    folder_dialog: Option<chats::FolderDialog>,
    /// Provider session ids whose resumed chat is still being created.
    resuming: HashSet<String>,
    /// Forks being created, by source and turn (`shell/fork_session.rs`).
    forking: HashSet<(i64, usize)>,
    /// The provider session being looked for.
    resume_lookup: Option<resume_session::ResumeLookup>,
    action_dialog: Option<actions::ActionDialog>,
    /// The onboarding, while it covers the window (`shell/onboard.rs`).
    onboarding: Option<onboard::OnboardingOpen>,
    actions_anchor: AnchorSlot,
    databases_anchor: AnchorSlot,
    keep_awake_anchor: AnchorSlot,
    harness_updates_anchor: AnchorSlot,
    db_footer: database_footer::DbFooter,
    /// Agents' database calls waiting on the user, the first one shown.
    db_asks: Vec<database_ask::PendingAsk>,
    db_ask_focus: Option<FocusHandle>,
    git_anchor: AnchorSlot,
    deleting: HashSet<i64>,
    group_writes: Option<gpui::Task<()>>,
    selected_sessions: HashSet<i64>,
    selection_anchor: Option<i64>,
    context_selection: bool,
    sidebar_target: Option<session_groups::RenameTarget>,
    session_row_bounds: HashMap<i64, AnchorSlot>,
    folder_bounds: HashMap<String, AnchorSlot>,
    sidebar_drop: Option<session_groups::ListDrop>,
    folder_drag: Option<session_groups::FolderDrag>,
    skip_folder_click: bool,
    filter_anchor: AnchorSlot,
    folder_picker: Option<session_folders::Open>,
    pending_folder: Option<(i64, AnchorSlot)>,
    connect_sessions: connect_session::ConnectSessions,
    _session_clock: gpui::Task<()>,
    notes: Option<Entity<Notes>>,
    /// The sidebar's Notes count; `None` until the store has answered.
    note_count: Option<usize>,
    inbox: Option<Entity<crate::inbox::Inbox>>,
    /// Sprint mode's board (`crate::sprint_board`), made when first shown.
    sprint_board: Option<sprint_mode::SprintMode>,
    /// Project path → whether its settings file binds a tracker board, read
    /// once per project ([`Shell::project_has_sprint_board`]).
    sprint_bindings: std::cell::RefCell<HashMap<String, bool>>,
    /// The My sprint panel (`crate::sprint_board::my_sprint`), a right
    /// panel tab, made when first shown.
    my_sprint: Option<sprint_mode::MySprintPanel>,
    /// The open Start dialog of a monday card.
    start_card: Option<start_card::OpenStart>,
    /// "Send to my kanban" from a Sprint card: its picker, then its toast.
    send_kanban: Option<sprint_mode::OpenSend>,
    /// The pull request whose conflicts are being resolved from the Inbox.
    pr_conflicts: Option<pr_conflicts::PrConflicts>,
    automations: Option<Entity<crate::automations::Automations>>,
    database: Option<Entity<crate::database::DatabaseView>>,
    api: Option<Entity<crate::api::ApiView>>,
    redis: Option<Entity<crate::redis_view::RedisView>>,
    app_view_events: Vec<Subscription>,
    automation_state: automation_runs::State,
    settings: Option<Entity<crate::settings::SettingsView>>,
    settings_events: Option<Subscription>,
    settings_overlay_watch: Option<Subscription>,
    /// Settings opened as a dialog over the workspace, rather than in its place.
    settings_dialog: Option<settings_dialog::SettingsDialog>,
    /// The floating Search panel; Search tabs keep theirs in `search_panes`.
    app_search: Option<search::Open>,
    search_panes: HashMap<i64, search::Open>,
    /// The What's New tab's page, made when it is first drawn.
    whats_new_page: Option<whats_new::Page>,
    /// The open feature tour, and whether its images are being fetched.
    feature_tour: Option<whats_new::OpenTour>,
    feature_tour_loading: bool,
    saved_search: Option<(String, socode_core::search::Scope)>,
    order: Vec<i64>,
    pub(crate) workspace: Workspace,
    focus: FocusHandle,
    sidebar_focus: FocusHandle,
    query: String,
    sidebar_hover: Option<&'static str>,
    /// Each tab group's strip: its tabs' motion, scroll and drag.
    strips: group_strip::GroupStrips,
    /// This frame's strips are the title bar (`strips_are_titlebar`).
    strips_titlebar: bool,
    session_hover: Option<i64>,
    session_preview: Option<SessionPreview>,
    preview_close: Option<gpui::Task<()>>,
    preview_open: Option<gpui::Task<()>>,
    sidebar_last_scroll: Option<std::time::Instant>,
    window_observed: bool,
    shortcuts: Option<shortcuts::Shortcuts>,
    window_active: bool,
    window_glass: Option<bool>,
    /// The project whose colors were last painted; leaving it blends colors.
    theme_project: Option<String>,
    quit_prompted: bool,
    pub(crate) menu: Option<ShellMenu>,
    background_dialog: Option<project_settings::OpenBackground>,
    backgrounds: HashMap<i64, Entity<crate::project_background::ProjectBackground>>,
    /// The last active chat and whether it drew a background, so arriving
    /// from one without fades the next one in.
    backdrop: Option<(i64, bool)>,
    background_card: AnchorSlot,
    project_anchor: AnchorSlot,
    sidebar_options_anchor: AnchorSlot,
    history: VisitHistory,
    /// User navigation invalidates pending requests that would otherwise
    /// focus a new session in a tab or project the user has already left.
    navigation_revision: u64,
    pending_project_blanks: HashSet<String>,
    new_tab_task: Option<gpui::Task<()>>,
    worktree_focus: HashMap<String, crate::worktree_switcher::WorktreeFocus>,
    session_worktrees: HashMap<i64, Option<String>>,
    session_details: HashMap<i64, socode_core::store::MobileSessionMetadata>,
    sidebar_hidden_sessions: HashSet<i64>,
    worktree_returns: HashMap<(String, String), i64>,
    /// Worktrees being created in the background, with their phase or error.
    pending_worktrees: Vec<worktree_create::PendingWorktree>,
    worktree_creates: worktree_create::Creates,
    /// Worktrees being removed, by path: new turns, terminals and launches there are
    /// refused until the removal finishes (the guards unmark them on drop).
    removing_worktrees: HashMap<String, socode_core::worktree::remove::Removing>,
    /// The Create/Delete Worktree dialogs, kept-branch cards and open switchers.
    worktree_ui: worktree_dialog::WorktreeUi,
    clone_dialog: Option<clone::OpenClone>,
    /// Each open rail project's worktrees, read in the background.
    rail_worktrees: project_rail_worktrees::RailWorktrees,
    spaces_start: usize,
    /// The spaces bar's short nudge after a chevron pages it.
    spaces_nudge: Option<(f32, std::time::Instant)>,
    /// The space under the pointer, whose name and shortcuts show above it.
    hovered_space: Option<String>,
    space_anchor: AnchorSlot,
    error: Option<String>,
    resize: Option<(Pixels, f32)>,
    pub(crate) git: Entity<crate::git_status::ProjectGit>,
    pub(crate) right_panel: Option<Entity<RightPanel>>,
    right_resize: Option<(Pixels, f32)>,
    /// Either right-panel handle is hovered; both of its hairlines light up.
    right_resize_hovered: bool,
    right_slide: Option<PaneSlide>,
    reviews: HashMap<i64, Entity<crate::review::ReviewPane>>,
    /// A tab an open found already open, for its strip to flash.
    tab_flash: Option<(i64, std::time::Instant)>,
    /// Each scope's closed tabs, newest last, for ⌘⇧T.
    closed_tabs: HashMap<String, Vec<tab_router::ClosedEntry>>,
    /// A session review card's Review, opened beside its pane next frame.
    pending_review: Option<(i64, crate::review::ReviewTab)>,
    pending_composer_focus: Option<i64>,
    /// A chat that "Add to Chat" wrote to: shown if its tab is not, since
    /// text added to a draft out of sight looks like nothing happened.
    pending_chat_reveal: Option<i64>,
    /// A file tab asked for its row in the Explorer; shown once a window
    /// is at hand.
    pending_explorer_reveal: Option<String>,
    /// A file tab asked for its file's versions (folder, path).
    pending_file_history: Option<(String, String, Option<crate::file_history::Request>)>,
    /// The open file history window.
    file_history: Option<(Entity<crate::file_history::FileHistoryDialog>, Subscription)>,
    /// Text and files on their way to a data source's console, handled on the
    /// next frame (which has the window the Database view needs).
    pending_database_sends: Vec<database_send::DbSend>,
    /// Where the Database view keeps its data sources and consoles.
    database_dir: std::path::PathBuf,
    /// Where the API view keeps its own state; the collections live in the projects.
    api_state_dir: std::path::PathBuf,
    review_focused: bool,
    pane_bounds: AnchorSlot,
    /// The visible Mono's view, a drop target for tabs and panes.
    pane_drag: Option<PaneDrag>,
    pane_sash: Option<SashDrag>,
    pane_motion: Option<PaneMotion>,
    skip_session_click: bool,
    /// Live terminals of each project's dock, in the dock's tab order.
    terminals: HashMap<String, Vec<Entity<Terminal>>>,
    /// Live shells of `workspace.terminal_panes`, spawned when first shown.
    terminal_pane_views: HashMap<i64, Entity<Terminal>>,
    /// Pages of `workspace.browser_panes`, made when first shown.
    browser_pages: HashMap<i64, (Entity<crate::browser::BrowserPage>, Subscription)>,
    /// Views of `workspace.emulator_panes`, made when first shown; a view
    /// moves with its pane, into a window of its own too (B15).
    emulator_views: HashMap<i64, emulator_panes::EmulatorViewSlot>,
    /// The emulator panes shown in a window of their own.
    emulator_windows: HashMap<i64, gpui::WindowHandle<crate::emulator::window::EmulatorWindow>>,
    /// A two-finger swipe over the rail, from touch to lift, and the rail's
    /// width it moves over; when its last event came.
    mode_swipe: Option<crate::modes::Swipe>,
    mode_swipe_width: f32,
    mode_swipe_at: Option<std::time::Instant>,
    /// The rail sliding to the mode on screen.
    mode_slide: Option<crate::modes::ModeSlide>,
    /// The window's one-time services (database footer, selftests) started.
    window_services_started: bool,
    /// What sleeping projects gave back, and the pages to reopen on waking.
    project_sleep: project_sleep::ProjectSleep,
    /// A project's dock sliding open (toward 1) or shut (toward 0).
    dock_slide: Option<(String, PaneSlide)>,
    dock_resize: Option<(f32, f32)>,
    dock_hover: Option<usize>,
    /// Tab animations for the dock's terminals, with each tab's last title.
    dock_tab_motion: crate::tab_motion::TabMotion<gpui::EntityId, SharedString>,
    dock_drag: Option<terminal_dock::DockTabDrag>,
    /// The right panel's drawn width this frame, 0 while it is hidden.
    right_drawn: f32,
    /// Classic: the corner tab opening out and the one folding away.
    corner_reveal: Option<crate::project_tabs::TabReveal>,
    dock_shifts: HashMap<gpui::EntityId, TabShift>,
    dock_skip_click: bool,
    dock_tab_scroll: ScrollHandle,
    move_terminal_anchor: AnchorSlot,
    terminal_chip_anchor: AnchorSlot,
    /// The compact rail's Sessions button, and the wait that opens its
    /// list under the pointer and closes it once the pointer has left.
    rail_sessions_anchor: AnchorSlot,
    rail_sessions_hover: Option<gpui::Task<()>>,
    live_mark: Option<Entity<terminal_dock::LiveMark>>,
    /// The sidebar collapsed itself to make room; it returns with the room.
    sidebar_auto_hidden: bool,
    /// The room the sidebar was last fitted to; a change refits it.
    sidebar_fitted_room: Option<(i32, bool)>,
    viewport_width: f32,
    viewport_height: f32,
    /// Anchors and flags for what the code features draw (`shell/code_shell.rs`).
    code: code_shell::CodeChrome,
    observations: Vec<Subscription>,
    /// Terminals whose shell ended, closed on the next frame.
    exited_terminals: Vec<gpui::EntityId>,
    generation: Arc<AtomicU64>,
    latest_state: Arc<Mutex<String>>,
    pub(crate) render_passes: usize,
}
impl Shell {
    #[cfg(test)]
    pub(crate) fn new(
        store: Database,
        summaries: Vec<Session>,
        cwd: String,
        saved: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let paths = summaries
            .iter()
            .map(|s| (s.id, s.cwd.clone()))
            .collect::<Vec<_>>();
        let workspace = Workspace::restore(saved.as_deref(), &paths, &cwd);
        let mut projects = workspace.projects;
        if !projects.contains(&workspace.project) {
            projects.push(workspace.project);
        }
        let metadata = locked(&store)
            .map(|db| db.session_sidebar_metadata(&projects))
            .unwrap_or_default();
        Self::new_with_metadata(store, summaries, cwd, saved, metadata, cx)
    }
    pub(crate) fn new_with_metadata(
        store: Database,
        summaries: Vec<Session>,
        cwd: String,
        saved: Option<String>,
        sidebar_metadata: socode_core::store::SessionSidebarMetadata,
        cx: &mut Context<Self>,
    ) -> Self {
        // Test shells never create worktrees under the real home.
        #[cfg(test)]
        socode_core::worktree::layout::isolate_for_tests();
        crate::accounts::install(store.clone(), cx);
        let metadata: Vec<_> = summaries.iter().map(|s| (s.id, s.cwd.clone())).collect();
        let mut workspace = Workspace::restore(saved.as_deref(), &metadata, &cwd);
        if workspace.preferences.chats
            && let Some(folder) = crate::chats::installed(cx)
        {
            workspace.set_chats(folder);
        }
        socode_core::cli::initialize(&workspace.preferences.binary_paths);
        let latest_state = Arc::new(Mutex::new(workspace.saved_json()));
        let quit_state = latest_state.clone();
        let quit_store = store.clone();
        // This application-level hook survives the last window/entity being released.
        let app: &mut App = cx;
        app.on_app_quit(move |cx| {
            let state = quit_state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let store = quit_store.clone();
            cx.background_executor().spawn(async move {
                let _ = locked(&store).and_then(|s| s.save_ui_state(&state));
            })
        })
        .detach();
        let owner = cx.weak_entity();
        let sidebar_frame = cx.new(|_| Chrome {
            owner: owner.clone(),
            kind: ChromeKind::Sidebar,
            renders: 0,
        });
        let projects_frame = cx.new(|_| Chrome {
            owner,
            kind: ChromeKind::Projects,
            renders: 0,
        });
        let active_kind = summaries
            .iter()
            .find(|s| Some(s.id) == workspace.active)
            .map(|s| Kind::from_id(&s.provider))
            .unwrap_or(Kind::Codex);
        let session_clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(30))
                    .await;
                if this
                    .update(cx, |this, cx| {
                        this.poll_reminders(cx);
                        this.poll_automations(cx);
                        this.update_chat_visibility(cx);
                        if this.workspace.sidebar_visible {
                            this.notify_sidebar(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let git_project = workspace.project.clone();
        let git = cx.new(|cx| crate::git_status::ProjectGit::new(git_project, cx));
        let git_observation = cx.observe(&git, |this, git, cx| {
            let cwd = git.read(cx).root.clone();
            let branch = git.read(cx).index.as_ref().and_then(|i| i.branch.clone());
            for view in this.sessions.values() {
                view.update(cx, |view, cx| {
                    view.git_branch_changed(&cwd, branch.as_deref(), cx)
                });
            }
            for view in this.sessions.values() {
                if view.read(cx).review.read(cx).session().1 == cwd {
                    view.update(cx, |view, cx| view.refresh_git_actions(cx));
                }
            }
            // The title bar's dot and the panel's tab label follow its stats.
            if this.workspace.classic_layout {
                this.sidebar_frame.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        });
        // A real change, such as a discard from the Changes panel, invalidates
        // recorded changes for chats in this checkout.
        let git_changes = cx.subscribe(&git, |this, git, _: &crate::git_status::GitChanged, cx| {
            let cwd = git.read(cx).root.clone();
            for view in this.sessions.values() {
                if view.read(cx).review.read(cx).session().1 == cwd {
                    view.update(cx, |view, cx| {
                        view.review.update(cx, |review, cx| review.git_changed(cx))
                    });
                }
            }
        });
        // The panel reads the shell for each sample and hands back what only
        // the shell can do; both hold the shell weakly.
        let memory = {
            let shell = cx.weak_entity();
            let collect: crate::memory_panel::Collect = std::rc::Rc::new({
                let shell = shell.clone();
                move |cx: &mut App| shell.upgrade().map(|s| s.read(cx).memory_inputs(cx))
            });
            let dispatch: crate::memory_panel::Dispatch =
                std::rc::Rc::new(move |event, window, cx| {
                    let _ = shell.update(cx, |shell, cx| shell.on_memory_event(event, window, cx));
                });
            cx.new(|cx| MemoryPanel::new(collect, dispatch, cx))
        };
        let worktree_focus = workspace.worktree_focus.clone();
        let session_worktrees = sidebar_metadata.worktrees;
        let notification_state = notifications::State::new(&workspace, cx);
        let classic_session_search = classic_sidebar::session_search(cx);
        let classic_search_subscription =
            classic_sidebar::bind_session_search(&classic_session_search, cx);
        let classic_sidebar_tab = workspace
            .classic_sidebar_tabs
            .get(&workspace.project)
            .map(|id| classic_sidebar::ClassicSidebarTab::from_id(id))
            .unwrap_or_default();
        let mut this = Self {
            monos: None,
            everywhere: None,
            saved_everywhere: None,
            replace_in_files: None,
            saved_replace_query: String::new(),
            palette: None,
            tab_switcher: None,
            native_shortcut: false,
            browser_history: None,
            archive: None,
            shift_taps: Default::default(),
            next_session_draft: None,
            image_lightbox: None,
            app_bridge: None,
            app_results: HashMap::new(),
            app_pending: HashSet::new(),
            orchestrations: HashMap::new(),
            orchestration_summaries: sidebar_metadata.orchestrations,
            started_by: sidebar_metadata.started_by,
            rails: Default::default(),
            usage_footer: cx.new(|cx| UsageFooter::new(active_kind, cx)),
            memory,
            sidebar_frame,
            projects_frame,
            project_rail_list: project_rail::ProjectRailList::new(cx),
            project_rail_drag: None,
            tree_drag: None,
            tree_skip_click: false,
            tree_scroll: None,
            space_reorder: Default::default(),
            project_resize: None,
            classic_sidebar_tab,
            classic_tabs: Default::default(),
            classic_session_search,
            classic_worktree_picker: None,
            sidebar_list: sidebar_list::SidebarList::new(cx),
            sidebar_slide: None,
            sidebar_fraction: if workspace.sidebar_visible { 1. } else { 0. },
            settings_nav_visible: true,
            sidebar_peek: None,
            peek_animating: false,
            peek_close: None,
            peek_toggle_bounds: AnchorSlot::default(),
            fullscreen: false,
            window_controls: 0.,
            right_panel_min: crate::right_panel::WIDTH_MIN,
            #[cfg(target_os = "linux")]
            client_decorations: false,
            store,
            sessions: HashMap::new(),
            session_summaries: HashMap::new(),
            draft_sessions: sidebar_metadata.drafts,
            history_recency: HashMap::new(),
            history_clock: 0,
            session_marks: HashMap::new(),
            expanded_subagents: HashSet::new(),
            subagent_marks: HashMap::new(),
            tab_marks: HashMap::new(),
            live_marks: HashMap::new(),
            live_agents_expanded: false,
            live_tick: None,
            live_next_change: 1000,
            busy_sessions: HashSet::new(),
            notification_state,
            quick: Default::default(),
            unseen_finished: HashSet::new(),
            close_dialog: None,
            archiving: HashSet::new(),
            archive_shortcut_held: false,
            external_editors: None,
            groups: sidebar_metadata.groups,
            reminders: sidebar_metadata.reminders,
            renaming: None,
            command_bar: None,
            browse_media: Default::default(),
            main_window: None,
            browse_overlay: None,
            browse_overlay_opening: false,
            after_browse_overlay: None,
            browse_page_popover: false,
            browse_live: Default::default(),
            // The project tree lists the sessions; open_menu updates this.
            menu_rename_host: session_groups::RenameHost::Rail,
            link_dialog: None,
            folder_dialog: None,
            resuming: HashSet::new(),
            forking: HashSet::new(),
            resume_lookup: None,
            action_dialog: None,
            onboarding: None,
            actions_anchor: AnchorSlot::default(),
            databases_anchor: AnchorSlot::default(),
            keep_awake_anchor: AnchorSlot::default(),
            harness_updates_anchor: AnchorSlot::default(),
            db_footer: Default::default(),
            db_asks: Vec::new(),
            db_ask_focus: None,
            git_anchor: AnchorSlot::default(),
            deleting: HashSet::new(),
            group_writes: None,
            selected_sessions: HashSet::new(),
            selection_anchor: None,
            context_selection: false,
            sidebar_target: None,
            session_row_bounds: HashMap::new(),
            folder_bounds: HashMap::new(),
            sidebar_drop: None,
            folder_drag: None,
            skip_folder_click: false,
            filter_anchor: AnchorSlot::default(),
            folder_picker: None,
            pending_folder: None,
            connect_sessions: Default::default(),
            _session_clock: session_clock,
            notes: None,
            note_count: None,
            inbox: None,
            sprint_board: None,
            sprint_bindings: Default::default(),
            my_sprint: None,
            start_card: None,
            send_kanban: None,
            pr_conflicts: None,
            automations: None,
            database: None,
            api: None,
            redis: None,
            app_view_events: Vec::new(),
            automation_state: Default::default(),
            settings: None,
            settings_events: None,
            settings_overlay_watch: None,
            settings_dialog: None,
            app_search: None,
            search_panes: HashMap::new(),
            whats_new_page: None,
            feature_tour: None,
            feature_tour_loading: false,
            saved_search: None,
            order: Vec::new(),
            workspace,
            focus: cx.focus_handle(),
            sidebar_focus: cx.focus_handle(),
            query: String::new(),
            sidebar_hover: None,
            strips: Default::default(),
            strips_titlebar: false,
            session_hover: None,
            session_preview: None,
            preview_close: None,
            preview_open: None,
            sidebar_last_scroll: None,
            window_observed: false,
            shortcuts: None,
            window_active: false,
            window_glass: None,
            theme_project: None,
            quit_prompted: false,
            menu: None,
            background_dialog: None,
            backgrounds: HashMap::new(),
            backdrop: None,
            background_card: AnchorSlot::default(),
            project_anchor: AnchorSlot::default(),
            sidebar_options_anchor: AnchorSlot::default(),
            history: VisitHistory::default(),
            navigation_revision: 0,
            pending_project_blanks: HashSet::new(),
            new_tab_task: None,
            worktree_focus,
            session_worktrees,
            session_details: sidebar_metadata.details,
            sidebar_hidden_sessions: sidebar_metadata.sidebar_hidden,
            worktree_returns: HashMap::new(),
            pending_worktrees: Vec::new(),
            worktree_creates: Default::default(),
            removing_worktrees: HashMap::new(),
            worktree_ui: Default::default(),
            clone_dialog: None,
            rail_worktrees: Default::default(),
            spaces_start: 0,
            spaces_nudge: None,
            hovered_space: None,
            space_anchor: AnchorSlot::default(),
            error: None,
            resize: None,
            git,
            right_panel: None,
            right_resize: None,
            right_resize_hovered: false,
            right_slide: None,
            reviews: HashMap::new(),
            tab_flash: None,
            closed_tabs: HashMap::new(),
            pending_review: None,
            pending_composer_focus: None,
            pending_chat_reveal: None,
            pending_explorer_reveal: None,
            pending_file_history: None,
            file_history: None,
            pending_database_sends: Vec::new(),
            database_dir: crate::data_dir().join("db"),
            api_state_dir: crate::data_dir().join("api"),
            review_focused: false,
            pane_bounds: AnchorSlot::default(),
            pane_drag: None,
            pane_sash: None,
            pane_motion: None,
            skip_session_click: false,
            sidebar_auto_hidden: false,
            sidebar_fitted_room: None,
            terminals: HashMap::new(),
            terminal_pane_views: HashMap::new(),
            browser_pages: HashMap::new(),
            emulator_views: HashMap::new(),
            emulator_windows: HashMap::new(),
            mode_swipe: None,
            mode_swipe_width: 220.,
            mode_swipe_at: None,
            mode_slide: None,
            window_services_started: false,
            project_sleep: Default::default(),
            dock_slide: None,
            dock_resize: None,
            dock_hover: None,
            dock_tab_motion: Default::default(),
            dock_drag: None,
            right_drawn: 0.,
            corner_reveal: None,
            dock_shifts: HashMap::new(),
            dock_skip_click: false,
            dock_tab_scroll: ScrollHandle::new(),
            move_terminal_anchor: AnchorSlot::default(),
            terminal_chip_anchor: AnchorSlot::default(),
            rail_sessions_anchor: AnchorSlot::default(),
            rail_sessions_hover: None,
            live_mark: None,
            viewport_width: 1200.,
            viewport_height: 800.,
            exited_terminals: Vec::new(),
            code: Default::default(),
            observations: vec![git_observation, git_changes, classic_search_subscription],
            generation: Arc::new(AtomicU64::new(0)),
            latest_state,
            render_passes: 0,
        };
        if !cfg!(test) {
            this.scan_external_editors(cx);
        }
        this.observe_accounts(cx);
        this.load_note_count(cx);
        this.observe_picker_preferences(cx);
        let mono_owner = cx.weak_entity();
        let monos = cx.new(|cx| {
            crate::monos::Monos::new(
                this.store.clone(),
                mono_owner,
                this.workspace.preferences.clone(),
                // A Mono's page opens when its tab gains focus.
                None,
                this.notification_state.region.clone(),
                cx,
            )
        });
        // Every keystroke, a bound shortcut (⇧⇥) included, breaks a ⇧⇧. GPUI
        // also reports a lone modifier's release as a keystroke named after
        // it: that is the tap itself.
        this.observations
            .push(cx.observe_keystrokes(|this, event, window, cx| {
                let key = event.keystroke.key.as_str();
                if key == "shift" {
                    this.shift_released(window, cx);
                } else if !matches!(key, "control" | "alt" | "platform" | "function") {
                    this.shift_taps.reset()
                }
            }));
        this.observations.push(
            cx.subscribe(&monos, |this, _, _: &crate::monos::Changed, cx| {
                this.sync_mono_search(cx);
                this.update_usage_provider(cx);
                this.invalidate_chrome(cx);
                cx.notify();
            }),
        );
        this.observations.push(cx.subscribe(
            &monos,
            |this, _, opened: &crate::monos::TabOpened, cx| {
                this.mono_opened(opened.0.clone(), cx);
            },
        ));
        this.observations.push(cx.subscribe(
            &monos,
            |_, _, request: &crate::monos::ShowDetails, cx| {
                let id = request.0.clone();
                cx.spawn(async move |this, cx| {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this
                            .monos
                            .as_ref()
                            .is_some_and(|m| m.read(cx).active.as_ref() == Some(&id))
                        {
                            this.set_right_panel_open(true, window, cx);
                        }
                    });
                })
                .detach();
            },
        ));
        let mut mono_chrome = monos.read(cx).overview_chrome();
        let mut mono_error = monos.read(cx).error.clone();
        let mut mono_session = monos.read(cx).routed_session();
        this.observations
            .push(cx.observe(&monos, move |this, monos, cx| {
                let session = monos.read(cx).routed_session();
                if session != mono_session {
                    mono_session = session;
                    this.update_chat_visibility(cx);
                }
                let chrome = monos.read(cx).overview_chrome();
                if chrome != mono_chrome {
                    mono_chrome = chrome;
                    this.invalidate_chrome(cx);
                    cx.notify();
                }
                let error = &monos.read(cx).error;
                if *error != mono_error {
                    mono_error = error.clone();
                    cx.notify();
                }
            }));
        this.monos = Some(monos);
        this.bind_notices(cx);
        this.init_app_bridge(cx);
        for summary in summaries {
            if this
                .monos
                .as_ref()
                .is_some_and(|m| m.read(cx).is_mono_session(summary.id))
            {
                continue;
            }
            this.order.push(summary.id);
            this.session_summaries.insert(summary.id, summary);
        }
        this.migrate_tab_groups(cx);
        this.migrate_view_tabs(cx);
        // A Mono tab restored in front shows its page.
        this.sync_mono_focus(cx);
        this.init_remote_control(cx);
        if let Some(id) = this.workspace.active {
            this.ensure_session(this.workspace.session_for_pane(id), cx);
            this.record_worktree_session(id, cx);
        }
        if let Some(id) = this.workspace.active {
            this.history.record(id);
        }
        this.reveal_active_tab(cx);
        this.update_chat_visibility(cx);
        this.update_usage_provider(cx);
        this.apply_preferences(cx);
        this.publish_terminal_setups(cx);
        crate::github_account::sync_saved(&this.workspace.project_code_settings);
        this.poll_reminders(cx);
        this.initialize_automations(cx);
        // A fresh install asks which projects to list instead of listing one.
        if crate::onboarding::first_launch(&this.workspace, &metadata) {
            this.open_onboarding(crate::onboarding::Mode::First, cx);
        }
        if this.workspace.active.is_none() {
            cx.spawn(async move |this, cx| {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.ensure_project_session(window, cx);
                    this.persist(cx);
                });
            })
            .detach();
        }
        this
    }
    fn update_chat_visibility(&mut self, cx: &mut Context<Self>) {
        if let Some(inbox) = &self.inbox {
            let active = self.active_app_view() == Some(app_views::AppView::Inbox)
                && !self.settings_fill_window();
            inbox.update(cx, |inbox, cx| inbox.set_active(active, cx));
        }
        // Every pane of the active tab is on screen, not just the focused one.
        let mut shown: HashSet<i64> = match self.workspace.active_tab() {
            Some(tab)
                if !self.settings_fill_window()
                    && !self.project_asleep(&self.workspace.project) =>
            {
                self.workspace.layout(tab).leaf_ids().into_iter().collect()
            }
            _ => HashSet::new(),
        };
        // A session opened in the Mono details panel is on screen too. Left
        // out, it was trimmed as inactive and the panel showed it empty.
        if self.mono_active(cx) && self.workspace.right_panel_open && !self.settings_fill_window() {
            shown.extend(
                self.monos
                    .as_ref()
                    .and_then(|m| m.read(cx).routed_session()),
            );
        }
        // The Copilot's chat, in its panel beside Browser mode's page.
        shown.extend(self.browse_copilot_shown());
        // Hidden tabs keep their prepared image and any in-flight load. Only
        // closing a tab/pane should discard its background.
        let open: HashSet<i64> = self.workspace.open_sessions().into_iter().collect();
        self.backgrounds.retain(|id, _| open.contains(id));
        for &id in &shown {
            self.ensure_session(id, cx);
            self.history_clock += 1;
            self.history_recency.insert(id, self.history_clock);
        }
        for (&id, view) in &self.sessions {
            view.update(cx, |v, cx| {
                let visible = shown.contains(&id);
                if visible {
                    v.load(cx);
                    if !v.transcript.read(cx).is_visible() {
                        v.catch_up(cx);
                    }
                }
                v.follow_session(visible, cx);
                v.review
                    .update(cx, |review, cx| review.set_visible(visible, cx));
                v.transcript.update(cx, |t, cx| t.visible(visible, cx))
            });
        }
        self.trim_session_histories(&shown, cx);
    }
    fn add(&mut self, summary: Session, cx: &mut Context<Self>) {
        self.workspace.add_project(&summary.cwd);
        self.add_loaded(summary, cx);
    }
    /// Loading history must not turn every session directory into a rail project.
    fn add_loaded(&mut self, summary: Session, cx: &mut Context<Self>) {
        let id = summary.id;
        if self.sessions.contains_key(&id) {
            return;
        }
        self.session_summaries.insert(id, summary.clone());
        self.session_marks
            .insert(id, cx.new(|_| SessionMark::new(summary.provider.clone())));
        self.tab_marks
            .insert(id, cx.new(|_| SessionMark::tab(summary.provider.clone())));
        let appearance = self.appearance(&summary.cwd);
        let worktree = self.session_worktrees.get(&id).cloned().flatten();
        let view = cx.new(|cx| Conversation::new(summary, self.store.clone(), cx));
        view.update(cx, |view, cx| {
            // Events may arrive before the first asynchronous agent load. Seed
            // the indexed working directory so those events cannot erase it.
            view.restore_worktree(worktree, None, cx);
            view.draft_hint = self.draft_sessions.contains(&id);
            if let Some(bridge) = &self.app_bridge {
                view.set_app_environment(bridge.environment(id));
            }
            view.set_project_appearance(appearance, cx);
            view.transcript.update(cx, |transcript, cx| {
                transcript.apply_preferences(&self.workspace.preferences, cx)
            });
        });
        self.observations.push(cx.subscribe(
            &view,
            |this, _, _: &crate::conversation::SubagentsChanged, cx| {
                this.projects_frame.update(cx, |_, cx| cx.notify());
                this.notify_sidebar(cx);
            },
        ));
        self.observations
            .push(cx.subscribe(&view, move |this, _, _: &SessionChanged, cx| {
                let Some(view) = this.sessions.get(&id) else {
                    return;
                };
                let worktree = view.read(cx).settings.worktree_cwd.clone();
                // A session moved to (or off) a worktree the rail may not list yet.
                if this
                    .session_worktrees
                    .insert(id, worktree.clone())
                    .flatten()
                    != worktree
                {
                    this.invalidate_rail_worktrees(cx);
                }
                // A finished turn may have edited files or moved to a worktree.
                if this.workspace.active == Some(id) {
                    this.sync_git(cx);
                    this.git.update(cx, |git, cx| git.reload(cx));
                }
                this.sync_search_session(id, cx);
                this.sync_everywhere_session(id, cx);
                this.orchestration_session_changed(id, cx);
                this.automation_session_changed(id, cx);
                this.connect_session_changed(id, cx);
                this.sync_review_locks(cx);
                this.refresh_session_mark(id, cx);
                this.notification_session_changed(id, cx);
                this.update_usage_provider(cx);
                this.update_chat_visibility(cx);
                this.invalidate_chrome(cx);
                cx.notify();
            }));
        self.observations
            .push(cx.subscribe(&view, |this, _, transfer: &Transfer, cx| {
                this.transfer_response(transfer.clone(), cx)
            }));
        self.observe_fork(&view, id, cx);
        self.observations.push(cx.subscribe(
            &view,
            |this, view, event: &crate::conversation::MergeWorktree, cx| {
                // Merged on the next frame, which has the window the removal needs.
                let project = view.read(cx).summary.cwd.clone();
                this.worktree_ui
                    .pending_merges
                    .push((project, event.path.clone(), event.delete));
                cx.notify();
            },
        ));
        self.observations.push(cx.subscribe(
            &view,
            move |this, _, event: &crate::conversation::OpenSessionChanges, cx| {
                let tab = event.0.clone();
                // The card's pane takes focus, so its review opens beside it.
                this.pending_review = Some((id, tab));
                cx.notify();
            },
        ));
        self.observations
            .push(cx.observe(&view, move |this, _, cx| {
                if this
                    .session_preview
                    .as_ref()
                    .is_some_and(|preview| preview.id == id)
                {
                    this.sidebar_frame.update(cx, |_, cx| cx.notify());
                }
            }));
        self.observe_orchestration(&view, id, cx);
        self.observe_session_folders(&view, id, cx);
        self.observe_connect_session(&view, id, cx);
        self.observe_resume_session(&view, id, cx);
        self.sessions.insert(id, view);
        if !self.order.contains(&id) {
            self.order.push(id);
        }
    }
    /// SessionPane's reviewUndoLocked: another running session shares the checkout.
    fn sync_review_locks(&mut self, cx: &mut Context<Self>) {
        let running: Vec<(i64, String)> = self
            .sessions
            .iter()
            .filter(|(_, view)| view.read(cx).busy)
            .map(|(&id, view)| (id, view.read(cx).review.read(cx).session().1.to_owned()))
            .collect();
        for (&id, view) in &self.sessions {
            let review = view.read(cx).review.clone();
            let cwd = review.read(cx).session().1.to_owned();
            let locked = running
                .iter()
                .any(|(other, path)| *other != id && *path == cwd);
            review.update(cx, |review, cx| review.set_undo_locked(locked, cx));
        }
    }
    fn refresh_session_mark(&mut self, id: i64, cx: &mut Context<Self>) {
        let id = self.workspace.session_for_pane(id);
        self.plugin_agent_status(id, cx);
        let Some(view) = self.sessions.get(&id) else {
            return;
        };
        let session = view.read(cx);
        let busy = session.responding();
        let focused = self.workspace.active == Some(id);
        if busy {
            self.busy_sessions.insert(id);
            self.unseen_finished.remove(&id);
        } else if session.busy {
            // Explicit cancellation is already idle in the UI. The worker is
            // only finishing its save, so it must not announce a completed turn.
            self.busy_sessions.remove(&id);
            self.unseen_finished.remove(&id);
        } else if self.busy_sessions.remove(&id) && !focused && !session.summary.archived {
            self.unseen_finished.insert(id);
        }
        if focused || session.summary.archived {
            self.unseen_finished.remove(&id);
        }
        let state = if busy {
            MarkState::Working
        } else if self.unseen_finished.contains(&id) {
            MarkState::Done
        } else {
            MarkState::Idle
        };
        // A blocked turn is still busy, but the tab asks for attention first.
        let attention = session.needs_approval();
        let tab_state = if attention {
            MarkState::Attention
        } else {
            state
        };
        let provider = session.summary.provider.clone();
        let waking = (busy || attention).then(|| session.summary.cwd.clone());
        self.session_marks[&id].update(cx, |mark, cx| mark.set(&provider, state, cx));
        self.tab_marks[&id].update(cx, |mark, cx| mark.set(&provider, tab_state, cx));
        if let Some(project) = waking.filter(|project| self.project_asleep(project)) {
            // Waking reaches every chat; let this one finish updating first.
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |this, cx| this.wake_project(&project, cx));
            })
            .detach();
        }
    }
    fn toggle_archive(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.archiving.insert(id) {
            return;
        }
        self.close_preview(cx);
        let archived = !self.session_metadata(id, cx).summary.archived;
        let store = self.store.clone();
        let work = cx
            .background_executor()
            .spawn(async move { locked(&store)?.set_archived(id, archived) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.archiving.remove(&id);
                match result {
                    Ok(()) => {
                        if let Some(summary) = this.session_summaries.get_mut(&id) {
                            summary.archived = archived;
                        }
                        if let Some(view) = this.sessions.get(&id) {
                            view.update(cx, |session, cx| {
                                session.summary.archived = archived;
                                if archived {
                                    session.stop_if_busy(cx);
                                }
                            });
                        }
                        this.refresh_session_mark(id, cx);
                        // Archiving hides the session without a render here, and
                        // the badge would keep counting it until the next event.
                        this.reconcile_dock_badge(cx);
                        if archived && this.workspace.tab_of(id).is_some() {
                            this.close_pane(id, window, cx);
                        } else {
                            this.invalidate_chrome(cx);
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        this.error = Some(format!("Could not update archive: {error}"));
                        this.invalidate_chrome(cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        self.invalidate_chrome(cx);
    }
    fn transfer_response(&mut self, transfer: Transfer, cx: &mut Context<Self>) {
        use socode_core::{
            agent::{Handoff, Settings},
            response::{self, TransferKind},
        };
        let navigation_revision = self.navigation_revision;
        let store = self.store.clone();
        let target_kind = Kind::from_id(&transfer.target.provider);
        let account = crate::accounts::get(cx)
            .map(|center| center.read(cx).selected(target_kind, &transfer.cwd))
            .unwrap_or_default();
        let work = cx.background_executor().spawn(async move {
            let mut settings = Settings {
                account,
                revision: response::now_ms() * 1_000_000,
                model: transfer.target.model.clone(),
                effort: transfer.target.effort.clone(),
                model_settings: transfer.target.settings.clone(),
                access: transfer.settings.access,
                worktree_cwd: transfer.settings.worktree_cwd.clone(),
                ..Settings::default()
            };
            let prompt = if transfer.kind == TransferKind::SecondOpinion {
                Some(response::second_opinion(&transfer.from, &transfer.turn))
            } else {
                settings.handoff = Some(Handoff {
                    from: transfer.from.clone(),
                    brief: response::handoff(&transfer.through),
                });
                None
            };
            let mut summary = locked(&store)?.create(&transfer.target.provider, &transfer.cwd)?;
            summary.title = if transfer.kind == TransferKind::SecondOpinion {
                "Second opinion".into()
            } else {
                transfer.title
            };
            locked(&store)?.title(summary.id, &summary.title)?;
            locked(&store)?.configure_agent(summary.id, &summary.provider, &settings)?;
            Ok::<_, String>((summary, settings, prompt))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((summary, settings, prompt)) => {
                    let id = summary.id;
                    this.add(summary, cx);
                    this.sessions[&id]
                        .update(cx, |view, cx| view.install_transfer(settings, prompt, cx));
                    this.order.retain(|s| *s != id);
                    this.order.insert(0, id);
                    if this.navigation_revision == navigation_revision {
                        this.activate_session(id, window, cx);
                    }
                }
                Err(error) => {
                    this.error = Some(error);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn notify_sidebar(&self, cx: &mut Context<Self>) {
        self.sidebar_list.invalidate_structure();
        self.sidebar_frame.update(cx, |_, cx| cx.notify());
    }
    fn invalidate_chrome(&self, cx: &mut Context<Self>) {
        self.notify_sidebar(cx);
        if self.workspace.classic_layout {
            self.projects_frame.update(cx, |_, cx| cx.notify());
        }
    }
    fn reveal_active_tab(&self, _: &App) {
        if self.workspace.classic_layout {
            self.reveal_active_project_rail();
        }
    }
    /// Sidebar.tsx's `gitRoot`: the active session's worktree or folder.
    fn sync_git(&mut self, cx: &mut Context<Self>) {
        self.classic_sidebar_tab = self
            .workspace
            .classic_sidebar_tabs
            .get(&self.workspace.project)
            // Chats lists its conversations and nothing else.
            .filter(|_| !self.workspace.in_chats())
            .map(|id| classic_sidebar::ClassicSidebarTab::from_id(id))
            .unwrap_or_default();
        let session = self
            .workspace
            .active
            .and_then(|id| self.sessions.get(&self.workspace.session_for_pane(id)))
            .map(|view| {
                let view = view.read(cx);
                (
                    view.settings
                        .worktree_cwd
                        .clone()
                        .unwrap_or_else(|| view.summary.cwd.clone()),
                    Kind::from_id(&view.summary.provider),
                )
            });
        let (project, provider) = match session {
            Some((cwd, kind)) => (cwd, Some(kind)),
            None => (self.working_copy().to_owned(), None),
        };
        self.git.update(cx, |git, cx| git.set_project(project, cx));
        if let (Some(panel), Some(kind)) = (&self.right_panel, provider) {
            let changes = panel.read(cx).changes.clone();
            changes.update(cx, |c, cx| c.set_text_provider(kind, cx));
        }
        self.sync_right_panel(cx);
    }
    /// App.tsx's `insetRightPanelShown`: open (or sliding shut), over a
    /// project, and not covered by an app view.
    fn right_panel_shown(&self, cx: &App) -> bool {
        (self.workspace.right_panel_open || self.right_slide.is_some())
            && (!self.workspace.classic_layout
                || self.project_rail_tree_on()
                || self.mono_active(cx))
            && !self.settings_fill_window()
            && (self.mono_active(cx)
                || (self.git.read(cx).available() && !self.workspace.in_chats()))
    }
    fn sync_right_panel(&mut self, cx: &mut Context<Self>) {
        crate::open_projects::publish(&self.workspace.projects, cx);
        let opening = self.right_slide.as_ref().is_some_and(PaneSlide::opening);
        let shown = !self.mono_active(cx)
            && (!self.workspace.classic_layout || self.project_rail_tree_on())
            && self.workspace.right_panel_open
            && !self.settings_fill_window()
            && !opening;
        if let Some(panel) = &self.right_panel {
            let sidebar_tab = (self.workspace.classic_layout
                && self.session_sidebar_available(cx)
                && self.workspace.sidebar_visible
                && !self.settings_fill_window())
            .then(|| self.classic_sidebar_tab.tool_tab())
            .flatten();
            panel.update(cx, |p, cx| {
                p.set_shown(shown, cx);
                p.set_sidebar_tab(sidebar_tab, cx);
            });
        }
    }
    fn select_classic_sidebar_tab(
        &mut self,
        tab: classic_sidebar::ClassicSidebarTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_right_panel(window, cx);
        self.leave_app_views(cx);
        self.close_app_search(window, cx);
        if let Some(monos) = self.monos.clone() {
            monos.update(cx, |monos, cx| monos.close(cx));
        }
        self.classic_sidebar_tab = tab;
        self.workspace
            .classic_sidebar_tabs
            .insert(self.workspace.project.clone(), tab.id().into());
        self.close_preview(cx);
        self.sidebar_auto_hidden = false;
        self.set_sidebar_visible(true, cx);
        self.sync_right_panel(cx);
        self.notify_sidebar(cx);
        self.persist(cx);
        cx.notify();
    }
    fn classic_tool_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(panel) = &self.right_panel else {
            return div().into_any_element();
        };
        let panel = panel.read(cx);
        match self.classic_sidebar_tab {
            classic_sidebar::ClassicSidebarTab::Files => panel
                .explorer
                .clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
            classic_sidebar::ClassicSidebarTab::Changes => panel
                .changes
                .clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
            classic_sidebar::ClassicSidebarTab::Sessions => div().into_any_element(),
        }
    }
    fn toggle_right_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_right_panel_open(!self.workspace.right_panel_open, window, cx);
    }
    fn set_right_panel_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if (!self.mono_active(cx) && !self.git.read(cx).available())
            || self.workspace.right_panel_open == open
        {
            return;
        }
        let details_focus =
            if let Some(monos) = self.monos.as_ref().filter(|m| m.read(cx).active.is_some()) {
                Some(monos.read(cx).details.focus_handle(cx))
            } else {
                self.right_panel.as_ref().map(|p| p.focus_handle(cx))
            };
        if !open
            && details_focus
                .as_ref()
                .is_some_and(|focus| focus.contains_focused(window, cx))
        {
            self.focus_active(window, cx);
        }
        let full = self.right_panel_width();
        let to = if open { full } else { 0. };
        self.workspace.right_panel_open = open;
        let previous = self.right_slide.take();
        self.right_slide = (!cx.reduce_motion()).then(|| match previous {
            Some(slide) => slide.retarget(to, std::time::Instant::now()),
            None => PaneSlide::new(if open { 0. } else { full }, to, full),
        });
        self.sync_right_panel(cx);
        if open
            && !self.mono_active(cx)
            && let Some(panel) = self.right_panel.clone()
        {
            panel.update(cx, |p, cx| p.focus_pane(window, cx));
        }
        self.fit_sidebar(cx);
        self.persist(cx);
        cx.notify();
    }
    /// Runs a Git action from the menu bar against the Changes panel, which
    /// exists (hidden) even in views that do not show it.
    fn git_tool(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(
            &mut crate::changes::Changes,
            &mut Window,
            &mut Context<crate::changes::Changes>,
        ),
    ) {
        self.ensure_right_panel(window, cx);
        let Some(changes) = self
            .right_panel
            .as_ref()
            .map(|p| p.read(cx).changes.clone())
        else {
            return;
        };
        let anchor = self.git_anchor.clone();
        let blocked = self.agent_blocking_git(cx);
        changes.update(cx, |changes, cx| {
            changes.footer_anchor = anchor;
            changes.set_blocked(blocked, cx);
            run(changes, window, cx)
        });
    }
    /// The title of an agent that is working in the project's checkout, whose
    /// files a branch switch, merge or update would change under it. Sessions
    /// in their own worktrees are not affected.
    fn agent_blocking_git(&self, cx: &App) -> Option<String> {
        let project = self.git.read(cx).project().to_owned();
        self.agent_working_in(&project, cx)
    }
    /// The same for any checkout, by its folder.
    fn agent_working_in(&self, project: &str, cx: &App) -> Option<String> {
        if project.is_empty() {
            return None;
        }
        self.sessions.values().find_map(|session| {
            let view = session.read(cx);
            if view.summary.archived || !view.responding() {
                return None;
            }
            let cwd = view
                .settings
                .worktree_cwd
                .as_deref()
                .unwrap_or(&view.summary.cwd);
            crate::changes::checkouts_overlap(project, cwd).then(|| view.display_title())
        })
    }
    /// Checks a pull request's branch out in its project, unless an agent is
    /// working in that checkout.
    pub(super) fn checkout_pr(&mut self, item: socode_core::inbox::Item, cx: &mut Context<Self>) {
        let Some(inbox) = self.inbox.clone() else {
            return;
        };
        let project = item.project_path.clone();
        if let Some(agent) = self.agent_working_in(&project, cx) {
            let message = format!(
                "Can't switch branches while \"{agent}\" is working in this checkout. Wait for it to finish or stop it first."
            );
            inbox.update(cx, |inbox, cx| inbox.finish_checkout(Err(message), cx));
            return;
        }
        inbox.update(cx, |inbox, cx| inbox.begin_checkout(cx));
        let (repo, number) = (item.repo.clone(), item.number);
        let work = cx.background_executor().spawn(async move {
            socode_core::inbox::pr_checkout(std::path::Path::new(&project), &repo, number)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                // The footer and the Changes panel follow the new branch.
                this.git.update(cx, |git, cx| git.changed(cx));
                if let Some(inbox) = this.inbox.clone() {
                    inbox.update(cx, |inbox, cx| inbox.finish_checkout(result, cx));
                }
            });
        })
        .detach();
    }
    /// Keeps the Changes panel's guard current as sessions start and stop.
    fn sync_git_guard(&mut self, cx: &mut Context<Self>) {
        let Some(changes) = self
            .right_panel
            .as_ref()
            .map(|p| p.read(cx).changes.clone())
        else {
            return;
        };
        let blocked = self.agent_blocking_git(cx);
        changes.update(cx, |changes, cx| changes.set_blocked(blocked, cx));
    }
    /// The branch button in the footer: where this checkout stands, and how to
    /// change it, whatever the right panel is showing.
    pub(super) fn git_branch_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.workspace.project.is_empty() {
            return None;
        }
        let git = self.git.read(cx);
        let index = git.index.as_ref()?;
        let branch = index.branch.clone()?;
        let (ahead, behind) = (index.ahead, index.behind);
        let dirty = !index.files.is_empty();
        let open = self
            .right_panel
            .as_ref()
            .is_some_and(|p| p.read(cx).changes.read(cx).footer_picker_open());
        let blocked = self.agent_blocking_git(cx).is_some();
        let classic = self.workspace.boxy_layout();
        Some(
            div()
                .id("footer-git-branch")
                .role(Role::Button)
                .aria_label(SharedString::from(format!(
                    "Branch {branch}. Switch branch"
                )))
                .aria_expanded(open)
                .relative()
                .h(px(20.))
                .px(px(if classic { 6. } else { 8. }))
                .map(|d| {
                    if classic {
                        d.rounded_md()
                    } else {
                        d.rounded_full()
                    }
                })
                .max_w(px(260.))
                .min_w_0()
                .mr(px(terminal_dock::FOOTER_GAP))
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .text_size(px(11.))
                .cursor_pointer()
                .text_color(content(if open { 1. } else { 0.55 }))
                .when(open, |d| d.bg(content(0.08)))
                .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
                .child(self.git_anchor.probe())
                .child(icon("git-branch", 12.).text_color(content(0.55)))
                .child(div().min_w_0().truncate().child(branch))
                .when(behind > 0, |d| {
                    d.child(div().text_color(content(0.45)).child(format!("↓{behind}")))
                })
                .when(ahead > 0, |d| {
                    d.child(div().text_color(content(0.45)).child(format!("↑{ahead}")))
                })
                .when(dirty, |d| {
                    d.child(div().size(px(5.)).rounded_full().bg(content(0.4)))
                })
                .when(blocked, |d| {
                    d.child(div().size(px(6.)).rounded_full().bg(rgb(0xfbbf24)))
                })
                .child(icon("chevron-down", 11.).text_color(content(0.45)))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.git_tool(window, cx, |changes, window, cx| {
                        changes.toggle_branch_picker(
                            crate::changes::BranchPlace::Footer,
                            window,
                            cx,
                        )
                    })
                }))
                .into_any_element(),
        )
    }
    fn git_overlays(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.right_panel
            .as_ref()
            .map(|panel| panel.read(cx).changes.clone())
            .map(|changes| changes.update(cx, |changes, cx| changes.overlays(window, cx)))
            .unwrap_or_default()
    }

    fn ensure_right_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.right_panel.is_some() {
            return;
        }
        let git = self.git.clone();
        let (tab, order) = (
            self.workspace.right_panel_tab,
            self.workspace.right_panel_tabs.clone(),
        );
        let strip = self.workspace.right_panel_strip.clone();
        let hidden = self.workspace.right_panel_hidden.clone();
        let panel = cx.new(|cx| {
            let mut panel = RightPanel::new(git, tab, order, window, cx);
            panel.set_strip(strip, cx);
            panel.set_hidden_tabs(hidden, cx);
            panel
        });
        let explorer = panel.read(cx).explorer.clone();
        let database_dir = self.database_dir.clone();
        explorer.update(cx, |explorer, _| explorer.database_dir = database_dir);
        let follow = cx.entity().downgrade();
        cx.defer(move |cx| {
            // The panel is in place by then; the file already in front is
            // its first row to show.
            let _ = follow.update(cx, |this, cx| this.follow_front_file(cx));
        });
        self.observations.push(cx.subscribe(
            &explorer,
            |this, _, _: &crate::explorer::ToggleExcluded, cx| {
                let on = !this.workspace.preferences.show_excluded_files;
                this.workspace.preferences.show_excluded_files = on;
                this.apply_preferences(cx);
                this.persist(cx);
                this.sync_settings(cx);
                cx.notify();
            },
        ));
        self.observations.push(cx.subscribe(
            &explorer,
            |this, _, event: &crate::explorer::FileActionError, cx| {
                this.notification_state
                    .file_error
                    .update(cx, |notice, cx| notice.set_message(event.0.clone(), cx));
                cx.notify();
            },
        ));
        self.observations.push(cx.subscribe_in(
            &explorer,
            window,
            |this, _, event: &crate::explorer::ShowFileHistory, window, cx| {
                this.open_file_history(event.cwd.clone(), event.path.clone(), None, window, cx);
            },
        ));
        self.observations.push(cx.subscribe_in(
            &explorer,
            window,
            |this, _, event: &crate::explorer::OpenFile, window, cx| {
                let row = window.focused(cx);
                this.open_review_tab(
                    crate::review::ReviewTab::File {
                        cwd: this.git.read(cx).project().into(),
                        path: event.path.clone(),
                    },
                    OpenIn::preview(event.preview),
                    window,
                    cx,
                );
                // A single click only previews: the keyboard stays on the
                // row, so Delete, Copy and the arrows act on the file and
                // not on its text. A double click or Enter moves into it.
                if event.preview
                    && let Some(row) = row
                {
                    window.focus(&row, cx);
                }
            },
        ));
        self.observations.push(cx.subscribe(
            &explorer,
            |this, _, event: &crate::explorer::SendFileToDatabase, cx| {
                this.send_file_to_database(event.path.clone(), event.source.clone(), cx)
            },
        ));
        self.observations.push(cx.subscribe_in(
            &explorer,
            window,
            |this, _, event: &crate::explorer::OpenSearchMatch, window, cx| {
                // A match in another open project opens in that project.
                let cwd = this.switch_to_file_project(&event.matched.path, window, cx);
                this.open_review_tab(
                    crate::review::ReviewTab::File {
                        cwd,
                        path: event.matched.path.clone(),
                    },
                    OpenIn::preview(!event.pin),
                    window,
                    cx,
                );
                if let Some(pane) = this.active_review(cx) {
                    pane.update(cx, |pane, cx| {
                        pane.navigate_file(
                            event.matched.line as usize,
                            event.matched.column as usize,
                            cx,
                        )
                    });
                }
            },
        ));
        let worktrees = panel.read(cx).worktrees.clone();
        let store = self.store.clone();
        worktrees.update(cx, |pane, _| pane.set_store(store));
        self.observations.push(cx.subscribe_in(
            &worktrees,
            window,
            |this, _, event: &crate::worktrees_pane::WorktreesPaneEvent, window, cx| {
                use crate::worktrees_pane::WorktreesPaneEvent as E;
                // The rail's project, not the checkout the panel happens to show.
                let rail_project = this.workspace.project.clone();
                match event {
                    E::Open { path, .. } => {
                        if socode_core::files::path_key(path)
                            == socode_core::files::path_key(&rail_project)
                        {
                            this.select_worktree(None, window, cx);
                        } else {
                            this.select_rail_worktree(rail_project, path.clone(), window, cx);
                        }
                    }
                    E::Merge {
                        project,
                        path,
                        delete,
                    } => this.merge_worktree(
                        worktree_merge::MergeRequest {
                            project: project.clone(),
                            path: path.clone(),
                            delete: *delete,
                            force: false,
                            done: None,
                            caller: None,
                        },
                        window,
                        cx,
                    ),
                    E::Delete { project, path } => {
                        this.open_delete_worktree_dialog(project.clone(), path.clone(), window, cx)
                    }
                    E::Create => this.open_create_worktree_dialog(
                        rail_project,
                        String::new(),
                        worktree_create::WorktreeOrigin::Rail,
                        window,
                        cx,
                    ),
                }
            },
        ));
        let changes = panel.read(cx).changes.clone();
        self.observations
            .push(cx.subscribe(&panel, |this, _, event: &PanelEvent, cx| {
                match event {
                    PanelEvent::Tab(tab) => {
                        this.workspace.right_panel_tab = *tab;
                    }
                    PanelEvent::Reordered(order) => this.workspace.right_panel_tabs = order.clone(),
                    PanelEvent::Strip(strip) => this.workspace.right_panel_strip = strip.clone(),
                    PanelEvent::Hidden(hidden) => {
                        this.workspace.right_panel_hidden = hidden.clone();
                        this.invalidate_chrome(cx);
                        cx.notify();
                    }
                }
                this.persist(cx);
            }));
        self.observations.push(cx.subscribe_in(
            &changes,
            window,
            |this, _, event: &crate::changes::ChangesEvent, window, cx| match event {
                crate::changes::ChangesEvent::Overlays => cx.notify(),
                crate::changes::ChangesEvent::ShowPullRequest(pr) => {
                    this.reveal_pull_request(pr.clone(), window, cx)
                }
                crate::changes::ChangesEvent::OpenProject(path) => {
                    this.select_project(path.clone(), window, cx)
                }
                crate::changes::ChangesEvent::AllProjects(_) => {}
                crate::changes::ChangesEvent::Reveal => {
                    this.set_right_panel_open(true, window, cx);
                    if let Some(panel) = this.right_panel.clone() {
                        panel.update(cx, |panel, cx| {
                            panel.select(crate::right_panel::RightTab::Changes, cx)
                        });
                    }
                }
                crate::changes::ChangesEvent::OpenDiff { cwd, path, staged } => {
                    // Clicking a file in the Commit panel opens its preview tab
                    // without taking keyboard focus away from the file list, so
                    // list shortcuts (Git: Show Diff, ⌘⌥A, ⌘⌥Z) keep targeting it.
                    let list_focus = window.focused(cx);
                    this.open_review_tab(
                        crate::review::ReviewTab::Changes {
                            cwd: cwd.clone(),
                            path: path.clone(),
                            staged: *staged,
                        },
                        OpenIn::PREVIEW,
                        window,
                        cx,
                    );
                    if let Some(focus) = list_focus {
                        window.focus(&focus, cx);
                    }
                }
            },
        ));
        let history = panel.read(cx).history.clone();
        self.observations.push(cx.subscribe_in(
            &history,
            window,
            |this, _, event: &crate::history::HistoryEvent, window, cx| {
                let crate::history::HistoryEvent::OpenCommit {
                    cwd,
                    sha,
                    short_sha,
                    subject,
                } = event;
                this.open_review_tab(
                    crate::review::ReviewTab::Commit {
                        cwd: cwd.clone(),
                        sha: sha.clone(),
                        short_sha: short_sha.clone(),
                        subject: subject.clone(),
                    },
                    OpenIn::PREVIEW,
                    window,
                    cx,
                );
            },
        ));
        self.right_panel = Some(panel);
        self.sync_git(cx);
    }
    /// The active tab's review pane, created from its saved state.
    fn unsaved_files(&self, cx: &App) -> bool {
        self.reviews
            .values()
            .any(|pane| pane.read(cx).unsaved_files(cx))
    }
    fn unsaved_paths(&self, cx: &App) -> HashSet<String> {
        self.reviews
            .values()
            .flat_map(|pane| pane.read(cx).unsaved_paths(cx))
            .collect()
    }
    fn focused_editor_path(&self, window: &Window, cx: &App) -> Option<String> {
        for pane in self.reviews.values() {
            let pane = pane.read(cx);
            if let Some(editor) = pane.active_editor() {
                let editor = editor.read(cx);
                if editor.focus_handle(cx).contains_focused(window, cx)
                    || editor.input.focus_handle(cx).contains_focused(window, cx)
                {
                    return Some(editor.path.clone());
                }
            }
        }
        None
    }
    fn open_replace_in_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        if let Some(open) = &self.replace_in_files {
            let view = open.view.clone();
            view.update(cx, |view, cx| view.focus(window, cx));
            return;
        }
        let file = self.focused_editor_path(window, cx);
        let restore = window.focused(cx);
        if self.everywhere.is_some() {
            self.close_everywhere(window, cx);
        }
        if self.palette.is_some() {
            self.close_palette(window, cx);
        }
        self.close_menu(cx);
        self.close_preview(cx);
        if self.app_search.as_ref().is_some_and(|s| s.panel) {
            self.close_app_search(window, cx);
        }
        let cwd = self.git.read(cx).project().to_owned();
        let initial_query = self.saved_replace_query.clone();
        let unsaved = self.unsaved_paths(cx);
        let view = cx.new(|cx| {
            crate::replace_in_files::ReplaceInFilesDialog::new(
                cwd,
                file,
                initial_query,
                unsaved,
                cx,
            )
        });
        let events = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &crate::replace_in_files::Event, window, cx| {
                use crate::replace_in_files::Event as E;
                match event {
                    E::Close => this.close_replace_in_files(window, cx),
                    E::OpenFile { matched, .. } => {
                        let matched = matched.clone();
                        this.close_replace_in_files(window, cx);
                        let cwd = this.switch_to_file_project(&matched.path, window, cx);
                        this.open_file_at(
                            cwd,
                            matched.path,
                            Some((matched.line as usize, matched.column as usize)),
                            window,
                            cx,
                        );
                    }
                    E::OpenInFindWindow(query) => {
                        let query = query.clone();
                        this.close_replace_in_files(window, cx);
                        this.find_in_panel(query, window, cx);
                    }
                }
            },
        );
        view.update(cx, |view, cx| view.focus(window, cx));
        self.replace_in_files = Some(ReplaceOpen {
            view,
            restore,
            _events: events,
        });
        cx.notify();
    }
    fn close_replace_in_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.replace_in_files.take() {
            self.saved_replace_query = open.view.read(cx).draft_query(cx);
            if let Some(restore) = open.restore {
                window.focus(&restore, cx);
            } else {
                self.focus_active(window, cx);
            }
        }
        cx.notify();
    }
    fn replace_in_files_modal(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.replace_in_files.as_ref()?;
        let viewport = window.viewport_size();
        let width = crate::replace_in_files::modal_width(viewport.width.as_f32());
        let anchor = Anchor::Point(gpui::point(
            px((viewport.width.as_f32() - width) / 2.),
            px((viewport.height.as_f32() * 0.08).clamp(24., 72.)),
        ));
        let weak = cx.weak_entity();
        Some(
            div()
                .absolute()
                .size_full()
                .child(crate::modal::scrim("replace-in-files-scrim"))
                .child(
                    popover("replace-in-files-popover", anchor)
                        .modal_surface(self.workspace.boxy_layout())
                        .width(width)
                        .gap(0.)
                        .priority(80)
                        .on_dismiss(move |window, cx| {
                            let _ =
                                weak.update(cx, |this, cx| this.close_replace_in_files(window, cx));
                        })
                        .child(open.view.clone()),
                )
                .into_any_element(),
        )
    }
    /// Steps the interface scale one notch up or down, or resets it with 0.
    fn step_ui_scale(&mut self, step: i32, cx: &mut Context<Self>) {
        use crate::settings::UI_SCALE_PERCENTS;
        let current = self.workspace.preferences.ui_scale;
        let next = match step {
            0 => Some(100),
            1 => UI_SCALE_PERCENTS.into_iter().find(|&p| p > current),
            _ => UI_SCALE_PERCENTS.into_iter().rev().find(|&p| p < current),
        }
        .unwrap_or(current);
        if next == current {
            return;
        }
        self.workspace.preferences.ui_scale = next;
        self.apply_preferences(cx);
        self.sync_settings(cx);
        self.persist(cx);
        cx.notify();
    }
    /// The interface scale as a window zoom, applied after the frame that
    /// noticed it so layout never runs against a viewport that changes mid-draw.
    fn sync_ui_scale(&self, window: &mut Window, cx: &mut Context<Self>) {
        let zoom = self.workspace.preferences.ui_scale.clamp(50, 200) as f32 / 100.;
        if (window.content_zoom() - zoom).abs() < f32::EPSILON {
            return;
        }
        window.defer(cx, move |window, cx| {
            window.set_content_zoom(zoom, cx);
            #[cfg(target_os = "macos")]
            {
                let height = crate::theme::TITLE_BAR_HEIGHT;
                window.set_traffic_light_position(crate::traffic_lights::position(zoom, height));
                crate::traffic_lights::pin(window, height);
            }
        });
    }
    /// The native stand-in for the web app's Reload: restart the process.
    /// Unlike a webview reload this stops running agents and terminals, so it
    /// always asks first.
    fn request_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quit_prompted {
            return;
        }
        self.quit_prompted = true;
        let detail = if self.unsaved_files(cx) {
            "Running agents and terminals will stop, and unsaved file edits will be lost."
        } else {
            "Running agents and terminals will stop."
        };
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Reload SOCode?",
            Some(detail),
            &["Reload", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.quit_prompted = false;
                if matches!(answer, Ok(0)) {
                    crate::restart(cx);
                }
            });
        })
        .detach();
    }
    pub(crate) fn request_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.unsaved_files(cx) {
            crate::quit(cx);
            return;
        }
        if self.quit_prompted {
            return;
        }
        self.quit_prompted = true;
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Quit with unsaved file edits?",
            Some("Save your files before quitting to keep your changes."),
            &["Quit Without Saving", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.quit_prompted = false;
                if matches!(answer, Ok(0)) {
                    crate::quit(cx);
                }
            });
        })
        .detach();
    }
    pub(crate) fn open_path(&mut self, raw: String, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self.git.read(cx).project().to_owned();
        let (path, location) = crate::file_editor::file_location(&raw, &cwd);
        // A reference like `utils.py` names a file somewhere below the
        // project, not in its root: look for it before giving up.
        // Chips in a reply arrive already joined to the project
        // root, so what counts is a missing path inside it.
        let loose =
            std::path::Path::new(&path).starts_with(&cwd) && !std::path::Path::new(&path).exists();
        // In Browser mode a page (HTML, PDF, an image) opens as a
        // tab there; any other file in Dev mode's editor, shown.
        if self.browser_mode() && !loose {
            // A file a plugin editor opens (a drawing in an
            // .excalidraw.svg) goes to that editor, not a page.
            let plugin_edits = cx
                .try_global::<crate::plugins::Plugins>()
                .is_some_and(|p| p.editor_for(&path).is_some());
            if !plugin_edits && let Some(url) = browse_copilot::browsable_file_url(&path) {
                self.browse_new_tab(Some(url), None, true, window, cx);
                return;
            }
            self.set_mode(crate::modes::AppMode::Dev, window, cx);
        }
        if loose {
            self.open_loose_reference(raw, cwd, window, cx);
        } else {
            self.open_file_at(cwd, path, location, window, cx);
        }
    }
    fn active_review(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::review::ReviewPane>> {
        let id = self.workspace.active?;
        self.review_for(id, cx)
    }
    fn review_for(
        &mut self,
        id: i64,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::review::ReviewPane>> {
        if let Some(review) = self.reviews.get(&id) {
            return Some(review.clone());
        }
        let state = self.workspace.reviews.get(&id)?.clone();
        if state.tabs.is_empty() {
            self.workspace.reviews.remove(&id);
            return None;
        }
        Some(self.make_review(id, state, cx))
    }
    fn make_review(
        &mut self,
        id: i64,
        state: crate::review::ReviewState,
        cx: &mut Context<Self>,
    ) -> Entity<crate::review::ReviewPane> {
        use crate::review::ReviewEvent;
        let git = self.git.clone();
        let review = cx.new(|cx| {
            let mut pane = crate::review::ReviewPane::new(git, state, cx);
            // The group strip stands for the file pane's own tab row.
            pane.show_strip = false;
            pane
        });
        self.observations.push(cx.subscribe(
            &review,
            move |this, review, event: &ReviewEvent, cx| {
                let Some(id) = this
                    .reviews
                    .iter()
                    .find_map(|(id, pane)| (pane == &review).then_some(*id))
                else {
                    return;
                };
                match event {
                    ReviewEvent::WordWrap(wrap) => {
                        this.workspace.preferences.file_word_wrap = *wrap;
                        this.apply_preferences(cx);
                        this.sync_settings(cx);
                        this.persist(cx);
                    }
                    ReviewEvent::Changed => {
                        let state = review.read(cx).state.clone();
                        // A closed last tab never comes back as an empty pane.
                        if state.tabs.is_empty() {
                            return;
                        }
                        this.workspace.reviews.insert(id, state);
                        this.follow_front_file(cx);
                        this.persist(cx);
                    }
                    ReviewEvent::ShowInExplorer(path) => {
                        this.pending_explorer_reveal = Some(path.clone());
                        cx.notify();
                    }
                    ReviewEvent::FileHistory { cwd, path, request } => {
                        this.pending_file_history =
                            Some((cwd.clone(), path.clone(), request.clone()));
                        cx.notify();
                    }
                    ReviewEvent::Comment(text) => {
                        let owner = this.workspace.session_for_pane(id);
                        this.add_to_chat(owner, text, cx);
                    }
                    ReviewEvent::SendToDatabase {
                        path,
                        source,
                        text,
                        first_line,
                        last_line,
                        run,
                    } => {
                        this.pending_database_sends
                            .push(database_send::DbSend::Text {
                                path: path.clone(),
                                source: source.clone(),
                                text: text.clone(),
                                lines: Some((*first_line, *last_line)),
                                run: *run,
                            });
                        cx.notify();
                    }
                    ReviewEvent::Empty => this.close_review(id, cx),
                    ReviewEvent::Permanent => {
                        this.keep_preview(id, cx);
                        this.persist(cx);
                    }
                }
                cx.notify();
            },
        ));
        self.reviews.insert(id, review.clone());
        review
    }
    /// openChangesTab / openCommitTab: a file pane of its own, for good.
    fn open_review(
        &mut self,
        tab: crate::review::ReviewTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_review_tab(tab, OpenIn::default(), window, cx);
    }
    /// A file pane's last tab closed: the pane closes as a tab of its group.
    fn close_review(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(review) = self.reviews.get(&id).cloned() else {
            return;
        };
        if self.workspace.tab_of(id).is_some() {
            self.remember_closed_tab(id, cx);
        }
        self.reviews.remove(&id);
        review.update(cx, |r, cx| r.cache_closed(cx));
        self.workspace.reviews.remove(&id);
        if self.workspace.active == Some(id) {
            self.review_focused = false;
        }
        // The event has no Window; close the pane once one is at hand.
        cx.spawn(async move |this, cx| {
            let _ = this.update_in(cx, |this, window, cx| {
                if this.workspace.tab_of(id).is_none() || this.reviews.contains_key(&id) {
                    return;
                }
                this.close_pane(id, window, cx);
            });
        })
        .detach();
        self.fit_sidebar(cx);
        self.persist(cx);
        cx.notify();
    }
    /// requestAddToChat(text, "plain"): appended to the tab's draft as its
    /// own paragraph.
    fn add_to_chat(&mut self, id: i64, text: &str, cx: &mut Context<Self>) {
        let Some(view) = self.ensure_session(id, cx) else {
            return;
        };
        let input = view.read(cx).input.clone();
        if input.read(cx).is_composing() {
            return;
        }
        input.update(cx, |input, cx| {
            let draft = input.content.to_string();
            let separator = if draft.is_empty() || draft.ends_with("\n\n") {
                ""
            } else if draft.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            input.replace_all(format!("{draft}{separator}{}\n\n", text.trim()), cx);
        });
        self.pending_composer_focus = Some(id);
        self.pending_chat_reveal = Some(id);
        cx.notify();
    }
    /// The card's workspace: the active tab's pane tree, every group with
    /// its strip.
    fn workspace_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // An app view, Search or Mono tab is not the sleeping project's.
        if self.focused_view().is_none()
            && let Some(screen) = self.project_sleep_screen(cx)
        {
            return screen;
        }
        if let Some(screen) = self.empty_workspace_screen(cx) {
            return screen;
        }
        let Some(id) = self.workspace.active else {
            return div().size_full().into_any_element();
        };
        let tab = self.workspace.tab_of(id).unwrap_or(id);
        let leaves = self.workspace.layout(tab).leaves();
        self.pane_tree(tab, leaves, window, cx)
    }
    /// PaneTree.tsx: absolutely placed panes, each group's strip over its
    /// visible tab, sashes on shared edges and a drop hint on the pane under
    /// a drag.
    fn pane_tree(
        &mut self,
        tab: i64,
        leaves: Vec<LayoutLeaf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = self.pane_bounds.get().map_or((800., 600.), |b| {
            (b.size.width.as_f32(), b.size.height.as_f32())
        });
        let motion = match self.pane_motion.as_ref().filter(|m| m.tab == tab) {
            Some(motion) => {
                let (t, done) = motion.slide.at(std::time::Instant::now());
                if done {
                    self.pane_motion = None;
                    None
                } else {
                    window.request_animation_frame();
                    Some(t)
                }
            }
            None => {
                self.pane_motion = None;
                None
            }
        };
        let dragging = self
            .pane_drag
            .as_ref()
            .filter(|d| d.active)
            .map(|d| d.source.session());
        let leaving = match (motion, self.pane_motion.as_ref()) {
            (Some(_), Some(m)) => m.leaving.clone(),
            _ => Vec::new(),
        };
        let t = motion.unwrap_or(1.);
        let ids: Vec<i64> = leaves.iter().map(|leaf| leaf.id).collect();
        self.sync_strips(&ids);
        let titlebar = self.strips_titlebar;
        let insets = if titlebar {
            self.strip_insets(window, cx)
        } else {
            (0., 0.)
        };
        let many = leaves.len() > 1;
        let focused = self
            .workspace
            .active
            .and_then(|id| self.workspace.visible_of(id));
        // A sliding pane holds its full size against the edge it rides; its
        // neighbours rewrap as they give way.
        let pinned = |leaf: &LayoutLeaf, edge: Edge, surface: AnyElement| {
            div()
                .absolute()
                .w(px(leaf.rect.w * size.0))
                .h(px(leaf.rect.h * size.1))
                .map(|d| match edge {
                    Edge::Left => d.top_0().right_0(),
                    Edge::Top => d.left_0().bottom_0(),
                    Edge::Right | Edge::Bottom => d.top_0().left_0(),
                })
                .flex()
                .flex_col()
                .child(surface)
        };
        let frame = |id: i64, rect: Rect| {
            div()
                .id(("pane", id as usize))
                .debug_selector(move || format!("pane-{id}"))
                .absolute()
                .left(gpui::relative(rect.x))
                .top(gpui::relative(rect.y))
                .w(gpui::relative(rect.w))
                .h(gpui::relative(rect.h))
                .overflow_hidden()
                .flex()
                .flex_col()
                .border_color(crate::right_panel::stroke())
                .when(rect.x > 0.001, |d| d.border_l_1())
                .when(rect.y > 0.001, |d| d.border_t_1())
        };
        let mut panes = Vec::with_capacity(leaves.len() + leaving.len());
        for leaf in &leaves {
            let id = leaf.id;
            let (rect, entering) = match (motion, self.pane_motion.as_ref()) {
                (Some(t), Some(m)) => (
                    m.from
                        .get(&id)
                        .copied()
                        .unwrap_or(leaf.rect)
                        .lerp(leaf.rect, t),
                    m.entering.get(&id).copied(),
                ),
                _ => (leaf.rect, None),
            };
            // The strips along the window's top are its title bar.
            let r = leaf.rect;
            let top = titlebar && r.y <= 0.001;
            let lead = if top && r.x <= 0.001 { insets.0 } else { 0. };
            let trail = if top && r.x + r.w >= 0.999 {
                insets.1
            } else {
                0.
            };
            let width = match entering {
                Some(_) => r.w * size.0,
                None => rect.w * size.0,
            };
            let strip = self.group_strip(id, width, top, (lead, trail), window, cx);
            // The strip in the window's top-left corner heads the title bar.
            let strip = if top && r.x <= 0.001 {
                div()
                    .debug_selector(|| "title-tab-strip".into())
                    .w_full()
                    .flex_shrink_0()
                    .child(strip)
                    .into_any_element()
            } else {
                strip
            };
            let body = self.session_surface(id, many || motion.is_some(), window, cx);
            let surface = div()
                .size_full()
                .flex()
                .flex_col()
                .child(strip)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(body)
                        // Groups out of focus sit a shade back.
                        .when(many && focused != Some(id), |d| {
                            d.child(
                                div()
                                    .debug_selector(move || format!("pane-dim-{id}"))
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full()
                                    .bg(shell_fill())
                                    .opacity(0.16),
                            )
                        }),
                )
                .into_any_element();
            let content = match entering {
                Some(edge) => pinned(leaf, edge, surface),
                None => div().size_full().flex().flex_col().child(surface),
            };
            panes.push(
                frame(id, rect)
                    .when(dragging == Some(id), |d| d.opacity(0.4))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| this.focus_pane(id, window, cx)),
                    )
                    .child(content)
                    .children(self.drop_hint(id))
                    .into_any_element(),
            );
        }
        // Leaving panes paint over the neighbours growing into their room.
        for (leaf, edge, to) in &leaving {
            let strip =
                self.group_strip(leaf.id, leaf.rect.w * size.0, false, (0., 0.), window, cx);
            // A chat still has its view; any other pane draws what it
            // showed when it closed.
            let body = if self.sessions.contains_key(&leaf.id) {
                self.session_surface(leaf.id, true, window, cx)
            } else {
                let held = self.pane_motion.as_ref();
                let held = held.and_then(|m| m.leaving_bodies.get(&leaf.id).cloned());
                div()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .children(held)
                    .into_any_element()
            };
            let surface = div()
                .size_full()
                .flex()
                .flex_col()
                .child(strip)
                .child(div().flex_1().min_h_0().flex().flex_col().child(body))
                .into_any_element();
            panes.push(
                frame(leaf.id, leaf.rect.lerp(*to, t))
                    .opacity(1. - 0.5 * t)
                    .child(pinned(leaf, *edge, surface))
                    .into_any_element(),
            );
        }
        let sashes = if motion.is_some() {
            Vec::new()
        } else {
            self.workspace.layout(tab).sashes()
        };
        div()
            .id("pane-tree")
            .size_full()
            .relative()
            .child(self.pane_bounds.layout_probe())
            .on_drag_move::<crate::explorer::DraggedFile>(cx.listener(
                |this, event: &gpui::DragMoveEvent<crate::explorer::DraggedFile>, _, cx| {
                    // A folder has no tab to open; only chats take it.
                    let inside =
                        !event.drag(cx).is_dir && event.bounds.contains(&event.event.position);
                    this.drag_file_over(event.event.position, inside, cx);
                },
            ))
            .on_drop(
                cx.listener(|this, file: &crate::explorer::DraggedFile, window, cx| {
                    let path = file.path.to_string_lossy().into_owned();
                    this.drop_file(path, window, cx);
                }),
            )
            .children(panes)
            .children(sashes.into_iter().map(|sash| {
                let row = sash.dir == SplitDir::Right;
                let g = sash.group;
                let key = sash.path.iter().fold(sash.index, |k, ix| k * 31 + ix + 1);
                div()
                    .id(("pane-sash", key))
                    .group("resize-handle")
                    .role(Role::Splitter)
                    .aria_label("Resize panes")
                    .absolute()
                    .map(|d| {
                        if row {
                            d.left(gpui::relative(g.x + sash.boundary * g.w))
                                .top(gpui::relative(g.y))
                                .h(gpui::relative(g.h))
                                .ml(px(-5.5))
                                .w(px(12.))
                                .cursor(CursorStyle::ResizeLeftRight)
                        } else {
                            d.top(gpui::relative(g.y + sash.boundary * g.h))
                                .left(gpui::relative(g.x))
                                .w(gpui::relative(g.w))
                                .mt(px(-5.5))
                                .h(px(12.))
                                .cursor(CursorStyle::ResizeUpDown)
                        }
                    })
                    .child(resize_border(
                        row,
                        self.pane_sash
                            .as_ref()
                            .is_some_and(|drag| drag.path == sash.path && drag.index == sash.index),
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.pane_sash = Some(SashDrag {
                                tab,
                                path: sash.path.clone(),
                                index: sash.index,
                                dir: sash.dir,
                                group: g,
                            });
                        }),
                    )
            }))
            .into_any_element()
    }
    /// PaneDropHint: half the pane washed toward the edge it will take, or
    /// the whole body ringed when the drop joins its group.
    fn drop_hint(&self, id: i64) -> Option<AnyElement> {
        let (over, group) = self.drop_preview();
        if group == Some(GroupDrop::Center(id)) {
            let top = self.strip_height();
            return Some(
                div()
                    .debug_selector(move || format!("pane-centre-hint-{id}"))
                    .absolute()
                    .top(px(top))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    // A browser page cannot be drawn over: it shows its
                    // snapshot while the hint lies on it.
                    .child(crate::browser::cover_element())
                    .child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .left(px(6.))
                            .right(px(6.))
                            .bottom(px(6.))
                            .rounded_md()
                            .border_2()
                            .border_color(accent_color())
                            .bg(accent_color().opacity(0.12)),
                    )
                    .into_any_element(),
            );
        }
        let (target, edge) = over?;
        if target != id {
            return None;
        }
        let wash = div().absolute().bg(accent_color()).opacity(0.15);
        let line = div().absolute().bg(accent_color());
        let (wash, line) = match edge {
            Edge::Left => (
                wash.top_0().bottom_0().left_0().w_1_2(),
                line.top_0().bottom_0().left_0().w(px(2.)),
            ),
            Edge::Right => (
                wash.top_0().bottom_0().right_0().w_1_2(),
                line.top_0().bottom_0().right_0().w(px(2.)),
            ),
            Edge::Top => (
                wash.left_0().right_0().top_0().h_1_2(),
                line.left_0().right_0().top_0().h(px(2.)),
            ),
            Edge::Bottom => (
                wash.left_0().right_0().bottom_0().h_1_2(),
                line.left_0().right_0().bottom_0().h(px(2.)),
            ),
        };
        Some(
            div()
                .debug_selector(move || format!("pane-edge-hint-{id}"))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(crate::browser::cover_element())
                .child(wash)
                .child(line)
                .into_any_element(),
        )
    }
    /// One tab's body, under its group's strip: a chat, a file, a terminal,
    /// a page or a Mono. `split` while its title tab shows other groups.
    fn session_surface(
        &mut self,
        id: i64,
        split: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let beside = split.then_some(1.);
        if self.workspace.mono_panes.contains_key(&id) {
            return self.mono_pane_surface(id, beside, cx);
        }
        if self.workspace.view_panes.contains_key(&id) {
            return self.view_pane_surface(id, window, cx);
        }
        if self.workspace.terminal_panes.contains_key(&id) {
            return self.terminal_pane_surface(id, cx);
        }
        if self.workspace.browser_panes.contains_key(&id) {
            return self.browser_pane_surface(id, cx);
        }
        if self.workspace.emulator_panes.contains_key(&id) {
            return self.emulator_pane_surface(id, cx);
        }
        if self.workspace.review_owners.contains_key(&id) {
            return self.file_pane_surface(id, cx);
        }
        let chat = self.sessions.get(&id).cloned();
        if let Some(chat) = &chat {
            chat.update(cx, |session, cx| session.set_beside_pane(split, cx));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.chat_with_background(id, chat, cx))
            .into_any_element()
    }
    /// A file pane's body: its breadcrumbs and editor, without a strip of
    /// its own.
    fn file_pane_surface(&mut self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        let Some(review) = self.review_for(id, cx) else {
            return div().size_full().into_any_element();
        };
        review.update(cx, |r, cx| {
            r.set_visible(true, cx);
            r.set_deferred(false, cx);
        });
        div()
            .id(("review-frame", id as usize))
            .debug_selector(|| "review-frame".into())
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if !this.review_focused {
                        this.review_focused = true;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id("review-content")
                    .size_full()
                    // A plugin editor's page is a native view: replaying a
                    // cached frame would skip placing it, and the sweep would
                    // hide it until the next real paint (a blink).
                    .child(if review.read(cx).shows_native_page(cx) {
                        review.clone().into_any_element()
                    } else {
                        review
                            .cached(StyleRefinement::default().size_full())
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }
    /// The narrowest chat column the active tab would have, with or without
    /// the sidebar: each pane's share of the card, less its review.
    fn narrowest_chat(&self, sidebar: bool, cx: &App) -> f32 {
        // The card's inset and border.
        let mut main = self.viewport_width - 10. - self.project_rail_drawn_width();
        if sidebar && self.session_sidebar_available(cx) {
            main -= self.workspace.sidebar_width;
        }
        if self.right_panel_shown(cx) {
            main -= self.right_panel_width();
        }
        main -= self.tool_bar_width(cx);
        if let Some(dock) = self.workspace.docks.get(&self.workspace.project)
            && dock.open
            && !dock.side.vertical()
        {
            main -= dock.size;
        }
        let Some(tab) = self.workspace.active_tab() else {
            return main;
        };
        self.workspace
            .layout(tab)
            .leaves()
            .iter()
            .map(|leaf| {
                let width = leaf.rect.w * main;
                let review = self
                    .reviews
                    .get(&leaf.id)
                    .map(|r| r.read(cx).state.clone())
                    .or_else(|| self.workspace.reviews.get(&leaf.id).cloned())
                    .filter(|r| !r.tabs.is_empty());
                match review {
                    Some(r) if r.chat_hidden => f32::INFINITY,
                    Some(r) => width * (1. - r.ratio),
                    None => width,
                }
            })
            .fold(f32::INFINITY, f32::min)
    }
    /// A panel or pane that would squeeze a chat below a readable width
    /// collapses the sidebar as it opens. A sidebar collapsed that way comes
    /// back once there is room again; one the user hid stays hidden.
    fn fit_sidebar(&mut self, cx: &mut Context<Self>) {
        if !self.session_sidebar_available(cx) {
            return;
        }
        if self.workspace.sidebar_visible {
            if self.narrowest_chat(true, cx) < MIN_CHAT_WIDTH {
                self.set_sidebar_visible(false, cx);
                self.sidebar_auto_hidden = true;
            }
        } else if self.sidebar_auto_hidden && self.narrowest_chat(true, cx) >= MIN_CHAT_WIDTH {
            self.set_sidebar_visible(true, cx);
            self.sidebar_auto_hidden = false;
        }
    }
    /// Refit the sidebar whenever the room around the chats changes, however
    /// it changed: a window resize, a tab or project switch, a review or pane
    /// closed from inside, a panel's slide settling. Room is measured without
    /// the sidebar so showing or hiding it by hand never counts as a change,
    /// and drags refit once they let go.
    fn refit_sidebar_to_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resize.is_some()
            || self.right_resize.is_some()
            || self.pane_sash.is_some()
            || self.dock_resize.is_some()
            || self.project_resize.is_some()
        {
            return;
        }
        let room = (
            self.narrowest_chat(false, cx).round() as i32,
            self.session_sidebar_available(cx),
        );
        if self.sidebar_fitted_room.replace(room) == Some(room) {
            return;
        }
        let this = cx.entity();
        window.defer(cx, move |_, cx| {
            this.update(cx, |this, cx| {
                let visible = this.workspace.sidebar_visible;
                this.fit_sidebar(cx);
                if visible != this.workspace.sidebar_visible {
                    this.persist(cx);
                    cx.notify();
                }
            });
        });
    }
    /// newTerminalCwd: the focused session's worktree, else its folder, else
    /// the project.
    fn terminal_cwd(&self, cx: &App) -> String {
        self.workspace
            .active
            .and_then(|id| self.sessions.get(&id))
            .map(|view| {
                let view = view.read(cx);
                view.settings
                    .worktree_cwd
                    .clone()
                    .unwrap_or_else(|| view.summary.cwd.clone())
            })
            .unwrap_or_else(|| self.working_copy().to_owned())
    }
    /// The window became active or inactive.
    fn window_activation_changed(&mut self, active: bool, cx: &mut Context<Self>) {
        self.window_active = active;
        // Worktrees may have been added or removed outside the app meanwhile.
        if active {
            self.invalidate_rail_worktrees(cx);
            self.catch_up_shown_chats(cx);
        } else {
            // The modifier may be let go where this window cannot see it.
            self.cancel_tab_switcher(cx);
        }
        self.refresh_notification_permission();
        cx.notify();
    }
    /// Chats on screen may have gone on in another app meanwhile.
    fn catch_up_shown_chats(&mut self, cx: &mut Context<Self>) {
        for view in self.sessions.values() {
            view.update(cx, |chat, cx| {
                if chat.transcript.read(cx).is_visible() {
                    chat.catch_up(cx);
                }
            });
        }
    }
    fn spawn_terminal(&mut self, cwd: String, cx: &mut Context<Self>) -> Entity<Terminal> {
        let project = self.workspace.project.clone();
        self.spawn_terminal_in(&project, cwd, cx)
    }
    /// A shell in `cwd`, started with the setup of the project it is for.
    fn spawn_terminal_in(
        &mut self,
        project: &str,
        cwd: String,
        cx: &mut Context<Self>,
    ) -> Entity<Terminal> {
        let launch = self.terminal_launch(project, &cwd);
        self.spawn_terminal_with(cwd, launch, cx)
    }
    /// A shell in `cwd` started with `launch`, closing its tab when it exits.
    fn spawn_terminal_with(
        &mut self,
        cwd: String,
        launch: socode_core::terminal_setup::Launch,
        cx: &mut Context<Self>,
    ) -> Entity<Terminal> {
        let terminal = cx.new(|cx| Terminal::with_launch(cwd, launch, cx));
        self.observations.push(cx.subscribe(
            &terminal,
            |this, terminal, event: &TerminalEvent, cx| {
                if matches!(event, TerminalEvent::Exited) {
                    this.exited_terminals.push(terminal.entity_id());
                }
                cx.notify()
            },
        ));
        terminal
    }
    /// A restored dock reopens its tabs as fresh shells once it is shown.
    fn ensure_terminals(&mut self, project: &str, cx: &mut Context<Self>) {
        if self.project_asleep(project) {
            return;
        }
        let Some(dock) = self.workspace.docks.get(project) else {
            return;
        };
        let wanted = dock.terminals.clone();
        let have = self.terminals.get(project).map_or(0, Vec::len);
        for cwd in wanted.into_iter().skip(have) {
            let terminal = self.spawn_terminal_in(project, cwd, cx);
            self.terminals
                .entry(project.to_owned())
                .or_default()
                .push(terminal);
        }
    }
    /// The focused terminal of the current project's dock.
    fn dock_focused(&self, window: &Window, cx: &App) -> Option<usize> {
        self.terminals
            .get(&self.workspace.project)?
            .iter()
            .position(|t| t.focus_handle(cx).contains_focused(window, cx))
    }
    fn focus_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        let project = &self.workspace.project;
        if let Some(dock) = self.workspace.docks.get(project)
            && let Some(terminal) = self.terminals.get(project).and_then(|t| t.get(dock.active))
        {
            let focus = terminal.focus_handle(cx);
            window.focus(&focus, cx);
        }
    }
    fn slide_dock(&mut self, open: bool, cx: &mut Context<Self>) {
        let project = self.workspace.project.clone();
        let Some(size) = self.workspace.docks.get(&project).map(|d| d.size) else {
            return;
        };
        if cx.reduce_motion() {
            self.dock_slide = None;
            return;
        }
        let to = if open { 1. } else { 0. };
        self.dock_slide = Some((
            project.clone(),
            match self.dock_slide.take() {
                Some((p, slide)) if p == project => slide.retarget(to, std::time::Instant::now()),
                _ => PaneSlide::new(1. - to, to, size),
            },
        ));
    }
    /// Terminal: New (cmd-`): another terminal in the project's dock, which
    /// opens if it was hidden.
    fn new_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cwd = self.terminal_cwd(cx);
        self.new_terminal_in(cwd, window, cx);
    }
    /// Another terminal in the current project's dock starting in `cwd`, which
    /// opens the dock if it was hidden.
    pub(super) fn new_terminal_in(
        &mut self,
        cwd: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_terminal_in_removed_worktree(&cwd, cx) {
            return;
        }
        let project = self.workspace.project.clone();
        self.wake_project(&project, cx);
        let was_open = self
            .workspace
            .docks
            .get(&project)
            .is_some_and(|d| d.open && !d.terminals.is_empty());
        self.ensure_terminals(&project, cx);
        let viewport = self.viewport();
        let dock = self.workspace.docks.entry(project.clone()).or_default();
        dock.size = dock.side.clamp(dock.size, viewport);
        let added = dock.add(cwd.clone());
        self.dock_tab_scroll.scroll_to_item(added);
        let terminal = self.spawn_terminal(cwd, cx);
        self.terminals.entry(project).or_default().push(terminal);
        if !was_open {
            self.slide_dock(true, cx);
        }
        self.focus_terminal(window, cx);
        self.fit_sidebar(cx);
        self.persist(cx);
        cx.notify();
    }
    /// Open a new terminal in `path`'s dock starting at `path` (its main
    /// checkout), selecting the project first if needed.
    pub(super) fn new_terminal_in_project(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.project != path {
            self.select_project(path.to_owned(), window, cx);
        }
        if self.workspace.project != path {
            return;
        }
        self.new_terminal_in(path.to_owned(), window, cx);
    }
    /// Open a new browser pane in `path`, selecting the project first if needed.
    pub(super) fn new_browser_in_project(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.project != path {
            self.select_project(path.to_owned(), window, cx);
        }
        if self.workspace.project != path {
            return;
        }
        self.new_browser_pane(None, window, cx);
    }
    /// Terminal: Toggle (cmd-j).
    fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.workspace.project.clone();
        self.wake_project(&project, cx);
        let project = self.workspace.project.clone();
        let Some(dock) = self
            .workspace
            .docks
            .get_mut(&project)
            .filter(|d| !d.terminals.is_empty())
        else {
            self.new_terminal(window, cx);
            return;
        };
        dock.open = !dock.open;
        let open = dock.open;
        self.slide_dock(open, cx);
        if open {
            self.ensure_terminals(&project, cx);
            self.focus_terminal(window, cx);
        } else if self.dock_focused(window, cx).is_some() {
            self.focus_active(window, cx);
        }
        self.fit_sidebar(cx);
        self.persist(cx);
        cx.notify();
    }
    fn select_terminal(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dock) = self.workspace.docks.get_mut(&self.workspace.project) {
            dock.active = ix.min(dock.terminals.len().saturating_sub(1));
            self.dock_tab_scroll.scroll_to_item(dock.active);
        }
        self.focus_terminal(window, cx);
        self.persist(cx);
        cx.notify();
    }
    /// confirmCloseTerminal: a terminal running something asks first.
    fn close_terminal(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.workspace.project.clone();
        let Some(terminal) = self
            .terminals
            .get(&project)
            .and_then(|t| t.get(ix))
            .cloned()
        else {
            return;
        };
        let (process, label) = {
            let t = terminal.read(cx);
            (t.foreground.clone(), project_name(&t.cwd))
        };
        let Some(process) = process else {
            self.remove_terminal(&project, ix, window, cx);
            return;
        };
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &format!("\"{process}\" is still running in {label}. Close this terminal anyway?"),
            None,
            &["Close", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if matches!(answer.await, Ok(0)) {
                let _ = this.update_in(cx, |this, window, cx| {
                    if let Some(ix) = this
                        .terminals
                        .get(&project)
                        .and_then(|t| t.iter().position(|e| *e == terminal))
                    {
                        this.remove_terminal(&project, ix, window, cx);
                    }
                });
            }
        })
        .detach();
    }
    fn remove_terminal(
        &mut self,
        project: &str,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let had_focus = self.dock_focused(window, cx).is_some();
        if let Some(live) = self.terminals.get_mut(project)
            && ix < live.len()
        {
            live.remove(ix);
        }
        let Some(dock) = self.workspace.docks.get_mut(project) else {
            return;
        };
        if !dock.close(ix) {
            // The last terminal closes the dock; it slides shut empty.
            dock.open = false;
            self.slide_dock(false, cx);
            if had_focus {
                self.focus_active(window, cx);
            }
            self.fit_sidebar(cx);
        } else if had_focus {
            self.focus_terminal(window, cx);
        }
        self.persist(cx);
        cx.notify();
    }
    fn set_dock_side(&mut self, side: DockSide, cx: &mut Context<Self>) {
        let viewport = self.viewport();
        if let Some(dock) = self.workspace.docks.get_mut(&self.workspace.project) {
            dock.set_side(side);
            dock.size = side.clamp(dock.size, viewport);
        }
        self.dock_slide = None;
        self.fit_sidebar(cx);
        self.persist(cx);
        cx.notify();
    }
    fn viewport(&self) -> (f32, f32) {
        (self.viewport_width, self.viewport_height)
    }
    fn drag_dock(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((start, size)) = self.dock_resize else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.release_resizes(cx);
            return;
        }
        let Some(dock) = self.workspace.docks.get(&self.workspace.project) else {
            return;
        };
        let at = if dock.side.vertical() {
            event.position.y.as_f32()
        } else {
            event.position.x.as_f32()
        };
        let delta = at - start;
        let signed = if matches!(dock.side, DockSide::Bottom | DockSide::Right) {
            -delta
        } else {
            delta
        };
        let target = ResizeTarget::Dock(self.workspace.project.clone());
        self.drag_resize(target, size + signed, cx);
    }
    /// App.tsx's dock grid: the project's terminal dock on its side of the
    /// workspace. Opening or closing slides the track while the terminal
    /// keeps its full size and rides the moving edge, so it fits once.
    fn with_dock(
        &mut self,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let project = self.workspace.project.clone();
        // Other projects' docks stop polling for their foreground commands.
        // A hidden dock keeps polling for the footer's running-terminal chip.
        for (path, live) in &self.terminals {
            let shown = *path == project;
            for terminal in live {
                terminal.update(cx, |t, _| t.visible = shown);
            }
        }
        // A sleeping project has no shells until it wakes.
        if self.project_asleep(&project) {
            return body;
        }
        let Some(dock) = self.workspace.docks.get(&project).cloned() else {
            return body;
        };
        let progress = match self.dock_slide.as_ref().filter(|(p, _)| *p == project) {
            Some((_, slide)) => {
                let (t, done) = slide.at(std::time::Instant::now());
                if done {
                    self.dock_slide = None;
                    None
                } else {
                    window.request_animation_frame();
                    Some(t)
                }
            }
            None => None,
        };
        let shown = dock.open || progress.is_some();
        if !shown {
            return body;
        }
        self.ensure_terminals(&project, cx);
        let size = dock.size;
        let track = size * progress.unwrap_or(1.);
        let vertical = dock.side.vertical();
        let leading = matches!(dock.side, DockSide::Top | DockSide::Left);
        let surface = div()
            .absolute()
            .flex()
            .flex_col()
            .map(|d| {
                if vertical {
                    d.left_0().w_full().h(px(size))
                } else {
                    d.top_0().h_full().w(px(size))
                }
            })
            .map(|d| match dock.side {
                DockSide::Top => d.bottom_0(),
                DockSide::Left => d.right_0(),
                DockSide::Bottom => d.top_0(),
                DockSide::Right => d.left_0(),
            })
            .child(self.dock_header(&dock, false, window, cx))
            .child(
                div().flex_1().min_h_0().min_w_0().children(
                    self.terminals
                        .get(&project)
                        .and_then(|t| t.get(dock.active))
                        // The grid shapes every line; redraw it only when the
                        // terminal itself changes.
                        .map(|t| t.clone().cached(StyleRefinement::default().size_full())),
                ),
            );
        let sash = div()
            .id("terminal-dock-sash")
            .debug_selector(|| "terminal-dock-sash".into())
            .group("resize-handle")
            .role(Role::Splitter)
            .aria_label("Resize terminal")
            .absolute()
            .child(resize_border(!vertical, self.dock_resize.is_some()))
            .map(|d| match dock.side {
                DockSide::Bottom => d.bottom(px(track - 3.5)).left_0().right_0().h(px(6.)),
                DockSide::Top => d.top(px(track - 3.5)).left_0().right_0().h(px(6.)),
                DockSide::Left => d.left(px(track - 3.5)).top_0().bottom_0().w(px(6.)),
                DockSide::Right => d.right(px(track - 3.5)).top_0().bottom_0().w(px(6.)),
            })
            .cursor(if vertical {
                CursorStyle::ResizeUpDown
            } else {
                CursorStyle::ResizeLeftRight
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    // A double click restores the side's default size.
                    if event.click_count == 2 {
                        if let Some(dock) = this.workspace.docks.get_mut(&this.workspace.project) {
                            dock.size = dock.side.default_size();
                        }
                        this.persist(cx);
                        cx.notify();
                        return;
                    }
                    let at = if vertical {
                        event.position.y.as_f32()
                    } else {
                        event.position.x.as_f32()
                    };
                    this.dock_resize = Some((at, size));
                }),
            );
        let frame = div()
            .id("terminal-dock")
            .debug_selector(|| "terminal-dock".into())
            .role(Role::Region)
            .aria_label("Terminal")
            .relative()
            .flex_shrink_0()
            .overflow_hidden()
            .border_color(crate::right_panel::stroke())
            .map(|d| match dock.side {
                DockSide::Bottom => d.border_t_1(),
                DockSide::Top => d.border_b_1(),
                DockSide::Left => d.border_r_1(),
                DockSide::Right => d.border_l_1(),
            })
            .map(|d| {
                if vertical {
                    d.w_full().h(px(track))
                } else {
                    d.h_full().w(px(track))
                }
            })
            .child(surface);
        let main = div().flex_1().min_w_0().min_h_0().child(body);
        div()
            .size_full()
            .relative()
            .flex()
            .when(vertical, |d| d.flex_col())
            .map(|d| {
                if leading {
                    d.child(frame).child(main)
                } else {
                    d.child(main).child(frame)
                }
            })
            // Paint the full hit area above both surfaces, outside the dock's clip.
            .when(progress.is_none(), |d| d.child(sash))
            .into_any_element()
    }
    /// A click anywhere in a pane focuses it (PaneTree's onFocus).
    fn focus_pane(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.review_owners.contains_key(&id) {
            // A press inside the pane that already has the keyboard keeps
            // the focus it gave (the find bar's fields, say): opening the
            // pane again would hand the keyboard back to the editor.
            let held = self.workspace.active == Some(id)
                && self.review_focused
                && self
                    .reviews
                    .get(&id)
                    .is_some_and(|review| review.read(cx).holds_focus(window, cx));
            if !held {
                self.open_file_pane(id, window, cx);
            }
            return;
        }
        if self.view_of(id).is_some() {
            if self.workspace.active != Some(id) {
                self.open_view_pane(id, window, cx);
            }
            return;
        }
        if self.workspace.terminal_panes.contains_key(&id) {
            self.open_terminal_pane(id, window, cx);
            return;
        }
        if self.workspace.browser_panes.contains_key(&id) {
            // A click on the page's own toolbar (its address field, say)
            // keeps the focus it gave; only another pane is opened.
            if self.workspace.active != Some(id) {
                self.open_browser_pane(id, window, cx);
            }
            return;
        }
        if self.workspace.emulator_panes.contains_key(&id) {
            // A press on the screen keeps the focus it gave the screen.
            if self.workspace.active != Some(id) {
                self.open_emulator_pane(id, window, cx);
            }
            return;
        }
        if self.workspace.active == Some(id) {
            return;
        }
        self.navigation_revision += 1;
        self.history.record(id);
        self.workspace.open(id);
        if let Some(view) = self.sessions.get(&id) {
            self.workspace.project = view.read(cx).summary.cwd.clone();
            self.workspace
                .project_focus
                .insert(self.workspace.project.clone(), id);
            view.update(cx, |v, cx| v.load(cx));
            self.record_worktree_session(id, cx);
        }
        if !self.review_focused {
            self.focus_active(window, cx);
        }
        self.persist(cx);
        cx.notify();
    }
    /// Close one pane of a split tab; the tab's only pane closes the tab.
    fn close_pane(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_pane_archiving(id, Vec::new(), window, cx);
    }
    /// Close one pane, then archive `archive` out of the sidebar.
    fn close_pane_archiving(
        &mut self,
        id: i64,
        archive: Vec<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.closes_inside_its_tab(id) {
            if !self.tab_can_close(id, cx) {
                return;
            }
            self.close_menu(cx);
            let tabs = self
                .workspace
                .tab_of(id)
                .map(TitleTab::Session)
                .into_iter()
                .collect::<Vec<_>>();
            self.close_title_tabs_archiving(&tabs, None, archive, window, cx);
            return;
        }
        self.confirm_close_terminal_panes(&[id], window, cx, move |this, window, cx| {
            this.finish_close_pane(id, window, cx);
            this.archive_closed_sessions(&archive, cx);
        });
    }
    /// Whether closing `id` leaves its title tab open: it shares a split or
    /// a group with other tabs.
    pub(super) fn closes_inside_its_tab(&self, id: i64) -> bool {
        self.workspace
            .tab_of(id)
            .is_some_and(|tab| self.workspace.layout(tab).is_split())
            || self.workspace.group_tabs(id).len() > 1
    }
    fn finish_close_pane(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.workspace.active;
        let before = self.active_leaves();
        // A group hands the pane's place to its next tab: nothing moves.
        let handover = self.workspace.group_tabs(id).len() > 1;
        if self.closes_inside_its_tab(id) {
            self.remember_closed_tab(id, cx);
        }
        if !self.workspace.close_pane(id) {
            self.close(id, window, cx);
            return;
        }
        self.history
            .prune(&self.workspace.open_sessions(), self.workspace.active);
        self.navigation_revision += 1;
        if handover {
            self.pane_motion = None;
        } else {
            self.begin_pane_motion(before, cx);
        }
        self.fit_sidebar(cx);
        if self.workspace.active != active {
            if let Some(active) = self.workspace.active {
                self.open(active, window, cx);
            }
        } else {
            self.persist(cx);
            cx.notify();
        }
    }
    /// cmd-d / shift-cmd-d: a new session beside the focused pane, with the
    /// focused session's provider.
    fn split_session(&mut self, dir: SplitDir, cx: &mut Context<Self>) {
        if self.workspace.active.is_none() {
            return;
        }
        let kind = self
            .workspace
            .active
            .and_then(|id| self.sessions.get(&id))
            .map_or(Kind::Codex, |s| Kind::from_id(&s.read(cx).summary.provider));
        let defaults = session_loading::NewSessionDefaults::read(
            self.explicit_choice(kind),
            &self.workspace.project,
            cx,
        );
        let navigation_revision = self.navigation_revision;
        let target = self.workspace.active;
        let store = self.store.clone();
        let cwd = self.workspace.project.clone();
        let worktree = target.and_then(|id| {
            let session_id = self.workspace.session_for_pane(id);
            if !self.sessions.contains_key(&session_id)
                && !self.session_summaries.contains_key(&session_id)
            {
                return None;
            }
            let path = self.session_working_copy(id, cx);
            (socode_core::files::path_key(path) != socode_core::files::path_key(&cwd)).then(|| {
                crate::worktree_switcher::WorktreeFocus {
                    path: path.into(),
                    branch: self.worktree_focus.get(&cwd).and_then(|f| f.branch.clone()),
                }
            })
        });
        let worktree_cwd = worktree.as_ref().map(|f| f.path.clone());
        let work = cx
            .background_executor()
            .spawn(async move { defaults.create(&*locked(&store)?, &cwd, worktree_cwd) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((summary, settings)) => {
                    let id = summary.id;
                    this.add(summary, cx);
                    if let Some(view) = this.sessions.get(&id) {
                        view.update(cx, |view, cx| view.seed_new_settings(settings, cx));
                    }
                    this.seed_worktree(id, worktree.as_ref(), cx);
                    this.order.retain(|s| *s != id);
                    this.order.insert(0, id);
                    if this.navigation_revision != navigation_revision
                        || this.workspace.active != target
                    {
                        this.invalidate_chrome(cx);
                        cx.notify();
                        return;
                    }
                    let before = this.active_leaves();
                    this.workspace.split(id, dir);
                    this.begin_pane_motion(before, cx);
                    this.fit_sidebar(cx);
                    this.activate_session(id, window, cx);
                }
                Err(error) => {
                    this.error = Some(error);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn focus_neighbor(&mut self, dir: Edge, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.workspace.neighbor(dir) {
            self.review_focused = false;
            self.open(id, window, cx);
        }
    }
    fn active_leaves(&self) -> Vec<LayoutLeaf> {
        self.workspace
            .active_tab()
            .map(|tab| self.workspace.layout(tab).leaves())
            .unwrap_or_default()
    }
    /// Animate the active tab from `before` to its current tree. New panes
    /// enter from the outer edge they sit on, or open from their middle.
    fn begin_pane_motion(&mut self, before: Vec<LayoutLeaf>, cx: &mut Context<Self>) {
        let Some(tab) = self.workspace.active_tab() else {
            return;
        };
        let after = self.workspace.layout(tab).leaves();
        if cx.reduce_motion() || (after.len() < 2 && before.len() < 2) || before.is_empty() {
            self.pane_motion = None;
            return;
        }
        let (width, height) = self.pane_bounds.get().map_or((800., 600.), |b| {
            (b.size.width.as_f32(), b.size.height.as_f32())
        });
        let mut from = HashMap::new();
        let mut entering = HashMap::new();
        let mut travel: f32 = 0.;
        for leaf in &after {
            // A group whose shown tab changed keeps its place: no entrance.
            let handover = || {
                let group = self.workspace.group_tabs(leaf.id);
                before
                    .iter()
                    .find(|b| group.contains(&b.id) && !after.iter().any(|leaf| leaf.id == b.id))
            };
            let start = match before.iter().find(|b| b.id == leaf.id).or_else(handover) {
                Some(old) => old.rect,
                None => {
                    let (edge, start) = enter_from(leaf);
                    entering.insert(leaf.id, edge);
                    start
                }
            };
            travel = travel.max(
                ((start.w - leaf.rect.w).abs() * width)
                    .max((start.h - leaf.rect.h).abs() * height)
                    .max((start.x - leaf.rect.x).abs() * width)
                    .max((start.y - leaf.rect.y).abs() * height),
            );
            from.insert(leaf.id, start);
        }
        // A closed pane slides back out the way a new one comes in. One that
        // moved to another tab is shown there instead.
        let open = self.workspace.open_sessions();
        let leaving: Vec<_> = before
            .iter()
            .filter(|old| !after.iter().any(|leaf| leaf.id == old.id) && !open.contains(&old.id))
            .map(|old| {
                let (edge, to) = enter_from(old);
                travel = travel.max((old.rect.w * width).max(old.rect.h * height) * 0.5);
                (*old, edge, to)
            })
            .collect();
        if travel < 1. {
            self.pane_motion = None;
            return;
        }
        let leaving_bodies = (leaving.iter())
            .filter_map(|(old, _, _)| Some((old.id, self.leaving_body(old.id, cx)?)))
            .collect();
        self.pane_motion = Some(PaneMotion {
            tab,
            from,
            entering,
            leaving,
            leaving_bodies,
            slide: PaneSlide::new(0., 1., travel),
        });
    }
    /// The view a closing pane other than a chat draws, held for its slide
    /// out. Nothing is created: a pane without a live view slides out blank.
    fn leaving_body(&self, id: i64, cx: &App) -> Option<gpui::AnyView> {
        if self.sessions.contains_key(&id) {
            return None;
        }
        if let Some(view) = self.terminal_pane_views.get(&id) {
            return Some(view.clone().into());
        }
        if let Some((page, _)) = self.browser_pages.get(&id) {
            return Some(page.clone().into());
        }
        if let Some(review) = self.reviews.get(&id) {
            return Some(review.clone().into());
        }
        if let Some(open) = self.search_panes.get(&id) {
            return Some(open.view.clone().into());
        }
        if let Some(TitleTab::App(view)) = self.workspace.view_panes.get(&id) {
            return self.app_view_handle(*view);
        }
        let mono = self.mono_pane_id(id)?;
        let chat = self.monos.as_ref()?.read(cx).open_chat(mono)?;
        Some(chat.into())
    }
    /// The pane under a point and the edge it would take, in the active tab.
    fn pane_hit(&self, position: Point<Pixels>, _: &App) -> Option<(i64, Edge)> {
        let bounds = self.pane_bounds.get()?;
        if !bounds.contains(&position) {
            return None;
        }
        let tab = self.workspace.active_tab()?;
        let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let (x, y) = (
            (position.x - bounds.left()).as_f32(),
            (position.y - bounds.top()).as_f32(),
        );
        self.workspace
            .layout(tab)
            .leaves()
            .into_iter()
            .find_map(|leaf| {
                let r = Rect {
                    x: leaf.rect.x * w,
                    y: leaf.rect.y * h,
                    w: leaf.rect.w * w,
                    h: leaf.rect.h * h,
                };
                (x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
                    .then(|| (leaf.id, crate::pane_layout::edge_from_point(x, y, r)))
            })
    }
    fn move_pane_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        // A tab pulled out of its strip drives its own pane drag.
        if self.strips.drag.is_some() {
            return;
        }
        let Some(drag) = self.pane_drag.as_ref() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.cancel_pane_drag(cx);
            return;
        }
        let source = drag.source;
        let start = drag.start;
        let delta = event.position - start;
        if !drag.active && delta.x.as_f32().hypot(delta.y.as_f32()) < 5. {
            return;
        }
        let (over, group) = self.pane_drop_target(event.position, source, cx);
        let drag = self.pane_drag.as_mut().unwrap();
        if !drag.active && matches!(source, DragSource::Session(_)) {
            self.skip_session_click = true;
        }
        drag.active = true;
        drag.position = event.position;
        drag.over = over;
        drag.group = group;
        let drop = matches!(source, DragSource::Session(_))
            .then(|| self.sidebar_drop_at(event.position, source.session(), cx))
            .flatten();
        if self.sidebar_drop != drop {
            self.sidebar_drop = drop;
            self.notify_sidebar(cx);
        }
        cx.notify();
    }
    fn cancel_pane_drag(&mut self, cx: &mut Context<Self>) {
        if self.sidebar_drop.take().is_some() {
            self.notify_sidebar(cx);
        }
        if self.pane_drag.take().is_some() {
            cx.notify();
        }
    }
    fn finish_pane_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.pane_drag.take() else {
            return;
        };
        cx.notify();
        if !drag.active {
            return;
        }
        if let Some(target) = self.sidebar_drop.take() {
            self.apply_sidebar_drop(drag.source.session(), target, window, cx);
            return;
        }
        if let Some(drop) = drag.group {
            self.drop_into_group(drag.source, drop, window, cx);
            return;
        }
        if let DragSource::DockTerminal(ix) = drag.source {
            self.drop_dock_terminal(ix, drag.over, window, cx);
            return;
        }
        let Some((target, edge)) = drag.over else {
            return;
        };
        let id = drag.source.session();
        // Out of its own group: the group's next tab keeps the place.
        if self.workspace.visible_of(target) == Some(id) {
            self.split_tab_out(id, target, edge, window, cx);
            return;
        }
        let before = self.active_leaves();
        self.workspace.place(id, target, edge);
        self.begin_pane_motion(before, cx);
        self.history
            .prune(&self.workspace.open_sessions(), self.workspace.active);
        self.fit_sidebar(cx);
        if let Some(active) = self.workspace.active {
            self.open(active, window, cx);
        }
    }
    fn drag_sash(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(sash) = self.pane_sash.as_ref() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.release_resizes(cx);
            return;
        }
        let Some(target) = self.sash_target() else {
            return;
        };
        let Some(bounds) = self.pane_bounds.get() else {
            return;
        };
        let g = sash.group;
        let (at, origin) = if sash.dir == SplitDir::Right {
            let origin = bounds.left().as_f32() + g.x * bounds.size.width.as_f32();
            (event.position.x.as_f32(), origin)
        } else {
            let origin = bounds.top().as_f32() + g.y * bounds.size.height.as_f32();
            (event.position.y.as_f32(), origin)
        };
        let ResizeTarget::Sash { span, .. } = target else {
            return;
        };
        self.drag_resize(target, (at - origin) / span.max(1.), cx);
    }
    fn sash_target(&self) -> Option<ResizeTarget> {
        let sash = self.pane_sash.as_ref()?;
        let bounds = self.pane_bounds.get()?;
        let span = if sash.dir == SplitDir::Right {
            sash.group.w * bounds.size.width.as_f32()
        } else {
            sash.group.h * bounds.size.height.as_f32()
        };
        Some(ResizeTarget::Sash {
            tab: sash.tab,
            path: sash.path.clone(),
            index: sash.index,
            span,
        })
    }
    /// The target's current size, the range it rests in, and pixels per unit.
    fn resize_extent(&self, target: &ResizeTarget) -> Option<(f32, f32, f32, f32)> {
        Some(match target {
            ResizeTarget::Projects => (
                self.workspace.project_rail_width,
                crate::workspace::PROJECT_RAIL_MIN_WIDTH,
                crate::workspace::PROJECT_RAIL_MAX_WIDTH,
                1.,
            ),
            ResizeTarget::Sidebar => {
                let max = (self.viewport_width * 0.5).clamp(200., 560.);
                (self.workspace.sidebar_width, 200., max, 1.)
            }
            ResizeTarget::RightPanel => {
                let (min, max) = (self.right_panel_min, crate::right_panel::WIDTH_MAX);
                let max = max.min((self.viewport_width * 0.5).floor()).max(min);
                (self.right_panel_width(), min, max, 1.)
            }
            ResizeTarget::Dock(project) => {
                let dock = self.workspace.docks.get(project)?;
                let (min, max) = dock.side.limits(self.viewport());
                (dock.size, min, max, 1.)
            }
            ResizeTarget::Sash {
                tab,
                path,
                index,
                span,
            } => {
                let (at, min, max) = self.workspace.sash_range(*tab, path, *index)?;
                (at, min, max, span.max(1.))
            }
        })
    }
    fn set_resize(&mut self, target: &ResizeTarget, value: f32) {
        match target {
            ResizeTarget::Projects => self.workspace.project_rail_width = value,
            ResizeTarget::Sidebar => self.workspace.sidebar_width = value,
            ResizeTarget::RightPanel => self.workspace.right_panel_width = value,
            ResizeTarget::Dock(project) => {
                if let Some(dock) = self.workspace.docks.get_mut(project) {
                    dock.size = value;
                }
            }
            ResizeTarget::Sash {
                tab, path, index, ..
            } => self.workspace.place_sash(*tab, path, *index, value),
        }
    }
    /// Follows the pointer to `value`, stopping at the target's limits.
    fn drag_resize(&mut self, target: ResizeTarget, value: f32, cx: &mut Context<Self>) {
        let Some((_, min, max, _)) = self.resize_extent(&target) else {
            return;
        };
        let clamped = value.clamp(min, max);
        let to = if matches!(target, ResizeTarget::Sash { .. }) {
            clamped
        } else {
            clamped.round()
        };
        self.set_resize(&target, to);
        cx.notify();
    }
    /// Ends every resize in progress.
    fn release_resizes(&mut self, cx: &mut Context<Self>) -> bool {
        let any = [
            self.pane_sash.take().is_some(),
            self.resize.take().is_some(),
            self.project_resize.take().is_some(),
            self.right_resize.take().is_some(),
            self.dock_resize.take().is_some(),
        ]
        .contains(&true);
        if any {
            self.persist(cx);
            cx.notify();
        }
        any
    }
    fn resume_git(&mut self, cx: &mut Context<Self>) {
        self.git.update(cx, |git, cx| git.resume(cx));
        if let Some(panel) = &self.right_panel {
            let panel = panel.read(cx);
            let (explorer, changes, history) = (
                panel.explorer.clone(),
                panel.changes.clone(),
                panel.history.clone(),
            );
            explorer.update(cx, |e, cx| e.resume(cx));
            changes.update(cx, |c, cx| c.resume(cx));
            history.update(cx, |h, cx| h.resume(cx));
        }
    }
    fn persist(&mut self, cx: &mut Context<Self>) {
        // A terminal pane closed with its tab or pane stops its shell.
        for pane in self.workspace.prune_terminal_panes() {
            self.terminal_pane_views.remove(&pane);
        }
        // A browser pane closed with its tab or pane closes its page.
        for pane in self.workspace.prune_browser_panes() {
            self.browser_pages.remove(&pane);
        }
        // An emulator pane closed with its tab or pane lets its device go
        // after the close delay (B8).
        self.forget_closed_emulator_panes(cx);
        // A closed view pane's view lets go of it; the Monos page follows
        // the focused Mono tab.
        self.forget_closed_view_panes(cx);
        self.sync_mono_focus(cx);
        if let Some(id) = self.workspace.active {
            self.refresh_session_mark(id, cx);
        }
        self.workspace.worktree_focus = self.worktree_focus.clone();
        self.workspace.normalize_title_order();
        self.sync_git(cx);
        self.update_chat_visibility(cx);
        self.update_usage_provider(cx);
        self.sync_right_panel(cx);
        self.invalidate_chrome(cx);
        self.save_state(cx);
    }
    fn save_window_state(&mut self, window: &Window, cx: &mut Context<Self>) {
        let bounds = window.inner_window_bounds();
        // X11 can report Windowed bounds while tracking fullscreen separately.
        let bounds = if window.is_fullscreen() {
            gpui::WindowBounds::Fullscreen(bounds.get_bounds())
        } else {
            bounds
        };
        if self.workspace.window.update(bounds) {
            self.save_state(cx);
        }
    }
    fn save_state(&mut self, cx: &mut Context<Self>) {
        let state = self.workspace.saved_json();
        *self.latest_state.lock().unwrap_or_else(|e| e.into_inner()) = state.clone();
        let revision = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let generation = self.generation.clone();
        let store = self.store.clone();
        let work = cx.background_executor().spawn(async move {
            let store = locked(&store)?;
            if generation.load(Ordering::SeqCst) == revision {
                store.save_ui_state(&state)?;
            }
            Ok::<_, String>(())
        });
        cx.spawn(async move |this, cx| {
            if let Err(error) = work.await {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(format!("Could not save workspace: {error}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }
    fn update_usage_provider(&self, cx: &mut Context<Self>) {
        let view = self
            .monos
            .as_ref()
            .filter(|_| self.mono_active(cx))
            .and_then(|m| m.read(cx).chat())
            .or_else(|| {
                self.workspace.active.and_then(|id| {
                    self.sessions
                        .get(&self.workspace.session_for_pane(id))
                        .cloned()
                })
            });
        if let Some(view) = view {
            let view = view.read(cx);
            let kind = Kind::from_id(&view.summary.provider);
            let profile = view.settings.account.clone();
            let model = view.account_model().map(str::to_owned);
            let project = view.summary.cwd.clone();
            let session = Some(view.summary.id);
            self.usage_footer.update(cx, |footer, cx| {
                footer.context(kind, profile, model.as_deref(), project, session, cx)
            });
        }
    }
    /// The Explorer follows the editor: the file of the pane in front is
    /// the row it shows. Nothing changes while no file is in front.
    fn follow_front_file(&mut self, cx: &mut Context<Self>) {
        let Some(path) = (self.workspace.active)
            .and_then(|pane| self.workspace.reviews.get(&pane))
            .and_then(|state| state.tabs.get(state.active))
            .and_then(|tab| tab.file())
            .map(|(_, path)| path)
        else {
            return;
        };
        if let Some(panel) = &self.right_panel {
            let explorer = panel.read(cx).explorer.clone();
            explorer.update(cx, |explorer, cx| explorer.follow(&path, cx));
        }
    }
    /// One file's versions, in a window over the app.
    pub(crate) fn open_file_history(
        &mut self,
        cwd: String,
        path: String,
        request: Option<crate::file_history::Request>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(cx);
        self.close_preview(cx);
        let view = cx.new(|cx| {
            crate::file_history::FileHistoryDialog::with_request(cwd, path, request, window, cx)
        });
        let events = cx.subscribe_in(
            &view,
            window,
            |this, _, event: &crate::file_history::Event, window, cx| {
                this.file_history = None;
                this.focus_workspace(window, cx);
                if let crate::file_history::Event::OpenCommit {
                    cwd,
                    sha,
                    short_sha,
                    subject,
                } = event
                {
                    this.open_review_tab(
                        crate::review::ReviewTab::Commit {
                            cwd: cwd.clone(),
                            sha: sha.clone(),
                            short_sha: short_sha.clone(),
                            subject: subject.clone(),
                        },
                        OpenIn::PREVIEW,
                        window,
                        cx,
                    );
                }
                cx.notify();
            },
        );
        self.file_history = Some((view, events));
        cx.notify();
    }
    /// Opens the Explorer on a file's row.
    fn show_in_explorer(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.classic_layout && !self.project_rail_tree_on() {
            self.select_classic_sidebar_tab(classic_sidebar::ClassicSidebarTab::Files, window, cx);
        } else {
            self.ensure_right_panel(window, cx);
            if let Some(panel) = self.right_panel.clone() {
                panel.update(cx, |panel, cx| {
                    panel.select(crate::right_panel::RightTab::Files, cx)
                });
            }
            self.set_right_panel_open(true, window, cx);
        }
        if let Some(panel) = &self.right_panel {
            let explorer = panel.read(cx).explorer.clone();
            explorer.update(cx, |explorer, cx| explorer.show(path, cx));
        }
    }
    pub(crate) fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The workspace stays drawn behind the Settings dialog; what finishes
        // there meanwhile must not take the keyboard from it.
        if self.settings_dialog_keeps_focus(window, cx) {
            return;
        }
        if self.browser_mode() {
            self.focus_browse_page(window, cx);
            return;
        }
        self.keep_visible_idle_agents(cx);
        self.follow_front_file(cx);
        if let Some(search) = &self.app_search {
            window.focus(&search.view.focus_handle(cx), cx);
            return;
        }
        if self.focus_sprint_board(window, cx) {
            return;
        }
        if self.focus_app_view(window, cx) {
            return;
        }
        if let Some(monos) = self.monos.clone().filter(|_| self.mono_active(cx)) {
            monos.update(cx, |m, cx| m.focus_active(window, cx));
            return;
        }
        if self.focus_mono_pane(window, cx)
            || self.focus_terminal_pane(window, cx)
            || self.focus_browser_pane(window, cx)
        {
            return;
        }
        if let Some(review) = self
            .active_review(cx)
            .filter(|review| review.read(cx).state.chat_hidden)
        {
            review.update(cx, |r, cx| r.focus_active(window, cx));
            return;
        }
        if let Some(view) = self.workspace.active.and_then(|id| self.sessions.get(&id)) {
            let focus = view.read(cx).input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        } else {
            window.focus(&self.focus, cx);
        }
    }
    /// Opens `path` (absolute) in a file tab, at `location` when there is one.
    /// The checkout a search result's file belongs to. A file of another
    /// open project switches to that project first, so it opens in its own
    /// workspace rather than among this one's tabs.
    pub(super) fn switch_to_file_project(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let here = self.working_copy().to_owned();
        let roots = crate::open_projects::local_projects(cx, Some(&here));
        let Some(root) = crate::open_projects::owning_root(&roots, path).cloned() else {
            return here;
        };
        let key = socode_core::files::path_key;
        if key(&root) != key(&here) && key(&root) != key(&self.workspace.project) {
            self.select_project(root.clone(), window, cx);
            self.persist(cx);
        }
        root
    }

    pub(super) fn open_file_at(
        &mut self,
        cwd: String,
        path: String,
        location: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_review(crate::review::ReviewTab::File { cwd, path }, window, cx);
        if let Some((line, column)) = location
            && let Some(pane) = self.active_review(cx)
        {
            pane.update(cx, |pane, cx| pane.navigate_file(line, column, cx));
        }
    }

    /// A link to a file the project root does not hold at that path, such as a
    /// bare `utils.py`. One match below the project opens it; several open
    /// Quick Open on that name to choose; none shows the usual "not found".
    fn open_loose_reference(
        &mut self,
        raw: String,
        cwd: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (missing, location) = crate::file_editor::file_location(&raw, &cwd);
        let reference = std::path::Path::new(&missing)
            .strip_prefix(&cwd)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| {
                std::path::Path::new(&missing)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        let work = {
            let (cwd, reference) = (cwd.clone(), reference.clone());
            cx.background_executor()
                .spawn(async move { socode_core::files::find_reference(&cwd, &reference) })
        };
        cx.spawn_in(window, async move |this, cx| {
            let found = work.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| match found.as_slice() {
                [] => this.open_file_at(cwd, missing, location, window, cx),
                [only] => {
                    let path = std::path::Path::new(&cwd).join(only);
                    this.open_file_at(
                        cwd,
                        path.to_string_lossy().into_owned(),
                        location,
                        window,
                        cx,
                    );
                }
                _ => {
                    let name = std::path::Path::new(&reference)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or(reference);
                    this.open_everywhere(
                        Some(crate::everywhere::Tab::Files),
                        Some(name),
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(crate) fn open(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        // A page shows in Browser mode while it is on screen; anything else
        // is Dev mode's.
        if self.browser_mode() {
            if self.workspace.browser_panes.contains_key(&id) {
                self.browse_select(id, window, cx);
                return;
            }
            self.set_mode(crate::modes::AppMode::Dev, window, cx);
        }
        // Sprint mode has no panes: a session opened from it shows in Dev.
        if self.workspace.mode == crate::modes::AppMode::Sprint {
            self.set_mode(crate::modes::AppMode::Dev, window, cx);
        }
        if self.workspace.review_owners.contains_key(&id) {
            self.open_file_pane(id, window, cx);
            return;
        }
        if self.view_of(id).is_some() {
            self.open_view_pane(id, window, cx);
            return;
        }
        if self.workspace.terminal_panes.contains_key(&id) {
            self.open_terminal_pane(id, window, cx);
            return;
        }
        if self.workspace.browser_panes.contains_key(&id) {
            self.open_browser_pane(id, window, cx);
            return;
        }
        if self.workspace.emulator_panes.contains_key(&id) {
            self.open_emulator_pane(id, window, cx);
            return;
        }
        if !self.session_summaries.contains_key(&id) || self.deleting.contains(&id) {
            return;
        }
        self.navigation_revision += 1;
        self.replace_blank_pane(id, cx);
        self.activate_session(id, window, cx);
    }
    /// A chat nothing was asked of: no message, draft or running turn, and no
    /// provider session waiting to be resumed (`shell/resume_session.rs`).
    /// Such a chat may give way to another, or be the one a project opens on.
    fn blank_chat(&self, id: i64, cx: &App) -> bool {
        let s = self.session_metadata(id, cx);
        !s.summary.has_messages
            && s.summary.provider_id.is_none()
            && !s.busy
            && !s.has_saved_draft()
            && self
                .sessions
                .get(&id)
                .is_none_or(|v| v.read(cx).input.read(cx).content.is_empty())
    }
    /// Opening a conversation that has no tab takes over a blank pane in the
    /// active tab instead of adding a tab, as in the desktop app.
    fn replace_blank_pane(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.workspace.tab_of(id).is_some()
            || !self.session_metadata(id, cx).summary.has_messages
        {
            return;
        }
        let Some(tab) = self.workspace.active_tab() else {
            return;
        };
        let cwd = &self.session_metadata(id, cx).summary.cwd;
        let working_copy = socode_core::files::path_key(self.session_working_copy(id, cx));
        let blank = |pane: i64| {
            if self.workspace.review_owners.contains_key(&pane)
                || !self.session_summaries.contains_key(&pane)
            {
                return false;
            }
            let s = self.session_metadata(pane, cx);
            &s.summary.cwd == cwd
                && socode_core::files::path_key(self.session_working_copy(pane, cx)) == working_copy
                && self.blank_chat(pane, cx)
        };
        let focused = self.workspace.tab_focus(tab);
        let Some(pane) = std::iter::once(focused)
            .chain(self.workspace.layout(tab).leaf_ids())
            .find(|pane| blank(*pane))
        else {
            return;
        };
        self.workspace.swap_session(pane, id);
        if let Some(next) = self.workspace.tab_of(id) {
            self.replace_title_tab_key(tab, next);
        }
    }
    fn activate_session(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.review_owners.contains_key(&id) {
            self.open_file_pane(id, window, cx);
            return;
        }
        if self.view_of(id).is_some() {
            self.open_view_pane(id, window, cx);
            return;
        }
        if self.workspace.terminal_panes.contains_key(&id) {
            self.open_terminal_pane(id, window, cx);
            return;
        }
        if self.workspace.browser_panes.contains_key(&id) {
            self.open_browser_pane(id, window, cx);
            return;
        }
        if self.workspace.emulator_panes.contains_key(&id) {
            self.open_emulator_pane(id, window, cx);
            return;
        }
        if let Some(monos) = &self.monos {
            monos.update(cx, |m, cx| m.close(cx));
        }
        self.leave_app_views(cx);
        self.leave_app_search(cx);
        self.close_preview(cx);
        self.dismiss_due_reminder(id, cx);
        let Some(view) = self.ensure_session(id, cx) else {
            return;
        };
        self.history.record(id);
        if self.workspace.tab_of(id).is_none() {
            self.place_new_tab(id, OpenIn::default(), cx);
        }
        self.workspace.open(id);
        self.workspace.project = view.read(cx).summary.cwd.clone();
        self.workspace
            .project_focus
            .insert(self.workspace.project.clone(), id);
        self.workspace.collapsed.remove(&self.workspace.project);
        // A chat opened in a sleeping project waits behind its sleep screen;
        // Wake shows it and loads its history then.
        if !self.project_asleep(&self.workspace.project) {
            view.update(cx, |v, cx| {
                v.load(cx);
                v.catch_up(cx);
            });
        }
        if self.in_archived_worktree(id, cx) {
            let copy = self.session_working_copy(id, cx).to_owned();
            self.unarchive_worktree(&copy, cx);
        }
        self.record_worktree_session(id, cx);
        self.merge_scope_tabs(cx);
        self.remember_title_tab(TitleTab::Session(self.workspace.tab_of(id).unwrap()));
        self.reveal_active_tab(cx);
        self.review_focused = self
            .workspace
            .reviews
            .get(&id)
            .is_some_and(|review| review.chat_hidden);
        self.focus_active(window, cx);
        self.persist(cx);
        cx.notify();
    }
    pub(crate) fn close(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tab_can_close(id, cx) {
            return;
        }
        self.close_menu(cx);
        self.close_tabs(&[id], None, window, cx);
    }
    /// Apply a close operation to one snapshot. Intermediate neighbours must
    /// never change the project used for the final selection or blank tab.
    fn close_tabs(
        &mut self,
        ids: &[i64],
        preferred: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = ids
            .iter()
            .filter_map(|id| self.workspace.tab_of(*id))
            .map(TitleTab::Session)
            .collect::<Vec<_>>();
        let preferred = preferred
            .and_then(|id| self.workspace.tab_of(id))
            .map(TitleTab::Session);
        self.close_title_tabs(&tabs, preferred, window, cx);
    }
    fn visit(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        // Settings sit over the history: Back leaves them, and Forward
        // leaves them on its way to the next visit.
        if self.settings_in_front() {
            self.close_settings(window, cx);
            if step < 0 {
                return;
            }
        }
        if let Some(id) = self.history.step(step) {
            self.open(id, window, cx);
        }
    }
    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        // Within the focused group, wrapping around.
        if let Some(tabs) = self.focused_group_tabs(cx)
            && let Some(active) = self.workspace.active
        {
            let current = tabs.iter().position(|id| *id == active).unwrap_or(0);
            let next = (current as isize + step).rem_euclid(tabs.len() as isize) as usize;
            self.open(tabs[next], window, cx);
            return;
        }
        let tabs = self.visible_tabs(cx);
        if tabs.is_empty() {
            return;
        }
        let active = self.active_title_tab(cx);
        let current = tabs.iter().position(|tab| Some(tab) == active.as_ref());
        let next = current.map_or(if step < 0 { tabs.len() - 1 } else { 0 }, |index| {
            (index as isize + step).rem_euclid(tabs.len() as isize) as usize
        });
        self.open_title_tab(&tabs[next], window, cx);
    }
    fn focus_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(settings) = &self.settings {
            window.focus(&settings.focus_handle(cx), cx);
            return;
        }
        if self.focus_sprint_board(window, cx) {
            return;
        }
        window.focus(&self.focus, cx);
        if self.focus_app_view(window, cx) {
            return;
        }
        if self.review_focused
            && let Some(review) = self.active_review(cx)
        {
            review.update(cx, |r, cx| r.focus_active(window, cx));
        } else {
            self.focus_active(window, cx);
        }
    }
    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_preview(cx);
        if self.workspace.sidebar_visible && self.sidebar_focus.contains_focused(window, cx) {
            self.focus_workspace(window, cx);
        }
        if self.settings_fill_window() {
            let visible = !self.settings_nav_visible;
            self.slide_sidebar(visible, cx);
            self.settings_nav_visible = visible;
            // Search moves between the nav and the title bar.
            self.invalidate_chrome(cx);
            cx.notify();
            return;
        }
        self.sidebar_auto_hidden = false;
        self.set_sidebar_visible(!self.workspace.sidebar_visible, cx);
        self.persist(cx);
        cx.notify();
    }
    fn set_sidebar_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if visible == self.workspace.sidebar_visible {
            return;
        }
        self.slide_sidebar(visible, cx);
        self.workspace.sidebar_visible = visible;
        self.sync_right_panel(cx);
    }
    /// Starts (or retargets) the sidebar's slide toward `visible`.
    fn slide_sidebar(&mut self, visible: bool, cx: &mut Context<Self>) {
        let to = if visible { 1. } else { 0. };
        self.sidebar_slide = if cx.reduce_motion() {
            None
        } else {
            Some(match self.sidebar_slide.take() {
                Some(slide) => slide.retarget(to, std::time::Instant::now()),
                None => PaneSlide::new(1. - to, to, self.workspace.sidebar_width),
            })
        };
        self.resize = None;
        self.drop_peek();
    }
    /// ⌘K and the sidebar's search button: Search Everywhere on All.
    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_everywhere(Some(crate::everywhere::Tab::All), None, window, cx);
    }

    pub(super) fn select_project(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_sessions.clear();
        self.selection_anchor = None;
        self.sidebar_target = None;
        self.navigation_revision += 1;
        self.leave_app_views(cx);
        self.leave_app_search(cx);
        self.close_preview(cx);
        if let Some(monos) = self.monos.clone() {
            monos.update(cx, |m, cx| m.close(cx));
        }
        self.workspace.project = path.clone();
        self.workspace.active = None;
        if let Some(ix) = self.workspace.projects.iter().position(|p| p == &path) {
            if ix < self.spaces_start {
                self.spaces_start = ix;
            } else if ix >= self.spaces_start + 5 {
                self.spaces_start = ix - 4;
            }
        }
        self.workspace.collapsed.remove(&path);
        // Original-layout project buttons leave the standalone Mono/app view.
        // The new layout restores each project's selected tab, including Monos.
        let remembered_session = self
            .workspace
            .scope_focus
            .get(&self.tab_scope())
            .is_some_and(|tab| matches!(tab, TitleTab::Session(_)));
        if (!self.workspace.classic_layout || remembered_session)
            && self.restore_scope_tab(window, cx)
        {
            return;
        }
        self.workspace.active = self
            .workspace
            .project_focus
            .get(&path)
            .copied()
            .filter(|id| {
                self.workspace.tab_of(*id).is_some()
                    && self
                        .session_summaries
                        .contains_key(&self.workspace.session_for_pane(*id))
                    && self
                        .session_metadata(self.workspace.session_for_pane(*id), cx)
                        .summary
                        .cwd
                        == path
                    && self.in_worktree_scope(*id, cx)
            })
            .or_else(|| {
                self.workspace
                    .tabs
                    .iter()
                    .rev()
                    .find(|id| {
                        self.session_summaries.contains_key(
                            &self
                                .workspace
                                .session_for_pane(self.workspace.scope_pane(**id)),
                        ) && self
                            .session_metadata(
                                self.workspace
                                    .session_for_pane(self.workspace.scope_pane(**id)),
                                cx,
                            )
                            .summary
                            .cwd
                            == path
                            && self.in_worktree_scope(self.workspace.scope_pane(**id), cx)
                    })
                    .map(|tab| self.workspace.tab_focus(*tab))
            });
        if let Some(id) = self.workspace.active {
            self.activate_session(id, window, cx);
        } else {
            self.ensure_project_session(window, cx);
        }
        self.focus_active(window, cx);
        self.persist(cx);
        cx.notify();
    }
    fn ensure_project_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A sleeping project shows its sleep screen instead of a blank chat;
        // placing one must not wake it. Waking places one if still needed.
        // An empty project shows the empty workspace instead; only an app with
        // no chat anywhere, a first launch, starts on a blank one. Chats is
        // for asking: it always opens on a composer.
        if self.workspace.active.is_some()
            || self.onboarding.is_some()
            || self.project_asleep(&self.workspace.project)
            || (!self.order.is_empty() && !self.workspace.in_chats())
        {
            return;
        }
        if let Some(id) = self.order.iter().copied().find(|id| {
            let s = self.session_metadata(*id, cx);
            s.summary.cwd == self.workspace.project
                && socode_core::files::path_key(self.session_working_copy(*id, cx))
                    == socode_core::files::path_key(self.working_copy())
                && !s.summary.archived
                && self.blank_chat(*id, cx)
                && self.workspace.tab_of(*id).is_none()
                && self
                    .workspace
                    .reviews
                    .get(id)
                    .is_none_or(|r| r.tabs.is_empty())
        }) {
            self.activate_session(id, window, cx);
        } else {
            self.create_session(self.default_choice(), true, cx);
        }
    }
    fn open_project(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open project".into()),
        });
        cx.spawn(async move |this, cx| match picker.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.first() {
                    let path = path.to_string_lossy().into_owned();
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.workspace.add_project(&path);
                        this.select_project(path, window, cx);
                    });
                }
            }
            Ok(Ok(None)) => {}
            error => {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(format!("Could not open folder: {error:?}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }
    /// A new chat starts in the project's main checkout, whatever worktree the
    /// view shows; the view follows it there. A copy with nothing open is
    /// the exception: its empty workspace's New session starts the copy's
    /// first chat in that copy, so it opens that scope's layout.
    pub(super) fn new_chat(&mut self, cx: &mut Context<Self>) {
        let here = self.empty_workspace_showing(cx);
        self.create_session_target(self.default_choice(), false, None, here, cx);
    }
    /// A new chat in the selected checkout, for "New session here".
    pub(super) fn new_chat_in_selected_checkout(&mut self, cx: &mut Context<Self>) {
        self.create_session_target(self.default_choice(), false, None, true, cx);
    }
    fn create(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.create_session(self.explicit_choice(kind), false, cx);
    }
    /// A blank chat (`only_if_empty`) belongs to the checkout the view shows;
    /// any other new chat starts in the main checkout.
    fn create_session(
        &mut self,
        choice: new_chat_choice::NewChatChoice,
        only_if_empty: bool,
        cx: &mut Context<Self>,
    ) {
        self.create_session_target(choice, only_if_empty, None, only_if_empty, cx);
    }
    fn create_in_folder(&mut self, folder: String, cx: &mut Context<Self>) {
        self.create_session_target(self.default_choice(), false, Some(folder), false, cx);
    }
    pub(super) fn pending_blank_key(project: &str, focus_path: Option<&str>) -> String {
        format!("{project}\0{}", focus_path.unwrap_or(""))
    }
    fn create_session_target(
        &mut self,
        choice: new_chat_choice::NewChatChoice,
        only_if_empty: bool,
        folder: Option<String>,
        in_selected_checkout: bool,
        cx: &mut Context<Self>,
    ) {
        self.create_session_resuming(
            choice,
            only_if_empty,
            folder,
            in_selected_checkout,
            None,
            cx,
        );
    }
    /// `create_session_target`, with the provider's own session the new
    /// chat's first turn resumes.
    fn create_session_resuming(
        &mut self,
        choice: new_chat_choice::NewChatChoice,
        only_if_empty: bool,
        folder: Option<String>,
        in_selected_checkout: bool,
        resume: Option<socode_core::store::ProviderSession>,
        cx: &mut Context<Self>,
    ) {
        let store = self.store.clone();
        let cwd = self.workspace.project.clone();
        // Only an explicit new chat gets here while asleep: placing a blank
        // one stays off for sleeping projects.
        self.wake_project(&cwd, cx);
        if !in_selected_checkout {
            // Not a worktree by default: the chat starts on the main
            // checkout's branch, and the view returns there to show it.
            self.worktree_focus.remove(&cwd);
        }
        let focus = self.worktree_focus.get(&cwd).cloned();
        // The project folder as a selected checkout is not a separate worktree.
        let copy = focus.clone().filter(|f| {
            socode_core::files::path_key(&f.path) != socode_core::files::path_key(&cwd)
        });
        let blank_key = Self::pending_blank_key(&cwd, focus.as_ref().map(|f| f.path.as_str()));
        if only_if_empty && !self.pending_project_blanks.insert(blank_key.clone()) {
            return;
        }
        let navigation_revision = self.navigation_revision;
        let resumed = resume.as_ref().map(|resume| resume.id.clone());
        let defaults = session_loading::NewSessionDefaults::read(choice, &cwd, cx).resuming(resume);
        let work = cx.background_executor().spawn({
            let cwd = cwd.clone();
            let worktree_cwd = copy.as_ref().map(|f| f.path.clone());
            async move {
                let history = defaults.resumed_history();
                defaults.create_with_history(&mut *locked(&store)?, &cwd, worktree_cwd, history)
            }
        });
        let previous = self.new_tab_task.take();
        self.new_tab_task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            if let Some(previous) = previous {
                previous.await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if only_if_empty {
                    this.pending_project_blanks.remove(&blank_key);
                }
                if let Some(id) = &resumed {
                    this.resuming.remove(id);
                }
                match result {
                    Ok((summary, settings)) => {
                        let id = summary.id;
                        this.add(summary, cx);
                        // "Ask a new agent" from Search Everywhere: its query
                        // waits in the composer for Enter.
                        if let Some(draft) = this.next_session_draft.take()
                            && let Some(view) = this.sessions.get(&id)
                        {
                            let input = view.read(cx).input.clone();
                            input.update(cx, |input, cx| input.set_text(draft, cx));
                        }
                        if let Some(folder) = &folder {
                            let groups = this.groups.entry(cwd.clone()).or_default();
                            groups.add_to_folder(folder, id);
                            let groups = groups.clone();
                            let project = cwd.clone();
                            this.store_write("save folders", cx, move |store| {
                                store.save_groups(&project, &groups)
                            });
                        }
                        if let Some(view) = this.sessions.get(&id) {
                            view.update(cx, |view, cx| view.seed_new_settings(settings, cx));
                        }
                        this.seed_worktree(id, copy.as_ref(), cx);
                        // A pending blank belongs to the copy that requested it;
                        // navigation to another copy must never redirect that request.
                        if this.workspace.project != cwd
                            || this.worktree_focus.get(&cwd).map(|f| &f.path)
                                != focus.as_ref().map(|f| &f.path)
                            || if only_if_empty {
                                this.workspace.active.is_some() || this.settings_in_front()
                            } else {
                                this.navigation_revision != navigation_revision
                            }
                        {
                            this.invalidate_chrome(cx);
                            cx.notify();
                            return;
                        }
                        this.order.retain(|s| *s != id);
                        this.order.insert(0, id);
                        if resumed.is_some() {
                            // Asked for from a blank chat, it takes its place.
                            this.replace_blank_pane(id, cx);
                        }
                        this.activate_session(id, window, cx);
                    }
                    Err(error) => {
                        this.error = Some(error);
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }
    /// The title bar's navigation (`data-inset-title-nav`): as wide as the
    /// open sidebar, with history at its far edge; with the sidebar closed,
    /// just the traffic lights' gap and its three buttons.
    fn traffic_lights(&self) -> f32 {
        if self.fullscreen {
            NO_TRAFFIC_LIGHTS
        } else {
            TRAFFIC_LIGHTS
        }
    }
    fn navigation_width(&self) -> f32 {
        let closed = self.traffic_lights() + 3. * 24.;
        if self.workspace.classic_layout {
            return if self.workspace.project_rail_open || self.settings_fill_window() {
                self.project_rail_drawn_width().max(closed + 6.)
            } else {
                closed
            };
        }
        closed + (self.workspace.sidebar_width.max(closed + 6.) - closed) * self.sidebar_fraction
    }
    /// The original layout with its project rail closed on macOS: the
    /// navigation starts at the window's edge, over the session sidebar.
    fn navigation_over_sidebar(&self) -> bool {
        cfg!(target_os = "macos")
            && self.workspace.classic_layout
            && !self.workspace.project_rail_open
    }
    /// Classic: the strip's room before its tabs, wherever the navigation
    /// overhangs the sidebar.
    fn strip_lead(&self, cx: &App) -> f32 {
        (self.navigation_width() - self.left_sidebar_width(cx)).max(0.)
    }
    /// The traffic lights, sidebar toggle and visit arrows, spanning the
    /// open sidebar so the arrows sit at its edge.
    fn navigation(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .w(px(self.navigation_width()))
            .h(px(TITLE_BAR_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            // `pr-1.5` only beside the open sidebar; closed, the tab
            // strip's own inset is gap enough after the arrows.
            .pr(px(if self.workspace.classic_layout {
                if self.workspace.project_rail_open || self.settings_fill_window() {
                    6.
                } else {
                    0.
                }
            } else {
                6. * self.sidebar_fraction
            }))
            .child(
                // Fixed, so the toggle holds still as the sidebar opens
                // and closes.
                titlebar_drag_area()
                    .w(px(self.traffic_lights()))
                    .flex_shrink_0(),
            )
            .child(self.sidebar_toggle(cx))
            .child(titlebar_drag_area().flex_1())
            .child(
                icon_button_enabled(
                    "visit-back",
                    BACK_LABEL,
                    "chevron-left",
                    self.settings_fill_window() || !self.history.back.is_empty(),
                )
                .debug_selector(|| "visit-back".into())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.workspace.classic_layout {
                        this.classic_rail_back(window, cx)
                    } else {
                        this.visit(-1, window, cx)
                    }
                })),
            )
            .child(
                icon_button_enabled(
                    "visit-forward",
                    FORWARD_LABEL,
                    "chevron-right",
                    !self.history.forward.is_empty(),
                )
                .debug_selector(|| "visit-forward".into())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| this.visit(1, window, cx))),
            )
    }
    /// The classic layout's settings fill the project rail, so its toggle
    /// steps aside. Its slot stays, so nothing beside it moves.
    fn sidebar_toggle(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        if self.settings_fill_window() && self.workspace.classic_layout {
            return div()
                .id("toggle-sidebar")
                .debug_selector(|| "toggle-sidebar".into())
                .flex_shrink_0()
                .size(px(24.))
                .child(self.peek_toggle_bounds.probe());
        }
        icon_button("toggle-sidebar", TOGGLE_SIDEBAR_LABEL, "sidebar")
            .debug_selector(|| "toggle-sidebar".into())
            .child(self.peek_toggle_bounds.probe())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Hovering the toggle peeks a collapsed sidebar out.
            .on_hover(cx.listener(|this, hovered, _, cx| {
                if !this.workspace.classic_layout {
                    this.hover_peek_toggle(*hovered, cx)
                }
            }))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_primary_sidebar(window, cx)))
    }
    /// Part of the card: the project tools beside the workspace, behind a
    /// hairline. Its contents keep their full width while it slides.
    fn right_panel_frame(
        &mut self,
        panel: Entity<RightPanel>,
        width: f32,
        full: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content =
            if let Some(monos) = self.monos.as_ref().filter(|m| m.read(cx).active.is_some()) {
                let manager = monos.read(cx);
                let details = manager.details.clone();
                let html = manager.native_detail_content(cx);
                // Native artifact views must update their frames and clipping
                // on every paint; replaying cached GPU quads skips that work.
                if html {
                    details.into_any_element()
                } else {
                    details
                        .cached(StyleRefinement::default().size_full())
                        .into_any_element()
                }
            } else {
                panel
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element()
            };
        div()
            .id("right-panel-frame")
            .debug_selector(|| "right-panel-frame".into())
            .relative()
            .h_full()
            .flex_shrink_0()
            .w(px(width))
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(crate::right_panel::stroke())
            // The card's top strips are the title bar: the panel's tabs and
            // toggle float over a header of the strips' height.
            .when(self.strips_titlebar && !self.workspace.boxy_layout(), |d| {
                d.child(
                    div()
                        .debug_selector(|| "right-panel-strip-room".into())
                        .h(px(self.strip_height()))
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(crate::right_panel::stroke()),
                )
            })
            // The full-width contents travel with the leading edge instead of
            // reflowing into the growing clip on every animation frame.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("right-panel-content")
                            .debug_selector(|| "right-panel-content".into())
                            .absolute()
                            .top_0()
                            .left_0()
                            .h_full()
                            .w(px(full - 1.))
                            .child(content),
                    ),
            )
            .child(
                self.right_panel_resize_handle("right-panel-resize", cx)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(-3.5))
                    .child(resize_border(
                        true,
                        self.right_resize.is_some() || self.right_resize_hovered,
                    )),
            )
            .into_any_element()
    }

    fn right_panel_resize_handle(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .group("resize-handle")
            .role(Role::Splitter)
            .aria_label("Resize right sidebar")
            .w(px(6.))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.right_resize_hovered != *hovered {
                    this.right_resize_hovered = *hovered;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.right_resize = Some((event.position.x, this.right_panel_width()));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    this.right_resize = None;
                    this.workspace.right_panel_width = crate::right_panel::WIDTH_DEFAULT;
                    this.persist(cx);
                    cx.notify();
                }
            }))
    }
    /// Mono detail layers occlude the shell's ordinary mouse handlers. An
    /// active resize must keep receiving moves and release over those layers.
    fn right_panel_resize_watch(&self, cx: &Context<Self>) -> AnyElement {
        let shell = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moves = shell.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = moves.update(cx, |this, cx| {
                            if this.drag_right_panel(event, cx) {
                                cx.stop_propagation();
                            }
                        });
                    }
                });
                let release = shell.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = release.update(cx, |this, cx| {
                            if this.right_resize.is_some() {
                                this.release_resizes(cx);
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    fn drag_right_panel(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some((start, width)) = self.right_resize else {
            return false;
        };
        if event.pressed_button == Some(MouseButton::Left) {
            let width = width - (event.position.x - start).as_f32();
            self.drag_resize(ResizeTarget::RightPanel, width, cx);
        } else {
            self.release_resizes(cx);
        }
        true
    }

    /// Client-decorated Linux: the bar ends left of the window controls.
    /// The panel's width as drawn: the user's width, widened while Windows'
    /// controls need room beside the corner's tools. The stored width stays
    /// as the user set it, so closing a Mono gives it back.
    pub(super) fn right_panel_width(&self) -> f32 {
        self.workspace.right_panel_width.max(self.right_panel_min)
    }
    fn titlebar_controls_space(&self, bar: AnyElement, window: &Window) -> AnyElement {
        let room = client_controls_width(window) - corner_controls_width(window);
        if room == 0. {
            return bar;
        }
        div()
            .w_full()
            .h(px(TITLE_BAR_HEIGHT))
            .pr(px(room))
            .child(bar)
            .into_any_element()
    }
    fn titlebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let bar = self.titlebar_content(window, cx);
        self.titlebar_controls_space(bar, window)
    }
    fn titlebar_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // Same hierarchy as TitleBar.tsx's inset layout: window navigation and
        // session tabs share the outer shell, above the rounded workspace card.
        // Windows' controls sit in the settings header's padding, so its
        // bottom rule still runs beneath them. Session bars leave them to the
        // corner (`toggle_room`, `corner_room`).
        let controls = px(self.window_controls);
        if let Some(settings) = self
            .settings
            .clone()
            .filter(|_| self.settings_fill_window())
        {
            let classic = self.workspace.boxy_layout();
            let lead = if classic {
                self.strip_lead(cx)
            } else {
                self.navigation_width() + 6.
            };
            let search = !self.workspace.classic_layout && !self.settings_nav_visible;
            let header = settings.update(cx, |v, cx| v.header(!classic, search, cx));
            return div()
                .h(px(TITLE_BAR_HEIGHT))
                .flex_shrink_0()
                .flex()
                .items_center()
                .pr(controls)
                .when(classic, |d| d.border_b_1().border_color(content(0.1)))
                .child(if classic {
                    titlebar_drag_area()
                        .w(px(lead))
                        .flex_shrink_0()
                        .into_any_element()
                } else {
                    self.navigation(cx).into_any_element()
                })
                .child(header)
                .into_any_element();
        }
        let classic = self.workspace.boxy_layout();
        div()
            .h(px(TITLE_BAR_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .when(self.workspace.classic_layout, |d| d.items_start())
            // Classic: the strip heads the workspace column, above a rule.
            .when(classic, |d| {
                d.border_b_1().border_color(crate::right_panel::stroke())
            })
            .child(if classic && !self.classic_titlebar_spans_window(cx) {
                // The navigation floats over the sidebar's header
                // (classic_body); the strip keeps only the part it uncovers.
                titlebar_drag_area()
                    .w(px(self.strip_lead(cx)))
                    .flex_shrink_0()
                    .into_any_element()
            } else {
                self.navigation(cx).into_any_element()
            })
            // The tabs live in each group's strip, below.
            .child(titlebar_drag_area().flex_1().min_w_0())
            .child(if classic {
                // The toggle holds the window's corner (classic_body); the
                // strip keeps only the part an open panel leaves uncovered.
                titlebar_drag_area()
                    .w(px(self.strip_trail(cx)))
                    .flex_shrink_0()
                    .into_any_element()
            } else {
                self.panel_toggle(window, cx)
            })
            .into_any()
    }

    /// TitleBar.tsx's right panel toggle, `pl-1.5 pr-3` clear of the edge.
    fn panel_toggle(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mono = self.mono_active(cx);
        if !mono
            && (self.workspace.in_chats()
                || (self.workspace.classic_layout && !self.project_rail_tree_on()))
        {
            return div().into_any_element();
        }
        if self.workspace.boxy_layout() && !mono {
            return self.classic_corner(window, cx);
        }
        let toggle = (mono || self.git.read(cx).available()) && !self.tool_bar_shown(cx);
        let dot = !mono && self.git.read(cx).has_changes();
        let panel_active = self.workspace.right_panel_open;
        let tabs = if mono && panel_active {
            self.monos.clone().map(|m| {
                m.update(cx, |m, cx| {
                    m.overview_controls(
                        self.right_panel_width() >= 312. + self.window_controls,
                        window,
                        cx,
                    )
                })
            })
        } else {
            self.right_panel
                .as_ref()
                .filter(|_| panel_active && !mono && toggle)
                .map(|panel| {
                    panel
                        .read(cx)
                        .tabs
                        .clone()
                        .cached(
                            StyleRefinement::default()
                                .w(px(self.project_tabs_width(cx)))
                                .h(px(TITLE_BAR_HEIGHT)),
                        )
                        .into_any_element()
                })
        };
        let show_tabs = tabs.is_some();
        div()
            .relative()
            .w(px(self.toggle_room(cx)))
            .h(px(TITLE_BAR_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .map(|d| {
                if self.tool_bar_shown(cx) {
                    return d
                        .justify_center()
                        .pr(px(self.window_controls))
                        .child(self.file_search_button(cx));
                }
                if !toggle {
                    return d
                        .pl_1p5()
                        .pr(px(12. + self.window_controls))
                        .child(self.file_search_button(cx));
                }
                let ink = if panel_active && !self.workspace.boxy_layout() {
                    content(1.)
                } else {
                    content(0.5)
                };
                let toggle_label = if dot {
                    TOGGLE_RIGHT_PANEL_DOT_LABEL
                } else {
                    TOGGLE_RIGHT_PANEL_LABEL
                };
                d.child(
                    div()
                        .h_full()
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .pl(px(if show_tabs && !self.workspace.boxy_layout() {
                            CORNER_TABS_LEAD
                        } else {
                            6.
                        }))
                        .pr(px(12. + self.window_controls))
                        .when_some(tabs, |d, tabs| {
                            d.child(tabs).when(!mono, |d| {
                                d.child(
                                    titlebar_drag_area()
                                        .flex_1()
                                        .min_w_0()
                                        .debug_selector(|| "right-panel-bar".into())
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(Self::open_panel_strip_menu),
                                        ),
                                )
                            })
                        })
                        .children(self.project_diff_stat(cx))
                        .child(self.file_search_button(cx).mx(px(CORNER_CONTROL_GAP)))
                        .child(
                            div()
                                .id("toggle-right-panel")
                                .debug_selector(|| "toggle-right-panel".into())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .role(Role::Button)
                                .aria_label(toggle_label)
                                .tooltip(tip(toggle_label))
                                .aria_toggled(if panel_active {
                                    gpui::Toggled::True
                                } else {
                                    gpui::Toggled::False
                                })
                                .group("toggle-right-panel")
                                .cursor_pointer()
                                .size(px(24.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .hover(|s| s.bg(content(0.1)))
                                .child(
                                    div()
                                        .relative()
                                        .size(px(14.))
                                        .child(
                                            icon("sidebar-right", 14.)
                                                .text_color(ink)
                                                .group_hover("toggle-right-panel", |s| {
                                                    s.text_color(content(1.))
                                                }),
                                        )
                                        .when(dot, |d| {
                                            d.child(
                                                div()
                                                    .absolute()
                                                    .top(px(-2.))
                                                    .right(px(-2.))
                                                    .size(px(6.))
                                                    .rounded_full()
                                                    .bg(accent_color()),
                                            )
                                        }),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_right_panel(window, cx)
                                })),
                        ),
                )
            })
            .when(show_tabs && !self.workspace.boxy_layout(), |d| {
                // The card has 6px of outer padding and a 1px right border.
                // Keep the rule on its divider even during the opening slide.
                let offset = self.toggle_room(cx) - (self.right_drawn + 7.);
                d.child(
                    self.right_panel_resize_handle("titlebar-right-panel-resize", cx)
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(offset - 2.5))
                        .child(
                            div()
                                .id("project-tabs-separator")
                                .debug_selector(|| "project-tabs-separator".into())
                                .absolute()
                                .left(px(2.5))
                                .top(px((TITLE_BAR_HEIGHT - 16.) / 2.))
                                .w(px(1.))
                                .h(px(16.))
                                .bg(crate::right_panel::stroke())
                                .when(
                                    self.right_resize.is_some() || self.right_resize_hovered,
                                    |d| d.bg(content(0.16)),
                                )
                                .group_hover("resize-handle", |s| s.bg(content(0.16))),
                        ),
                )
            })
            .into_any()
    }
    fn project_diff_stat(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let width = self.diff_stat_room(cx);
        // With no Changes tab, the stat marks the open Changes pane.
        let selected = self.workspace.right_panel_open
            && self
                .right_panel
                .as_ref()
                .is_some_and(|p| p.read(cx).tab() == crate::right_panel::RightTab::Changes);
        (width > 0.).then(|| {
            crate::right_panel::diff_stat(self.git.read(cx).stats.as_ref(), width)
                .when(selected, |d| d.bg(content(0.1)))
                .map(|d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(content(0.1)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            // A second click closes the pane the first one opened.
                            if selected {
                                this.set_right_panel_open(false, window, cx);
                                this.invalidate_chrome(cx);
                                return;
                            }
                            this.ensure_right_panel(window, cx);
                            let panel = this.right_panel.clone().unwrap();
                            let previous = panel.read(cx).tab();
                            let changes = crate::right_panel::RightTab::Changes;
                            if previous != changes {
                                this.corner_reveal =
                                    Some(crate::project_tabs::TabReveal::new(changes, previous));
                            }
                            panel.update(cx, |panel, cx| panel.select(changes, cx));
                            this.set_right_panel_open(true, window, cx);
                            panel.update(cx, |panel, cx| panel.focus_pane(window, cx));
                            this.invalidate_chrome(cx);
                            cx.notify();
                        }))
                })
                .into_any_element()
        })
    }
    fn file_search_button(&self, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        let label = if cfg!(target_os = "macos") {
            "Search Everywhere (⇧⇧)"
        } else {
            "Search Everywhere (Shift Shift)"
        };
        icon_button("titlebar-file-search", label, "search")
            .debug_selector(|| "titlebar-file-search".into())
            .flex_shrink_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(
                cx.listener(|this, _, window, cx| this.open_everywhere(None, None, window, cx)),
            )
    }
    fn diff_stat_room(&self, cx: &App) -> f32 {
        if self.mono_active(cx)
            || self.workspace.in_chats()
            || !self.git.read(cx).available()
            || self.tool_bar_shown(cx)
        {
            return 0.;
        }
        let natural = crate::right_panel::diff_stat_width(self.git.read(cx).stats.as_ref());
        if !self.workspace.right_panel_open {
            return natural;
        }
        let controls = crate::right_panel::tab_icons_width(self.right_tab_count(cx))
            + 6.
            + CORNER_BUTTONS_WIDTH
            + 12.
            + self.window_controls;
        natural.min((self.right_panel_width() - controls).max(48.))
    }
    fn project_tabs_width(&self, cx: &App) -> f32 {
        let padding = if self.workspace.boxy_layout() {
            24.
        } else {
            12.
        };
        (self.right_panel_width()
            - self.diff_stat_room(cx)
            - CORNER_BUTTONS_WIDTH
            - padding
            - self.window_controls)
            .clamp(
                crate::right_panel::tab_icons_width(self.right_tab_count(cx)),
                crate::right_panel::tabs_width(self.right_tab_count(cx)),
            )
    }
    /// Explorer, History and Worktrees. Changes opens from the diff stat instead.
    /// A right click on the title bar beside the right panel's tabs: the
    /// strip's own menu.
    pub(super) fn open_panel_strip_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.right_panel.clone() {
            // The press must not move the focus the menu is about to take.
            window.prevent_default();
            cx.stop_propagation();
            panel.update(cx, |panel, cx| {
                panel.open_strip_menu(event.position, window, cx)
            });
        }
    }
    fn right_tab_count(&self, cx: &App) -> usize {
        let hidden = self.workspace.right_panel_hidden.len().min(2);
        3 - hidden
            + (self.right_panel.as_ref()).map_or(0, |panel| panel.read(cx).extra_tabs().len())
    }
    /// The toggle's room at the end of the strip: `pl-1.5`, the button, `pr-3`.
    fn toggle_room(&self, cx: &App) -> f32 {
        if self.workspace.boxy_layout() {
            return self.corner_room(cx);
        }
        // Client-drawn window controls hold the corner's right end.
        let controls = self.window_controls;
        if self.tool_bar_shown(cx) {
            return tool_bar::WIDTH + controls;
        }
        if self.mono_active(cx) || self.git.read(cx).available() {
            if self.workspace.right_panel_open {
                if self.mono_active(cx) {
                    let minimum = if self.right_panel_width() >= 312. + controls {
                        312.
                    } else {
                        252.
                    };
                    return (self.right_drawn + 7.).max(minimum + controls);
                }
                // Follow the rounded panel's left edge, including the card's
                // right inset, while keeping room for all controls when narrow.
                (self.right_drawn + 7.).max(
                    CORNER_TABS_LEAD
                        + self.project_tabs_width(cx)
                        + self.diff_stat_room(cx)
                        + CORNER_BUTTONS_WIDTH
                        + 12.
                        + controls,
                )
            } else {
                6. + self.diff_stat_room(cx) + CORNER_BUTTONS_WIDTH + 12. + controls
            }
        } else {
            6. + 24. + 12. + controls
        }
    }
    /// Classic: the strip's room after its tabs, wherever the toggle
    /// overhangs an open right panel.
    fn strip_trail(&self, cx: &App) -> f32 {
        (self.toggle_room(cx) - self.right_drawn - self.tool_bar_width(cx)).max(0.)
    }
    fn menu_open(&self, target: &MenuTarget) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|open| open.target == *target)
    }
    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            self.clear_context_selection();
            self.invalidate_chrome(cx);
            cx.notify();
        }
    }
    /// The open menu, at its anchor.
    pub(super) fn menu_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.menu
            .as_ref()
            .map(|open| {
                let point = matches!(open.anchor, Anchor::Point(_));
                let beside = matches!(open.target, MenuTarget::Project { .. });
                // Context menus open at the pointer, as ExplorerMenu
                // does; TabGroupMenu hangs its top-left corner there.
                menu_popover(&open.menu, open.anchor.clone(), cx)
                    .when(
                        self.workspace.classic_layout && open.target == MenuTarget::SessionFilter,
                        |p| p.align(Align::End).gap(2.),
                    )
                    .when(point, |p| p.gap(0.))
                    .when(beside, |p| p.side(Side::Right))
                    .when(open.target == MenuTarget::RailSessions, |p| {
                        p.side(Side::Right).align(Align::Start).max_height(520.)
                    })
                    .when(open.target == MenuTarget::SidebarOptions, |p| {
                        p.align(Align::Start)
                    })
                    .when(open.target == MenuTarget::Actions, |p| {
                        p.side(Side::Top).align(crate::popover::Align::End)
                    })
                    .when(
                        matches!(
                            open.target,
                            MenuTarget::Databases
                                | MenuTarget::DatabaseImport
                                | MenuTarget::KeepAwake
                                | MenuTarget::HarnessUpdates
                        ),
                        |p| {
                            p.side(Side::Top)
                                .align(crate::popover::Align::End)
                                .max_height(560.)
                        },
                    )
                    .when(open.target == MenuTarget::RunningTerminals, |p| {
                        p.side(Side::Top).align(crate::popover::Align::End)
                    })
                    // Over the sidebar's user card, as wide as it.
                    .when(open.target == MenuTarget::BrowseUser, |p| {
                        p.side(Side::Top).align(Align::Start).gap(4.)
                    })
                    .when(matches!(open.target, MenuTarget::FooterChip(_)), |p| {
                        p.side(Side::Top).align(crate::popover::Align::End)
                    })
            })
            .map(|popover| popover.into_any_element())
    }
    pub(crate) fn open_menu(
        &mut self,
        target: MenuTarget,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_preview(cx);
        self.menu_rename_host = self.list_rename_host(cx);
        // Close the previous menu first, so the new one remembers the focus
        // that was there before either opened.
        self.menu = None;
        let mut events = Vec::new();
        let (label, items, width, style) = self.menu_items(&target, &mut events, window, cx);
        let menu = cx.new(|cx| {
            let menu = Menu::new(label, items, window, cx)
                .width(width)
                .style(style);
            // A source's submenu names the agents' access levels in full
            // ("Agents: Read & write, never ask").
            if target == MenuTarget::Databases {
                menu.submenu_width(280.)
            } else {
                menu
            }
        });
        events.push(
            cx.subscribe_in(&menu, window, |this, _, event: &MenuEvent, window, cx| {
                if let MenuEvent::Picked(id, _) = event
                    && let Some(open) = this
                        .menu
                        .as_ref()
                        .filter(|m| m.target == MenuTarget::SidebarOptions)
                {
                    let _ = open;
                    this.pick_sidebar_option(&id.clone(), window, cx);
                    return;
                }
                // Ticking a found connection keeps the import menu open.
                if let MenuEvent::Picked(id, _) = event
                    && let Some(open) = this
                        .menu
                        .as_ref()
                        .filter(|m| m.target == MenuTarget::DatabaseImport)
                    && id.starts_with("pick:")
                {
                    let menu = open.menu.clone();
                    this.toggle_found(id);
                    let items = this.database_import_menu();
                    menu.update(cx, |menu, cx| menu.replace_items(items, cx));
                    return;
                }
                // A project row opens or closes its sessions, here and in
                // the rail's own tree; the menu stays.
                if let MenuEvent::Picked(id, _) = event
                    && let Some(project) = id.strip_prefix("rail-project:")
                    && let Some(open) = this
                        .menu
                        .as_ref()
                        .filter(|m| m.target == MenuTarget::RailSessions)
                {
                    let menu = open.menu.clone();
                    this.toggle_project_rail_expanded(project, cx);
                    let items = this.rail_sessions_menu_items(cx);
                    menu.update(cx, |menu, cx| menu.replace_items(items, cx));
                    return;
                }
                if let MenuEvent::Picked(id, _) = event
                    && id != "archived"
                    && let Some(open) = this
                        .menu
                        .as_ref()
                        .filter(|m| m.target == MenuTarget::SessionFilter)
                {
                    let menu = open.menu.clone();
                    this.change_session_filter(id, cx);
                    let items = this.filter_menu_items(cx);
                    menu.update(cx, |menu, cx| menu.replace_items(items, cx));
                    return;
                }
                let Some(open) = this.menu.take() else {
                    return;
                };
                let target = open.target.clone();
                if let MenuEvent::Picked(id, row) = event {
                    this.run_menu(target, id, *row, window, cx);
                }
                this.clear_context_selection();
                this.invalidate_chrome(cx);
                cx.notify();
            }),
        );
        self.menu = Some(ShellMenu {
            target,
            anchor,
            menu,
            _events: events,
        });
        self.invalidate_chrome(cx);
        cx.notify();
    }
    fn menu_items(
        &self,
        target: &MenuTarget,
        events: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (SharedString, Vec<MenuItem>, f32, MenuStyle) {
        if let Some(menu) = self.terminal_menu_items(target, cx) {
            return menu;
        }
        let title = |id: &i64| {
            self.session_summaries
                .get(id)
                .map(|_| self.session_metadata(*id, cx).display_title())
                .unwrap_or_default()
        };
        match target {
            // Answered by terminal_menu_items above.
            MenuTarget::TerminalTab(_)
            | MenuTarget::RunningTerminals
            | MenuTarget::FooterChip(_) => ("".into(), Vec::new(), 160., MenuStyle::Explorer),
            MenuTarget::ToolBar => (
                "Tool window bar".into(),
                self.tool_bar_menu(cx),
                200.,
                MenuStyle::Explorer,
            ),
            MenuTarget::Actions => (
                "Actions".into(),
                self.actions_menu(cx),
                240.,
                MenuStyle::Explorer,
            ),
            MenuTarget::Databases => (
                "Databases".into(),
                self.databases_menu(cx),
                300.,
                MenuStyle::Explorer,
            ),
            MenuTarget::KeepAwake => (
                "Keep computer awake".into(),
                self.keep_awake_menu(cx),
                300.,
                MenuStyle::Access,
            ),
            MenuTarget::HarnessUpdates => (
                "Harness updates".into(),
                self.harness_updates_menu(cx),
                320.,
                MenuStyle::Explorer,
            ),
            MenuTarget::DatabaseImport => (
                "Import connections".into(),
                self.database_import_menu(),
                380.,
                MenuStyle::Explorer,
            ),
            MenuTarget::RailSessions => (
                "Sessions".into(),
                self.rail_sessions_menu_items(cx),
                280.,
                MenuStyle::Explorer,
            ),
            MenuTarget::RailWorktree { project, path } => self.rail_worktree_menu(project, path),
            MenuTarget::GroupTab(id) => self.group_tab_menu(*id, cx),
            MenuTarget::GroupAdd(_) => self.group_add_menu(cx),
            MenuTarget::GroupMore(visible) => self.group_more_menu(*visible),
            MenuTarget::Mode(mode) => self.mode_menu(*mode),
            MenuTarget::BrowseTab(pane) => self.browse_tab_menu(*pane, cx),
            MenuTarget::BrowseSidebar => self.browse_sidebar_menu(),
            MenuTarget::BrowseFolder(id) => self.browse_folder_menu(*id),
            MenuTarget::BrowseUser => self.browse_user_menu(),
            MenuTarget::Session(id) => (
                format!("Session actions for {}", title(id)).into(),
                self.session_menu_items(*id, cx),
                228.,
                MenuStyle::Explorer,
            ),
            MenuTarget::Folder(folder) => (
                "Folder actions".into(),
                self.folder_menu_items(folder, events, cx),
                228.,
                MenuStyle::Explorer,
            ),
            MenuTarget::TerminalDock => {
                let side = self
                    .workspace
                    .docks
                    .get(&self.workspace.project)
                    .map_or(DockSide::Bottom, |d| d.side);
                (
                    "Move terminal".into(),
                    [
                        ("bottom", "Dock Bottom", DockSide::Bottom),
                        ("top", "Dock Top", DockSide::Top),
                        ("left", "Dock Left", DockSide::Left),
                        ("right", "Dock Right", DockSide::Right),
                    ]
                    .into_iter()
                    .map(|(id, label, s)| MenuAction::new(id, label).checked(s == side).into())
                    .collect(),
                    160.,
                    MenuStyle::Explorer,
                )
            }
            MenuTarget::SessionFilter => (
                "Filter sessions".into(),
                self.filter_menu_items(cx),
                228.,
                MenuStyle::Filter,
            ),
            MenuTarget::SidebarOptions => (
                "Sidebar options".into(),
                self.sidebar_options_menu_items(),
                184.,
                MenuStyle::Filter,
            ),
            MenuTarget::ProjectRailAdd => (
                "Open project".into(),
                vec![
                    MenuAction::new("open-project", "Open folder…")
                        .icon("folder-add")
                        .into(),
                    MenuAction::new("clone-repository", "Clone repository…")
                        .icon("git-branch")
                        .into(),
                    MenuAction::new("archived-projects", "Archived projects…")
                        .icon("archive")
                        .into(),
                ],
                230.,
                MenuStyle::Explorer,
            ),
            MenuTarget::CompactProjectPicker => {
                let (monos, active) = self
                    .monos
                    .as_ref()
                    .filter(|_| self.workspace.classic_layout && self.workspace.preferences.monos)
                    .map(|manager| {
                        let manager = manager.read(cx);
                        let monos = manager
                            .roster
                            .monos
                            .iter()
                            .map(|mono| crate::pickers::PickerMono {
                                id: mono.id.clone(),
                                name: mono.label(),
                                mascot: mono.mascot.clone(),
                                color: mono.color,
                            })
                            .collect();
                        (monos, manager.active.clone())
                    })
                    .unwrap_or_default();
                let picker = cx.new(|cx| {
                    ProjectPicker::new(&self.workspace.projects, &self.workspace.project, cx)
                        .appearance(self.workspace.project_appearance.clone())
                        .monos(monos, active, cx)
                });
                events.push(cx.subscribe_in(
                    &picker,
                    window,
                    |this, _, picked: &ProjectPicked, window, cx| {
                        this.close_menu(cx);
                        match picked {
                            ProjectPicked::Project(path) => {
                                this.select_project(path.clone(), window, cx)
                            }
                            ProjectPicked::Mono(id) => {
                                if let Some(monos) = this.monos.clone() {
                                    monos.update(cx, |m, cx| m.open(id, window, cx));
                                }
                            }
                            ProjectPicked::New => this.open_project(cx),
                        }
                        this.focus_active(window, cx);
                        this.invalidate_chrome(cx);
                        cx.notify();
                    },
                ));
                let focus = picker.read(cx).search_focus(cx);
                (
                    "Switch project".into(),
                    vec![MenuItem::Custom(picker.into(), focus)],
                    286.,
                    MenuStyle::Switcher,
                )
            }
            // SidebarWorktreeSwitcher's menu under the project header.
            MenuTarget::Header => {
                let picker = cx.new(|cx| {
                    ProjectPicker::new(&self.workspace.projects, &self.workspace.project, cx)
                        .appearance(self.workspace.project_appearance.clone())
                });
                events.push(cx.subscribe_in(
                    &picker,
                    window,
                    |this, _, picked: &ProjectPicked, window, cx| {
                        this.close_menu(cx);
                        match picked {
                            ProjectPicked::Project(path) if *path != this.workspace.project => {
                                this.select_project(path.clone(), window, cx)
                            }
                            ProjectPicked::Project(_) | ProjectPicked::Mono(_) => {}
                            ProjectPicked::New => this.open_project(cx),
                        }
                        this.focus_active(window, cx);
                        this.invalidate_chrome(cx);
                        cx.notify();
                    },
                ));
                let focus = picker.read(cx).search_focus(cx);
                let branch = self
                    .worktree_focus
                    .get(&self.workspace.project)
                    .and_then(|focus| focus.branch.clone())
                    .or_else(|| {
                        crate::conversation::git_branch(std::path::Path::new(
                            &self.workspace.project,
                        ))
                    });
                let worktree = MenuAction::new("switch-worktree", "Switch worktree")
                    .icon("folder-tree")
                    .flyout(self.worktree_flyout(events, window, cx));
                (
                    format!("{} menu", self.project_label(&self.workspace.project)).into(),
                    vec![
                        match branch {
                            Some(branch) => worktree.value(branch),
                            None => worktree,
                        }
                        .into(),
                        MenuItem::Separator,
                        MenuAction::new("switch-project", "Switch project")
                            .icon("folder")
                            .flyout(Flyout {
                                view: picker.into(),
                                width: 286.,
                                padding: 0.,
                                height: None,
                                max_height: Some(380.),
                                focus: Some(focus),
                                surface: None,
                            })
                            .into(),
                        MenuAction::new("project-settings", "Project settings")
                            .icon("sliders")
                            .flyout(self.project_settings_flyout(events, window, cx))
                            .into(),
                        MenuAction::new("settings", "Settings")
                            .icon("settings")
                            .shortcut(format!("{MOD},"))
                            .into(),
                    ],
                    240.,
                    MenuStyle::Switcher,
                )
            }
            MenuTarget::ProjectRailGroup(id) => {
                let controls = self.project_rail_group_controls(id, events, window, cx);
                (
                    "Project group actions".into(),
                    vec![
                        MenuItem::Custom(controls.clone().into(), controls.read(cx).focus(cx)),
                        MenuItem::Separator,
                    ]
                    .into_iter()
                    .chain(self.project_group_sleep_menu(id, cx))
                    .chain([MenuAction::new("delete-project-group", "Delete group")
                        .icon("trash")
                        .description("Projects will become ungrouped")
                        .danger()
                        .into()])
                    .collect(),
                    260.,
                    MenuStyle::Group,
                )
            }
            // Chats is the app's own: no appearance, no folder actions, and
            // nothing that would take it off the rail.
            MenuTarget::Project { path, .. } if self.workspace.is_chats(path) => (
                "Chats actions".into(),
                vec![
                    MenuAction::new("show-conversations", "All conversations…")
                        .icon("chat")
                        .into(),
                    MenuAction::new("show-archived", "Show archived…")
                        .icon("archive")
                        .into(),
                    MenuAction::new("import-claude", "Import from claude.ai…")
                        .icon("arrow-down-circle")
                        .into(),
                    MenuItem::Separator,
                    self.project_notification_menu(path).into(),
                    MenuAction::new("reveal", REVEAL_LABEL)
                        .icon("folder-open")
                        .into(),
                ],
                260.,
                MenuStyle::Group,
            ),
            MenuTarget::ProjectNew { path } => {
                let row = |id: &'static str,
                           label: &'static str,
                           icon: &'static str,
                           action: &dyn gpui::Action| {
                    let item = MenuAction::new(id, label).icon(icon);
                    match empty_workspace::bound_shortcut(action, cx) {
                        Some(keys) => item.shortcut(keys),
                        None => item,
                    }
                };
                (
                    format!("New in {}", project_name(path)).into(),
                    vec![
                        row("new-session", "New Session", "plus", &NewCodex).into(),
                        row("new-terminal", "New Terminal", "terminal", &NewTerminal).into(),
                        row("new-browser", "New Browser", "globe", &NewBrowser).into(),
                    ],
                    220.,
                    MenuStyle::Explorer,
                )
            }
            // TabGroupMenu's appearance controls and project actions.
            MenuTarget::Project { path, rail } => {
                let controls = self.project_appearance_controls(path, events, window, cx);
                let mut items: Vec<MenuItem> = Vec::new();
                if *rail {
                    items.extend([
                        MenuAction::new("new-session", "New session")
                            .icon("plus")
                            .into(),
                        MenuAction::new("new-terminal", "New terminal")
                            .icon("terminal")
                            .into(),
                        MenuAction::new("new-browser", "New browser")
                            .icon("globe")
                            .into(),
                        MenuItem::Separator,
                    ]);
                }
                items.extend([
                    MenuItem::Custom(controls.clone().into(), controls.read(cx).focus(cx)),
                    MenuItem::Separator,
                    MenuAction::new("project-theme", "Theme colors")
                        .icon("palette")
                        .into(),
                    MenuAction::new("background", "Background image")
                        .icon("image-add")
                        .into(),
                    MenuAction::new("terminal-setup", "Terminal setup…")
                        .icon("terminal")
                        .into(),
                ]);
                items.extend(self.code_settings_menu_items(path, cx));
                if *rail {
                    let mut groups = vec![MenuAction::new("project-group:new", "New group…")];
                    if self.workspace.project_rail_assignments.contains_key(path) {
                        groups.push(MenuAction::new("project-group:", "No group"));
                    }
                    groups.extend(self.workspace.project_rail_groups.iter().map(|group| {
                        MenuAction::new(format!("project-group:{}", group.id), group.name.clone())
                            .checked(
                                self.workspace.project_rail_assignments.get(path)
                                    == Some(&group.id),
                            )
                    }));
                    let pinned = self.workspace.project_rail_pinned.contains(path);
                    items.extend([
                        MenuAction::new("project-group", "Move to group")
                            .icon("folder-tree")
                            .submenu(groups)
                            .into(),
                        MenuAction::new(
                            "pin",
                            if pinned {
                                "Unpin project"
                            } else {
                                "Pin project"
                            },
                        )
                        .icon(if pinned { "pin-off" } else { "pin" })
                        .into(),
                    ]);
                }
                let peers = self.workspace.project_peers(path);
                if peers.len() > 1 {
                    let ix = peers.iter().position(|p| p == path).unwrap_or(0);
                    let (first, last) = (ix == 0, ix + 1 == peers.len());
                    let (back, forward) = if self.workspace.classic_layout {
                        ("Move up", "Move down")
                    } else {
                        ("Move left", "Move right")
                    };
                    let shortcut = |command| {
                        crate::settings::command_shortcut(&self.workspace.preferences, command)
                    };
                    let step = |id, label, command, disabled| {
                        let action = MenuAction::new(id, label).disabled(disabled);
                        match shortcut(command) {
                            Some(keys) => action.shortcut(keys),
                            None => action,
                        }
                    };
                    items.push(
                        MenuAction::new("move", "Move")
                            .icon("chevrons-up-down")
                            .submenu(vec![
                                step("move:back", back, "Project: Move Back", first),
                                step("move:forward", forward, "Project: Move Forward", last),
                                MenuAction::new("move:start", "Move to start").disabled(first),
                                MenuAction::new("move:end", "Move to end").disabled(last),
                            ])
                            .into(),
                    );
                }
                if *rail && self.offers_new_worktree(path) {
                    items.push(
                        MenuAction::new("new-worktree", "New worktree…")
                            .icon("folder-tree")
                            .into(),
                    );
                }
                items.extend([
                    MenuAction::new("reveal", REVEAL_LABEL)
                        .icon("folder-open")
                        .into(),
                    self.external_editor_menu().into(),
                    MenuItem::Separator,
                    self.project_notification_menu(path).into(),
                    self.browser_profile_menu(path).into(),
                    MenuItem::Separator,
                ]);
                items.extend(self.project_sleep_menu(path, cx));
                items.extend([
                    MenuItem::Separator,
                    MenuAction::new("show-conversations", "All conversations…")
                        .icon("chat")
                        .into(),
                    MenuAction::new("show-archived", "Show archived…")
                        .icon("archive")
                        .into(),
                    MenuItem::Separator,
                    MenuAction::new("archive", "Archive").icon("archive").into(),
                    MenuAction::new("delete", "Delete")
                        .icon("trash")
                        .danger()
                        .into(),
                ]);
                (
                    format!("Project actions for {}", project_name(path)).into(),
                    items,
                    260.,
                    MenuStyle::Group,
                )
            }
        }
    }
    fn run_menu(
        &mut self,
        target: MenuTarget,
        action: &str,
        row: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            MenuTarget::TerminalTab(ix) => self.run_terminal_tab_menu(ix, action, window, cx),
            MenuTarget::RunningTerminals => self.run_running_terminals_menu(action, window, cx),
            MenuTarget::FooterChip(id) => self.run_code_chip_menu(id, action, window, cx),
            MenuTarget::Actions => self.run_actions_menu(action, window, cx),
            MenuTarget::Databases => self.run_databases_menu(action, window, cx),
            MenuTarget::KeepAwake => self.run_keep_awake_menu(action, cx),
            MenuTarget::ToolBar => self.run_tool_bar_menu(action, cx),
            MenuTarget::HarnessUpdates => self.run_harness_updates_menu(action, cx),
            MenuTarget::DatabaseImport => self.run_database_import_menu(action, window, cx),
            MenuTarget::GroupTab(id) => self.run_group_tab_menu(id, action, window, cx),
            MenuTarget::GroupAdd(visible) => self.run_group_add_menu(visible, action, window, cx),
            MenuTarget::GroupMore(visible) => self.run_group_more_menu(visible, action, window, cx),
            MenuTarget::Mode(mode) => self.run_mode_menu(mode, action, window, cx),
            MenuTarget::BrowseTab(pane) => self.run_browse_tab_menu(pane, action, window, cx),
            MenuTarget::BrowseSidebar => self.run_browse_sidebar_menu(action, window, cx),
            MenuTarget::BrowseFolder(id) => self.run_browse_folder_menu(id, action, window, cx),
            MenuTarget::BrowseUser => self.run_browse_user_menu(action, window, cx),
            MenuTarget::TerminalDock => {
                let side = match action {
                    "top" => DockSide::Top,
                    "left" => DockSide::Left,
                    "right" => DockSide::Right,
                    _ => DockSide::Bottom,
                };
                self.set_dock_side(side, cx);
            }
            MenuTarget::SessionFilter => self.change_session_filter(action, cx),
            MenuTarget::SidebarOptions => self.pick_sidebar_option(action, window, cx),
            MenuTarget::Session(id) => self.run_session_menu(id, action, window, cx),
            MenuTarget::Folder(folder) => self.run_folder_menu(folder, action, window, cx),
            MenuTarget::ProjectRailAdd => match action {
                "open-project" => self.open_project(cx),
                "clone-repository" => self.open_clone_dialog(window, cx),
                "archived-projects" => {
                    self.open_archive(None, Some(crate::archive_view::Scope::Projects), window, cx)
                }
                _ => {}
            },
            MenuTarget::CompactProjectPicker => {}
            MenuTarget::RailWorktree { project, path } => {
                self.run_rail_worktree_menu(project, path, action, window, cx)
            }
            MenuTarget::RailSessions => {
                if let Some(id) = action
                    .strip_prefix("rail-session:")
                    .and_then(|id| id.parse::<i64>().ok())
                {
                    self.open(id, window, cx);
                }
            }
            MenuTarget::ProjectRailGroup(id) => {
                if self.run_project_group_sleep_menu(&id, action, window, cx) {
                } else if action == "delete-project-group" {
                    self.workspace.project_rail_groups.retain(|g| g.id != id);
                    self.workspace
                        .project_rail_assignments
                        .retain(|_, group| group != &id);
                    self.persist(cx);
                    self.projects_frame.update(cx, |_, cx| cx.notify());
                }
            }
            MenuTarget::Header => {
                // "Project settings" opens the project's menu beside its row.
                if action == "settings" {
                    self.open_settings(crate::settings::Section::General, window, cx);
                } else if action == "project-settings" {
                    let at = row
                        .map_or_else(Point::default, |r| Point::new(r.right(), r.top() - px(8.)));
                    let target = MenuTarget::Project {
                        path: self.workspace.project.clone(),
                        rail: false,
                    };
                    self.open_menu(target, Anchor::Point(at), window, cx);
                }
            }
            MenuTarget::ProjectNew { path } => {
                if self.workspace.is_chats(&path) {
                    return;
                }
                match action {
                    "new-session" => self.new_chat_from_rail(&path, window, cx),
                    "new-terminal" => self.new_terminal_in_project(&path, window, cx),
                    "new-browser" => self.new_browser_in_project(&path, window, cx),
                    _ => {}
                }
            }
            MenuTarget::Project { path, .. } => {
                if self.run_project_sleep_menu(&path, action, window, cx) {
                } else if action == "new-session" && !self.workspace.is_chats(&path) {
                    self.new_chat_from_rail(&path, window, cx);
                } else if action == "new-terminal" && !self.workspace.is_chats(&path) {
                    self.new_terminal_in_project(&path, window, cx);
                } else if action == "new-browser" && !self.workspace.is_chats(&path) {
                    self.new_browser_in_project(&path, window, cx);
                } else if action == "pin" {
                    self.toggle_project_rail_pin(&path, cx);
                } else if action == "project-group:new" {
                    let id = self.create_project_rail_group(Some(&path), cx);
                    let at = row.map_or_else(Point::default, |r| Point::new(r.left(), r.top()));
                    self.open_menu(
                        MenuTarget::ProjectRailGroup(id),
                        Anchor::Point(at),
                        window,
                        cx,
                    );
                } else if let Some(group) = action.strip_prefix("project-group:") {
                    self.assign_project_rail_group(&path, group, cx);
                } else if let Some(direction) = action.strip_prefix("move:") {
                    let moved = match direction {
                        "back" => self.workspace.step_project_order(&path, -1),
                        "forward" => self.workspace.step_project_order(&path, 1),
                        "start" => self.workspace.move_project_to_end(&path, -1),
                        _ => self.workspace.move_project_to_end(&path, 1),
                    };
                    if moved {
                        self.project_order_changed(&path, cx);
                    }
                } else if action == "reveal" {
                    cx.reveal_path(std::path::Path::new(&path));
                } else if action == "new-worktree" {
                    self.open_create_worktree_dialog(
                        path,
                        String::new(),
                        worktree_create::WorktreeOrigin::Rail,
                        window,
                        cx,
                    );
                } else if action == "project-theme" {
                    self.open_project_theme(path, window, cx);
                } else if action == "background" {
                    self.open_background_dialog(path, window, cx);
                } else if action == "terminal-setup" {
                    self.open_terminal_setup_dialog(path, window, cx);
                } else if let Some(page) = action.strip_prefix("code-settings:") {
                    self.open_code_settings_page(path, page, window, cx);
                } else if action == "show-conversations" {
                    self.open_conversations(
                        Some(path),
                        None,
                        crate::archive_view::Shelf::Active,
                        window,
                        cx,
                    );
                } else if action == "show-archived" {
                    self.open_archive(Some(path), None, window, cx);
                } else if action == "import-claude" {
                    self.import_claude_chats(window, cx);
                } else if action == "archive" {
                    self.archive_project(&path, window, cx);
                } else if action == "delete" {
                    self.confirm_delete_project(path, window, cx);
                } else if let Some(editor) = action
                    .strip_prefix("external-editor:")
                    .filter(|editor| *editor != "none")
                {
                    self.open_in_external_editor(editor, &path, cx);
                } else if action.starts_with("mute:") {
                    self.run_project_notification_menu(&path, action, window, cx);
                } else if action == "browser-isolated" {
                    self.toggle_browser_isolation(&path, cx);
                }
            }
        }
    }
    fn close_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_open = None;
        self.preview_close = None;
        if self.session_preview.take().is_some() {
            self.sidebar_frame.update(cx, |_, cx| cx.notify());
        }
    }
    fn sidebar_scrolled(&mut self, cx: &mut Context<Self>) {
        self.sidebar_last_scroll = Some(std::time::Instant::now());
        self.close_preview(cx);
        if let Some(id) = self.session_hover
            && let Some(anchor) = self.session_row_bounds.get(&id).cloned()
        {
            self.schedule_preview(id, anchor, cx);
        }
    }
    fn schedule_preview(&mut self, id: i64, anchor: AnchorSlot, cx: &mut Context<Self>) {
        if self.menu.is_some() || self.classic_worktree_picker.is_some() {
            return;
        }
        let settle = std::time::Duration::from_millis(180);
        let delay = self
            .sidebar_last_scroll
            .map(|last| settle.saturating_sub(last.elapsed()))
            .unwrap_or_default()
            + std::time::Duration::from_millis(120);
        self.preview_open = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let Ok(Some(store)) = this.update_in(cx, |this, window, cx| {
                if this.session_hover != Some(id)
                    || this.menu.is_some()
                    || !this.session_summaries.contains_key(&id)
                    || !anchor
                        .get()
                        .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
                {
                    return None;
                }
                this.session_preview = Some(SessionPreview {
                    id,
                    data: None,
                    anchor,
                    surface: AnchorSlot::default(),
                });
                this.sidebar_frame.update(cx, |_, cx| cx.notify());
                // An already-open conversation has its own live metadata.
                (!this.sessions.contains_key(&id)).then(|| this.store.clone())
            }) else {
                return;
            };
            let data = cx
                .background_executor()
                .spawn(async move { locked(&store).and_then(|store| store.session_preview(id)) })
                .await
                .ok();
            let _ = this.update(cx, |this, cx| {
                if let Some(preview) = this
                    .session_preview
                    .as_mut()
                    .filter(|preview| preview.id == id)
                {
                    preview.data = data;
                    this.sidebar_frame.update(cx, |_, cx| cx.notify());
                }
            });
        }));
    }
    fn hover_session(
        &mut self,
        id: i64,
        anchor: AnchorSlot,
        hovered: bool,
        compact: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.deleting.contains(&id) {
            return;
        }
        let previous = self.session_hover;
        if hovered {
            self.session_hover = Some(id);
        } else if self.session_hover == Some(id) {
            self.session_hover = None;
        }
        if previous != self.session_hover {
            self.sidebar_frame.update(cx, |_, cx| cx.notify());
        }
        if hovered && compact {
            self.preview_close = None;
            if self
                .session_preview
                .as_ref()
                .is_none_or(|preview| preview.id != id)
            {
                self.close_preview(cx);
                self.schedule_preview(id, anchor, cx);
            }
        } else {
            // A row's leave can arrive after the next row's enter. Do not
            // cancel that newer hover, or metadata loading for an open card.
            if self.session_hover.is_none()
                && self
                    .session_preview
                    .as_ref()
                    .is_none_or(|preview| preview.id != id)
            {
                self.preview_open = None;
            }
            if self
                .session_preview
                .as_ref()
                .is_some_and(|preview| preview.id == id)
            {
                self.schedule_preview_close(window, cx);
            }
        }
    }
    fn schedule_preview_close(&mut self, window: &Window, cx: &mut Context<Self>) {
        // During the entrance the card can already cover the gap beside its
        // row. The row's leave event must not undo the card's enter event.
        if self.session_preview.as_ref().is_some_and(|preview| {
            preview
                .surface
                .get()
                .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
        }) {
            self.preview_close = None;
            return;
        }
        self.preview_close = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let _ = this.update(cx, |this, cx| this.close_preview(cx));
        }));
    }
    fn session_row(&self, id: i64, cx: &mut Context<Self>) -> AnyElement {
        self.session_row_with(id, false, None, cx)
    }
    /// SessionCard, dense: `nested` for a session on another's rail; `rail`
    /// for a thread with one under it, and whether it is open.
    fn session_row_with(
        &self,
        id: i64,
        nested: bool,
        rail: Option<(&rails::Rail, bool)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(row) = self.rename_row(&session_groups::RenameTarget::Session(id), cx) {
            return row;
        }
        // A collapsed thread shows a chevron in its mark's place on hover:
        // selecting it opens the rail below.
        let expandable = rail.is_some_and(|(_, open)| !open);
        let mode = rail.map(|(rail, _)| match rail {
            rails::Rail::Agents(summary) => (
                "share",
                // fuchsia-200/90
                gpui::Hsla::from(rgb(0xf5d0fe)).opacity(0.9),
                format!(
                    "Orchestrator, {} {}",
                    summary.tasks.len(),
                    if summary.tasks.len() == 1 {
                        "agent"
                    } else {
                        "agents"
                    }
                ),
            ),
            rails::Rail::Started(children) => (
                "cursor-magic",
                // sky-200/90
                gpui::Hsla::from(rgb(0xbae6fd)).opacity(0.9),
                format!(
                    "Operator, started {} {}",
                    children.len(),
                    if children.len() == 1 {
                        "session"
                    } else {
                        "sessions"
                    }
                ),
            ),
        });
        // startedInView: one of its sessions is the one in view or chosen,
        // so the thread keeps its hover fill as the group's head.
        let started_in_view = match rail {
            Some((rails::Rail::Started(children), _)) => children
                .iter()
                .any(|c| self.selected_sessions.contains(c) || self.workspace.active == Some(*c)),
            _ => false,
        };
        let compact = nested || self.workspace.preferences.compact_session_cards;
        let side = if nested || !compact { 14. } else { 16. };
        if let Some(mark) = self.session_marks.get(&id) {
            mark.update(cx, |mark, cx| mark.set_size(side, cx));
        }
        let work_item = self.work_item_badge(id, compact, cx);
        let has_badges = work_item.is_some()
            || mode.is_some()
            || self.automation_state.session_automations.contains_key(&id);
        let session = self.session_metadata(id, cx);
        let active = self.selected_sessions.contains(&id) || self.workspace.active == Some(id);
        let anchor = self
            .session_row_bounds
            .get(&id)
            .cloned()
            .unwrap_or_default();
        self.sidebar_list.track_anchor(anchor.clone());
        let draft = session.has_saved_draft();
        let (model, branch, workspace_label) = if compact {
            (SharedString::default(), None, String::new())
        } else {
            let saved = self.session_details.get(&id);
            let live = self
                .sessions
                .get(&id)
                .and_then(|view| view.read(cx).sidebar_details());
            let (model, branch) = live.unwrap_or_else(|| {
                (
                    crate::pickers::cached_model_name(
                        Kind::from_id(&session.summary.provider),
                        saved.and_then(|data| data.model.as_deref()),
                    ),
                    None,
                )
            });
            let cwd = self
                .session_worktrees
                .get(&id)
                .and_then(|cwd| cwd.as_deref())
                .unwrap_or(&session.summary.cwd);
            let branch = branch
                .or_else(|| saved.and_then(|data| data.branch.clone()))
                .or_else(|| {
                    let git = self.git.read(cx);
                    (git.root == cwd)
                        .then(|| git.index.as_ref().and_then(|index| index.branch.clone()))
                        .flatten()
                });
            let directory = std::path::Path::new(cwd)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(cwd);
            let workspace_label = branch.clone().unwrap_or_else(|| directory.to_owned());
            (model, branch, workspace_label)
        };
        let pinned = session.summary.pinned;
        let mark = {
            let mark = match self.session_marks.get(&id) {
                Some(mark) if self.sidebar_uncached() => div()
                    .size(px(side))
                    .flex_shrink_0()
                    .child(mark.clone())
                    .into_any_element(),
                Some(mark) => mark
                    .clone()
                    .cached(StyleRefinement::default().size(px(side)).flex_shrink_0())
                    .into_any_element(),
                None => provider_icon(&session.summary.provider, side).into_any_element(),
            };
            div()
                .relative()
                .size(px(side))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .when(nested, |d| d.overflow_hidden())
                .child(
                    div()
                        .size_full()
                        .when(expandable, |d| {
                            d.group_hover("session-row", |s| s.opacity(0.))
                        })
                        .child(mark),
                )
                .when(expandable, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(0.)
                            .group_hover("session-row", |s| s.opacity(1.))
                            .child(icon("chevron-down", 14.).text_color(content(0.6))),
                    )
                })
        };
        let title = div()
            .debug_selector(move || format!("session-title-{id}"))
            .flex_1()
            .min_w_0()
            .h(px(20.))
            .when(nested, |d| {
                d.text_size(px(13.))
                    .text_color(content(if active { 1. } else { 0.55 }))
                    .when(!active, |d| {
                        d.group_hover("session-row", |s| s.text_color(content(0.8)))
                    })
            })
            .when(!nested && compact, |d| {
                d.text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(content(1.))
            })
            .when(!compact, |d| {
                d.text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(content(1.))
            })
            .child(crate::particle_text::particle_text(session.display_title()));
        let badges = div()
            .flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .children(work_item)
            .when(
                self.automation_state.session_automations.contains_key(&id),
                |row| row.child(icon("zap", 12.).text_color(content(0.35))),
            )
            // Marked on the right like a linked issue or PR, in its mode's colour.
            .when_some(mode, |d, (glyph, color, label)| {
                d.child(
                    div()
                        .id(("session-mode", id as usize))
                        .role(Role::Image)
                        .aria_label(label)
                        .size(px(16.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(glyph, 12.).text_color(color)),
                )
            });
        let suffix = self.session_suffix(id, &session, compact, cx);
        let body = if compact {
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(if nested { 6. } else { 8. }))
                .child(mark)
                .child(title)
                .when(has_badges, |d| d.child(badges))
                .child(suffix)
                .into_any_element()
        } else {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(pinned, |d| {
                            d.child(icon("pin", 12.).text_color(content(0.45)))
                        })
                        .child(title)
                        .child(suffix),
                )
                .child(
                    div()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_size(px(11.))
                                .text_color(content(0.45))
                                .child(icon(
                                    if branch.is_some() {
                                        "git-branch"
                                    } else {
                                        "folder"
                                    },
                                    12.,
                                ))
                                .child(
                                    div()
                                        .debug_selector(move || format!("session-workspace-{id}"))
                                        .min_w_0()
                                        .truncate()
                                        .child(workspace_label),
                                ),
                        )
                        .when(has_badges, |d| d.child(badges))
                        .child(
                            div()
                                .flex_shrink_0()
                                .min_w_0()
                                .max_w(gpui::relative(0.5))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(11.))
                                .text_color(content(0.5))
                                .child(
                                    div()
                                        .debug_selector(move || format!("session-model-{id}"))
                                        .min_w_0()
                                        .truncate()
                                        .child(model),
                                )
                                .child(provider_icon(&session.summary.provider, 14.)),
                        ),
                )
                .into_any_element()
        };
        div()
            .id(("sidebar-session", id as usize))
            .debug_selector(move || format!("sidebar-session-{id}"))
            .group("session-row")
            .role(Role::Button)
            .aria_label(session.display_title())
            .aria_description(format!(
                "{} conversation",
                Kind::from_id(&session.summary.provider).label()
            ))
            .cursor_pointer()
            // A nested row's `h-5` line and `px-1.5`, inside the card border.
            .h(px(if compact {
                if nested { 28. } else { 32. }
            } else if nested {
                56.
            } else {
                60.
            }))
            // Sidebar.tsx's `px-2` inside its 1px card border.
            .px(px(if nested { 7. } else { 9. }))
            .rounded_md()
            // The border is dashed for a saved draft. It overlays the row, so
            // the hover anchor still spans the whole card.
            .when(draft, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded_md()
                        .border_1()
                        .border_dashed()
                        .border_color(content(if active { 0.3 } else { 0.25 })),
                )
            })
            .flex()
            .items_center()
            .when(active, |d| d.bg(content(0.1)))
            .when(started_in_view && !active, |d| d.bg(content(0.05)))
            .hover(|s| s.bg(content(if active { 0.1 } else { 0.05 })))
            .when(
                self.sidebar_drop == Some(session_groups::ListDrop::Session(id)),
                |d| d.bg(content(0.14)),
            )
            .when(self.deleting.contains(&id), |d| d.opacity(0.5))
            .child(body)
            .child(anchor.probe())
            .relative()
            .on_hover(cx.listener(move |this, hovered, window, cx| {
                this.hover_session(id, anchor.clone(), *hovered, compact, window, cx);
            }))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    if std::mem::take(&mut this.skip_session_click) {
                        return;
                    }
                    this.select_sidebar_session(id, event.modifiers(), window, cx)
                }),
            )
            // Sidebar.tsx: a session card dragged onto a pane edge opens there.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    this.skip_session_click = false;
                    this.strips.drag = None;
                    this.pane_drag = Some(PaneDrag {
                        source: DragSource::Session(id),
                        start: event.position,
                        position: event.position,
                        active: false,
                        over: None,
                        group: None,
                    });
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let anchor = Anchor::Point(event.position);
                    this.context_selection = !this.selected_sessions.contains(&id);
                    if this.context_selection {
                        this.selected_sessions.clear();
                        this.selected_sessions.insert(id);
                    }
                    this.open_menu(MenuTarget::Session(id), anchor, window, cx);
                }),
            )
            .into_any()
    }

    fn session_archive_button(
        &self,
        id: i64,
        session: &session_loading::Metadata<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .id(("archive-session", id as usize))
            .debug_selector(move || format!("archive-session-{id}"))
            .role(Role::Button)
            .aria_label(format!(
                "{} {}",
                if session.summary.archived {
                    "Unarchive"
                } else {
                    "Archive"
                },
                session.display_title()
            ))
            .group("session-archive")
            .size(px(20.))
            .mr(px(-3.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .opacity(if self.archiving.contains(&id) {
                0.4
            } else {
                1.
            })
            .hover(|s| s.bg(content(0.1)))
            .child(
                icon("archive", 12.).group_hover("session-archive", |s| s.text_color(content(1.))),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_archive(id, cx);
            }))
            .into_any()
    }

    fn session_suffix(
        &self,
        id: i64,
        session: &session_loading::Metadata<'_>,
        compact: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let detailed = !compact;
        if self.session_hover == Some(id) {
            return self.session_archive_button(id, session, cx);
        }
        div()
            .flex_shrink_0()
            .text_size(px(11.))
            .line_height(px(16.))
            .font_weight(FontWeight::NORMAL)
            .text_color(content(0.4))
            .child(if session.needs_approval() {
                div()
                    .id(("session-approval", id as usize))
                    .role(Role::Image)
                    .aria_label("Needs approval")
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(0xfbbf24))
                    .child(icon("circle-alert", 14.))
                    .when(detailed, |d| d.child("Needs approval"))
                    .into_any()
            } else if detailed && session.responding() {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(content(0.5))
                    .children(self.session_marks.get(&id).cloned())
                    .child("Working…")
                    .into_any()
            } else if detailed && self.unseen_finished.contains(&id) {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(0x2dd4bf))
                    .child(icon("check-circle-2", 14.).text_color(rgb(0x2dd4bf)))
                    .child("Done")
                    .into_any()
            } else if session.has_saved_draft() {
                div()
                    .id(("session-draft", id as usize))
                    .role(Role::Image)
                    .aria_label("Draft")
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(icon("circle-dashed-hi", 14.).text_color(content(0.4)))
                    .when(detailed, |d| d.child("Draft"))
                    .into_any()
            } else if let Some(reminder) = self.reminders.iter().find(|r| r.session_id == id) {
                div()
                    .id(("session-reminder", id as usize))
                    .aria_label(local_reminder_label(reminder.due_at))
                    .text_color(rgb(0xf59e0b))
                    .child(session_groups::reminder_caption(reminder.due_at))
                    .into_any()
            } else {
                div()
                    .child(socode_core::time::relative(
                        session.summary.updated_at,
                        socode_core::time::now_ms(),
                    ))
                    .into_any()
            })
            .into_any()
    }

    /// The project's sessions as the sidebar lists them, top to bottom.
    fn sidebar_session_ids(&self, cx: &App) -> Vec<i64> {
        let start = self
            .workspace
            .session_filters
            .time
            .start(socode_core::time::now_ms());
        // No selected worktree means the whole project, as in the desktop
        // sidebar. Tab restoration still uses the stricter execution scope.
        let listable = |id: i64| {
            let s = self.session_metadata(id, cx);
            !self
                .monos
                .as_ref()
                .is_some_and(|m| m.read(cx).hidden_session(id))
                && s.summary.cwd == self.workspace.project
                && s.summary.has_messages
                && !self.orchestration_worker(id)
                && self.in_sidebar_worktree_scope(id, cx)
        };
        let shown: HashSet<_> = self
            .order
            .iter()
            .copied()
            .filter(|id| !self.sidebar_hidden_sessions.contains(id) && listable(*id))
            .collect();
        let mut ids: Vec<_> = self
            .order
            .iter()
            .copied()
            .filter(|id| {
                let s = self.session_metadata(*id, cx);
                listable(*id)
                    && (!self.sidebar_hidden_sessions.contains(id)
                        || self
                            .started_by
                            .get(id)
                            .is_some_and(|caller| shown.contains(caller)))
                    && self.filter_session(*id, start, cx)
                    && (self.query.is_empty()
                        || if self.workspace.classic_layout {
                            self.classic_session_matches_query(*id, cx)
                        } else {
                            format!("{} {}", s.summary.title, s.summary.provider)
                                .to_lowercase()
                                .contains(&self.query)
                        })
            })
            .collect();
        ids.sort_by_key(|id| {
            std::cmp::Reverse((self.session_metadata(*id, cx).summary.updated_at, *id))
        });
        ids
    }
    /// `Session: Previous/Next` opens the sidebar's neighbour of the active
    /// session; `in_tab` swaps it into the current tab instead.
    fn step_session(
        &mut self,
        step: isize,
        in_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu.is_some() {
            return;
        }
        let ids = self.sidebar_navigation_ids(cx);
        let current = self.workspace.active;
        let Some(next) = adjacent(&ids, current.as_ref(), step) else {
            return;
        };
        if Some(next) == current {
            return;
        }
        if in_tab
            && self.workspace.tab_of(next).is_none()
            && let Some(active) = current
        {
            let previous_tab = self.workspace.tab_of(active);
            self.workspace.swap_session(active, next);
            if let Some((from, to)) = previous_tab.zip(self.workspace.tab_of(next)) {
                self.replace_title_tab_key(from, to);
            }
        }
        self.open(next, window, cx);
    }
    /// `Project: Move Back/Forward` moves the current project one place.
    fn move_current_project(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            return;
        }
        let path = self.workspace.project.clone();
        if self.workspace.step_project_order(&path, step) {
            self.project_order_changed(&path, cx);
        }
    }
    /// Saves a new project order and keeps the moved project in view.
    fn project_order_changed(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(ix) = self.workspace.projects.iter().position(|p| p == path) {
            if ix < self.spaces_start {
                self.spaces_start = ix;
            } else if ix >= self.spaces_start + 5 {
                self.spaces_start = ix - 4;
            }
        }
        self.persist(cx);
        self.invalidate_chrome(cx);
        self.projects_frame.update(cx, |_, cx| cx.notify());
        cx.notify();
    }
    /// `Project: Previous/Next` along the project rail.
    fn step_project(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            return;
        }
        let projects = self.workspace.visible_project_order();
        if let Some(next) = adjacent(&projects, Some(&self.workspace.project), step)
            && next != self.workspace.project
        {
            self.select_project(next, window, cx);
        }
    }
    /// The pinned tabs of `id`'s group.
    fn group_pinned(&self, id: i64) -> Vec<i64> {
        (self.workspace.group_of(id))
            .map(|ix| self.workspace.groups[ix].pinned.clone())
            .unwrap_or_default()
    }
    fn close_other_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // In a group: its other tabs but the pinned ones.
        if let Some(tabs) = self.focused_group_tabs(cx)
            && let Some(active) = self.workspace.active
        {
            let pinned = self.group_pinned(active);
            let closing = (tabs.into_iter())
                .filter(|id| *id != active && !pinned.contains(id))
                .collect();
            self.close_group_tabs(closing, window, cx);
            return;
        }
        let Some(active) = self.active_title_tab(cx) else {
            return;
        };
        // Pins survive the bulk closes, as in the tab menu.
        let tabs = self
            .strip_tabs(cx)
            .into_iter()
            .filter(|tab| *tab != active)
            .collect::<Vec<_>>();
        self.request_close_title_tabs(tabs, Some(active), window, cx);
    }
    fn activate_tab(&mut self, slot: isize, window: &mut Window, cx: &mut Context<Self>) {
        // ⌘1…⌘8 pick a tab of the focused group, ⌘9 its last.
        if let Some(tabs) = self.focused_group_tabs(cx) {
            let index = if slot < 0 {
                tabs.len() - 1
            } else {
                slot as usize
            };
            if let Some(id) = tabs.get(index).copied() {
                self.open(id, window, cx);
            }
            return;
        }
        let tabs = self.visible_tabs(cx);
        let index = if slot < 0 {
            tabs.len().saturating_sub(1)
        } else {
            slot as usize
        };
        if let Some(tab) = tabs.get(index) {
            self.open_title_tab(tab, window, cx);
        }
    }
    fn sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(settings) = self
            .settings
            .clone()
            .filter(|_| self.settings_fill_window())
        {
            return self.settings_nav(&settings, cx);
        }
        if self.workspace.classic_layout {
            return self.classic_sidebar(cx);
        }
        self.refresh_sidebar_structure(cx);
        let live_agents = self.live_agents_preview(cx);
        div()
            .id("monocode-sidebar")
            .debug_selector(|| "sidebar-content".into())
            .track_focus(&self.sidebar_focus)
            .key_context("SessionSidebar")
            .on_action(
                cx.listener(|this, _: &session_groups::RenameSidebarItem, window, cx| {
                    this.rename_sidebar_item(window, cx)
                }),
            )
            .on_action(cx.listener(
                |this, _: &session_groups::DeleteSidebarSelection, window, cx| {
                    this.delete_sidebar_selection(window, cx)
                },
            ))
            .w(px(self.workspace.sidebar_width))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().child(
                    div()
                        .relative()
                        .size_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(39.))
                                .flex_shrink_0()
                                .px_3()
                                .pb_px()
                                .relative()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div().flex_1().min_w_0().flex().items_center().child(
                                        div()
                                            .id("workspace-project")
                                            .debug_selector(|| "sidebar-project-button".into())
                                            .relative()
                                            .role(Role::Button)
                                            .aria_label(format!(
                                                "Switch project, {}",
                                                self.project_label(&self.workspace.project)
                                            ))
                                            .aria_description(self.workspace.project.clone())
                                            .aria_expanded(self.menu_open(&MenuTarget::Header))
                                            .cursor_pointer()
                                            .h(px(28.))
                                            // The whole picker shares Search's left edge.
                                            .px_1p5()
                                            .ml(px(-4.))
                                            .rounded_md()
                                            .max_w_full()
                                            .hover(|s| s.bg(content(0.08)))
                                            .when(self.menu_open(&MenuTarget::Header), |d| {
                                                d.bg(content(0.08))
                                            })
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(crate::project_settings::header_project_icon(
                                                &self.appearance(&self.workspace.project),
                                                &self.workspace.project,
                                            ))
                                            .child(
                                                div().min_w_0().truncate().child(
                                                    self.project_label(&self.workspace.project),
                                                ),
                                            )
                                            .when_some(
                                                self.worktree_focus.get(&self.workspace.project),
                                                |d, focus| {
                                                    d.child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .font_weight(FontWeight::NORMAL)
                                                            .text_color(content(0.45))
                                                            .child(
                                                                focus
                                                                    .branch
                                                                    .clone()
                                                                    .unwrap_or_else(|| {
                                                                        "detached".into()
                                                                    }),
                                                            ),
                                                    )
                                                },
                                            )
                                            .child(icon("chevron-down", 14.))
                                            .child(self.project_anchor.probe())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if this.menu_open(&MenuTarget::Header) {
                                                    this.close_menu(cx);
                                                } else {
                                                    let anchor =
                                                        Anchor::Slot(this.project_anchor.clone());
                                                    this.open_menu(
                                                        MenuTarget::Header,
                                                        anchor,
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            })),
                                    ),
                                )
                                .when(self.workspace.preferences.sidebar_search, |d| {
                                    d.child(
                                        icon_button("sidebar-search", "Search", "search")
                                            .debug_selector(|| "sidebar-search-button".into())
                                            .when(self.everywhere.is_some(), |d| d.bg(content(0.1)))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if this.everywhere.is_some() {
                                                    this.close_everywhere(window, cx)
                                                } else {
                                                    this.focus_search(window, cx)
                                                }
                                            })),
                                    )
                                })
                                .child(
                                    icon_button(
                                        "sidebar-options",
                                        "Sidebar options",
                                        "more-horizontal",
                                    )
                                    .debug_selector(|| "sidebar-options".into())
                                    .aria_expanded(self.menu_open(&MenuTarget::SidebarOptions))
                                    .relative()
                                    .child(self.sidebar_options_anchor.probe())
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            if this.menu_open(&MenuTarget::SidebarOptions) {
                                                this.close_menu(cx);
                                            } else {
                                                this.open_menu(
                                                    MenuTarget::SidebarOptions,
                                                    Anchor::Slot(
                                                        this.sidebar_options_anchor.clone(),
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        },
                                    )),
                                ),
                        )
                        .child(self.virtual_sidebar(cx))
                        .children(live_agents),
                ),
            )
            .when(!self.workspace.classic_layout, |d| {
                // The mode bar (docs/native/modes.md), above the spaces.
                d.child(
                    div()
                        .flex_shrink_0()
                        .pl(px(6.))
                        .pr_2()
                        .pb_1()
                        .child(self.mode_bar(false, cx)),
                )
                .child(self.project_spaces(cx))
            })
            .when_some(self.session_preview.as_ref(), |d, preview| {
                let id = preview.id;
                d.child(
                    popover("session-preview", Anchor::Slot(preview.anchor.clone()))
                        .side(Side::Right)
                        .gap(8.)
                        .width(260.)
                        .max_height(440.)
                        .track(preview.surface.clone())
                        .child(
                            div()
                                .id("session-preview-content")
                                .role(Role::Tooltip)
                                .max_h(px(438.))
                                .overflow_y_scroll()
                                .on_hover(cx.listener(move |this, hovered, window, cx| {
                                    if this
                                        .session_preview
                                        .as_ref()
                                        .is_none_or(|preview| preview.id != id)
                                    {
                                        return;
                                    }
                                    if *hovered {
                                        this.preview_close = None;
                                    } else {
                                        this.schedule_preview_close(window, cx);
                                    }
                                }))
                                .child(self.sessions.get(&preview.id).map_or_else(
                                    || {
                                        session_preview::render(
                                            self.session_metadata(preview.id, cx).summary,
                                            preview.data.as_ref(),
                                            self.unseen_finished.contains(&preview.id),
                                        )
                                    },
                                    |view| {
                                        view.read(cx)
                                            .preview(self.unseen_finished.contains(&preview.id))
                                    },
                                )),
                        ),
                )
            })
            .into_any()
    }

    fn project_spaces(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // Sidebar.tsx's ProjectSpacesBar: five equal spaces, paged by chevrons.
        let shown = self.workspace.projects.len().min(5);
        let last = self.workspace.projects.len().saturating_sub(shown);
        self.spaces_start = self.spaces_start.min(last);
        let first = self.spaces_start;
        let projects: Vec<_> = self
            .space_reorder
            .order(&self.workspace.projects)
            .into_iter()
            .enumerate()
            .skip(first)
            .take(shown)
            .collect();
        if self
            .hovered_space
            .as_ref()
            .is_some_and(|hovered| !projects.iter().any(|(_, path)| path == hovered))
        {
            self.hovered_space = None;
        }
        let prefs = &self.workspace.preferences;
        let shortcuts = ["Project: Previous", "Project: Next"]
            .into_iter()
            .filter_map(|command| crate::settings::command_shortcut(prefs, command))
            .collect::<Vec<_>>()
            .join(" / ");
        // A short slide in from the side the new spaces come from.
        let (nudge_x, nudge_opacity) = match self.spaces_nudge {
            Some((direction, start)) => {
                let t = start.elapsed().as_secs_f32() / 0.2;
                if t >= 1. {
                    self.spaces_nudge = None;
                    (0., 1.)
                } else {
                    let eased = crate::reveal::bezier(t, 0.32, 0.72, 0., 1.);
                    (direction * 12. * (1. - eased), 0.4 + 0.6 * eased)
                }
            }
            None => (0., 1.),
        };
        let tooltip = self.hovered_space.clone().map(|path| {
            popover(
                "project-space-tooltip",
                Anchor::Slot(self.space_anchor.clone()),
            )
            .side(Side::Top)
            .align(Align::Center)
            .gap(8.)
            .padding(8.)
            .without_animation()
            .allow_outside_press()
            .child(
                div()
                    .id("project-space-tip")
                    .role(Role::Tooltip)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .whitespace_nowrap()
                    .text_size(px(12.))
                    .line_height(px(15.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(content(1.))
                            .child(self.project_label(&path)),
                    )
                    .when(self.project_asleep(&path), |d| {
                        d.child(div().text_color(content(0.55)).child("Asleep"))
                    })
                    .when(!shortcuts.is_empty(), |d| {
                        d.child(div().text_color(content(0.55)).child(shortcuts.clone()))
                    }),
            )
        });
        div()
            .h(px(30.))
            .flex_shrink_0()
            .px_2()
            .pb_0p5()
            .flex()
            .items_center()
            .gap_1()
            .child(
                icon_button("previous-projects", "Previous projects", "chevron-left")
                    .size(px(20.))
                    .opacity(if first == 0 { 0.3 } else { 1. })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.spaces_start > 0 {
                            this.spaces_start -= 1;
                            this.nudge_spaces(-1., cx);
                        }
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .left(px(nudge_x))
                    .opacity(nudge_opacity)
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.space_reorder.strip.probe())
                    .children(projects.into_iter().map(|(ix, path)| {
                        let active = path == self.workspace.project;
                        let hovered = self.hovered_space.as_ref() == Some(&path);
                        let dragging = self.space_reorder.dragging(&path);
                        let offset = self.space_reorder.offset(&path, ix, first);
                        div()
                            .id(("project-space", ix))
                            .debug_selector(move || format!("project-space-{ix}"))
                            .group("project-space")
                            .role(Role::Tab)
                            .aria_label(format!("Project {}", self.project_label(&path)))
                            .aria_description(path.clone())
                            .aria_selected(active)
                            .cursor_pointer()
                            .flex_1()
                            .min_w_0()
                            .h(px(20.))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .relative()
                            .left(px(offset))
                            .opacity(if active || dragging { 1. } else { 0.45 })
                            .when(active || dragging, |d| d.bg(content(0.1)))
                            .when(dragging, |d| d.cursor(CursorStyle::ClosedHand))
                            .hover(|s| s.opacity(1.).bg(content(if active { 0.1 } else { 0.05 })))
                            .child(self.with_sleep_badge(&path, self.project_mark(&path, 12.), 12.))
                            .when(hovered, |d| d.child(self.space_anchor.probe()))
                            .on_hover({
                                let path = path.clone();
                                cx.listener(move |this, hovered: &bool, _, cx| {
                                    if *hovered {
                                        this.hovered_space = Some(path.clone());
                                    } else if this.hovered_space.as_ref() == Some(&path) {
                                        this.hovered_space = None;
                                    } else {
                                        return;
                                    }
                                    this.invalidate_chrome(cx);
                                })
                            })
                            .on_mouse_down(MouseButton::Left, {
                                let path = path.clone();
                                cx.listener(move |this, event: &MouseDownEvent, _, _| {
                                    this.start_space_drag(&path, event);
                                })
                            })
                            .on_mouse_down(MouseButton::Right, {
                                let path = path.clone();
                                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                    let anchor = Anchor::Point(event.position);
                                    // Spaces have no pins or groups to offer.
                                    let target = MenuTarget::Project {
                                        path: path.clone(),
                                        rail: false,
                                    };
                                    this.open_menu(target, anchor, window, cx);
                                })
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.space_reorder.take_click() {
                                    return;
                                }
                                // The tip steps aside once a space is clicked.
                                this.hovered_space = None;
                                this.select_project(path.clone(), window, cx)
                            }))
                    })),
            )
            .child(
                icon_button("more-projects", "More projects", "chevron-right")
                    .size(px(20.))
                    .opacity(if first >= last { 0.3 } else { 1. })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.spaces_start < last {
                            this.spaces_start += 1;
                            this.nudge_spaces(1., cx);
                        }
                    })),
            )
            .children(tooltip)
            .into_any()
    }

    fn nudge_spaces(&mut self, direction: f32, cx: &mut Context<Self>) {
        if !cx.reduce_motion() {
            self.spaces_nudge = Some((direction, std::time::Instant::now()));
        }
        self.invalidate_chrome(cx);
    }

    /// A pane's mark: its provider, spinning while it works and checked when
    /// it finished unseen, or the file's icon.
    fn pane_mark(&self, mark: &PaneMark, active: bool) -> AnyElement {
        let ink = content(if active { 1. } else { 0.5 });
        let mark = match mark {
            PaneMark::Session(provider, lit) => match lit.and_then(|id| self.tab_marks.get(&id)) {
                Some(mark) => mark
                    .clone()
                    .cached(StyleRefinement::default().size(px(14.)))
                    .into_any_element(),
                None => provider_icon(provider, 14.)
                    .opacity(if active { 1. } else { 0.55 })
                    .into_any_element(),
            },
            PaneMark::File(Some(name)) => {
                crate::file_icons::file_type_icon(name, false, false, 14.)
            }
            PaneMark::File(None) => icon("git-compare", 14.).text_color(ink).into_any_element(),
            PaneMark::Terminal => icon("terminal", 14.).text_color(ink).into_any_element(),
            PaneMark::Browser => icon("globe", 14.).text_color(ink).into_any_element(),
            PaneMark::View(glyph) => icon(glyph, 14.).text_color(ink).into_any_element(),
            PaneMark::Mono(mascot, color) => div()
                .opacity(if active { 1. } else { 0.55 })
                .child(crate::monos::avatar::avatar(
                    mascot, *color, "idle", 14., true,
                ))
                .into_any_element(),
        };
        div()
            .size(px(14.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(mark)
            .into_any_element()
    }
    /// A pane's tile: a session on its provider's colour with a white mark,
    /// or, while it works or waits to be seen, its live mark on a neutral
    /// tile; files and Monos neutral.
    fn pane_tile(&self, mark: &PaneMark, live: bool) -> (Face, AnyElement) {
        match mark {
            PaneMark::Session(provider, lit) => {
                match lit.filter(|_| live).and_then(|id| self.tab_marks.get(&id)) {
                    Some(view) => (
                        Face::Neutral,
                        view.clone()
                            .cached(StyleRefinement::default().size(px(14.)))
                            .into_any_element(),
                    ),
                    None => (Face::provider(provider), provider_glyph(provider, 14.)),
                }
            }
            PaneMark::File(Some(name)) => (
                Face::Neutral,
                crate::file_icons::file_type_glyph(name, 14., crate::tab_tile::tile_ink()),
            ),
            PaneMark::File(None) => (
                Face::Neutral,
                icon("git-compare", 14.)
                    .text_color(crate::tab_tile::tile_ink())
                    .into_any_element(),
            ),
            PaneMark::Terminal => (
                Face::Neutral,
                icon("terminal", 14.)
                    .text_color(crate::tab_tile::tile_ink())
                    .into_any_element(),
            ),
            PaneMark::Browser => (
                Face::Neutral,
                icon("globe", 14.)
                    .text_color(crate::tab_tile::tile_ink())
                    .into_any_element(),
            ),
            PaneMark::View(glyph) => (
                Face::Neutral,
                icon(glyph, 14.)
                    .text_color(crate::tab_tile::tile_ink())
                    .into_any_element(),
            ),
            // A Mono keeps its mascot's own colours.
            mark => (Face::Neutral, self.pane_mark(mark, true)),
        }
    }
    /// The dragged tab's mark and title, following the pointer.
    fn drag_ghost(&self, cx: &App) -> Option<AnyElement> {
        let drag = self.pane_drag.as_ref().filter(|d| d.active)?;
        if let Some(title) = self.dragged_terminal_title(drag.source, cx) {
            return Some(terminal_drag_ghost(drag.position, title));
        }
        let face = self.tab_face(drag.source.session(), cx)?;
        let (tile, mark) = self.pane_tile(&face.mark, false);
        Some(
            div()
                .absolute()
                .left(drag.position.x + px(14.))
                .top(drag.position.y + px(10.))
                .max_w(px(240.))
                .h(px(32.))
                .pl(px(4.))
                .pr_2()
                .flex()
                .items_center()
                .gap(px(TAB_TILE_GAP))
                .rounded_md()
                .border_1()
                .border_color(content(0.1))
                .bg(pane_fill())
                .shadow_md()
                .text_size(px(TITLE_TAB_TEXT_SIZE))
                .text_color(content(1.))
                .child(crate::browser::cover_element())
                .child(crate::tab_tile::mark_tile(&TAB_TILE, tile, mark))
                .child(div().min_w_0().truncate().child(face.title))
                .into_any_element(),
        )
    }
    /// Any open tab can be closed. A lone blank chat used to stay, since
    /// closing it only brought another; now the empty workspace shows instead.
    fn tab_can_close(&self, id: i64, _: &App) -> bool {
        self.workspace.tab_of(id).is_some()
    }
}
/// Highlight only the existing hairline; its parent keeps the wider, transparent
/// grab area centered on that line. The wash brightens the underlying border.
fn resize_border(vertical: bool, dragging: bool) -> gpui::Div {
    div()
        .absolute()
        .bg(content(0.12))
        .opacity(if dragging { 1. } else { 0. })
        .group_hover("resize-handle", |s| s.opacity(1.))
        .map(|d| {
            if vertical {
                d.top_0()
                    .h_full()
                    .left(gpui::relative(0.5))
                    .ml(px(-0.5))
                    .w(px(1.))
            } else {
                d.left_0()
                    .w_full()
                    .top(gpui::relative(0.5))
                    .mt(px(-0.5))
                    .h(px(1.))
            }
        })
}

/// paneEnterFrom/collapsedRect: a pane on an outer edge slides in from it;
/// one in the middle opens from its centre line.
fn enter_from(leaf: &LayoutLeaf) -> (Edge, Rect) {
    let r = leaf.rect;
    let edge = 0.001;
    if leaf.axis == SplitDir::Right {
        if r.x + r.w >= 1. - edge {
            return (
                Edge::Right,
                Rect {
                    x: r.x + r.w,
                    w: 0.,
                    ..r
                },
            );
        }
        if r.x <= edge {
            return (Edge::Left, Rect { w: 0., ..r });
        }
        (
            Edge::Right,
            Rect {
                x: r.x + r.w / 2.,
                w: 0.,
                ..r
            },
        )
    } else {
        if r.y + r.h >= 1. - edge {
            return (
                Edge::Bottom,
                Rect {
                    y: r.y + r.h,
                    h: 0.,
                    ..r
                },
            );
        }
        if r.y <= edge {
            return (Edge::Top, Rect { h: 0., ..r });
        }
        (
            Edge::Bottom,
            Rect {
                y: r.y + r.h / 2.,
                h: 0.,
                ..r
            },
        )
    }
}
impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Browser mode's menus and Command Bar draw in a child window.
        self.sync_browse_overlay(window, cx);
        self.sync_folder_instructions(cx);
        self.keep_visible_idle_agents(cx);
        self.sync_git_guard(cx);
        // The group strips become the title bar when nothing else needs it.
        self.reset_strips_drawn();
        self.strips_titlebar = self.strips_are_titlebar(cx);
        if !cx.has_active_drag() {
            self.strips.file_drop = None;
        }
        self.sync_ui_scale(window, cx);
        crate::code_shell::frame(self, window, cx);
        self.sync_my_sprint(window, cx);
        self.sync_sprint_mode(window, cx);
        if !self.pending_database_sends.is_empty() {
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                this.update(cx, |this, cx| {
                    this.flush_database_sends(window, cx);
                    // A statement a file ran: show the console with its result.
                    if let Some(view) = this.database.clone()
                        && view.read(cx).has_run_to_show()
                    {
                        this.open_database(window, cx);
                        view.update(cx, |view, cx| view.show_run(cx));
                    }
                });
            });
        }
        if !self.exited_terminals.is_empty() {
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                this.update(cx, |this, cx| this.close_exited_terminals(window, cx));
            });
        }
        // A link clicked in this window's views (a terminal, a reply) that
        // opens in SOCode's browser.
        if browser_links::pending(cx) {
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                for (url, opens) in browser_links::take_for(window.window_handle(), cx) {
                    this.update(cx, |this, cx| this.open_routed_link(url, opens, window, cx));
                }
            });
        }
        if self.mono_panes_unsettled(cx) {
            let this = cx.entity();
            window.defer(cx, move |window, cx| {
                this.update(cx, |this, cx| this.settle_mono_panes(window, cx));
            });
        }
        // A file in a tab of its own has its chat in another tab: go there.
        if let Some(path) = self.pending_explorer_reveal.take() {
            self.show_in_explorer(&path, window, cx);
        }
        if let Some((cwd, path, request)) = self.pending_file_history.take() {
            self.open_file_history(cwd, path, request, window, cx);
        }
        // The Copilot's chat shows in its panel, not as a tab.
        let copilot = self.browse_copilot_shown();
        if copilot.is_some() && self.pending_composer_focus == copilot {
            self.pending_composer_focus = None;
            self.reveal_browse_copilot(cx);
        }
        if let Some(id) = self.pending_chat_reveal.take()
            && copilot != Some(id)
            && self.sessions.contains_key(&id)
            && !(self.workspace.active_tab())
                .is_some_and(|tab| self.workspace.layout(tab).leaf_ids().contains(&id))
        {
            self.open(id, window, cx);
        }
        if !self.settings_dialog_open()
            && let Some(id) = self.pending_composer_focus.take()
            && self
                .workspace
                .active
                .map(|pane| self.workspace.session_for_pane(pane))
                == Some(id)
            && let Some(view) = self.sessions.get(&id)
        {
            self.review_focused = false;
            window.focus(&view.read(cx).input.focus_handle(cx), cx);
        }
        if !std::mem::replace(&mut self.window_services_started, true) {
            // Before an agent's browser_history or any page asks for it.
            crate::browser::history::init(self.browser_history_dir(), cx);
            crate::browser::passwords::init(self.browser_passwords_dir(), cx);
            crate::browser::extensions::init(self.browser_data_dir(), cx);
            self.start_database_footer(window, cx);
            #[cfg(feature = "selftest")]
            self.start_code_selftest(window, cx);
            #[cfg(feature = "selftest")]
            self.start_emulator_selftest(window, cx);
            // For measuring the browser: a page at this address on launch,
            // with its docked DevTools if `SOCODE_BROWSER_OPEN_DEVTOOLS=1`.
            if let Some(url) = std::env::var("SOCODE_BROWSER_OPEN")
                .ok()
                .filter(|url| !url.is_empty())
            {
                let this = cx.entity();
                window.defer(cx, move |window, cx| {
                    this.update(cx, |this, cx| {
                        this.new_browser_pane(Some(url), window, cx);
                        if std::env::var("SOCODE_BROWSER_OPEN_DEVTOOLS").as_deref() == Ok("1") {
                            this.open_dev_tools_when_ready(cx);
                        }
                    });
                });
            }
            // For testing the agent layer from outside (development only).
            self.start_browser_agent_dev_hook(cx);
            self.start_browser_grab_dev_hook(window, cx);
            self.start_modes_dev_hook(window, cx);
            // Tab icons arriving repaint Browser mode's sidebar.
            let favicons = crate::favicons::store(cx);
            self.observations
                .push(cx.observe(&favicons, |this, _, cx| this.notify_mode_chrome(cx)));
            self.start_browser_lifecycle(cx);
            // Browser mode's model may hold tabs without panes (a sidebar
            // saved before it, or panes the restore dropped).
            self.browse_reconcile(cx);
        }
        if let Some(m) = &self.monos {
            m.read(cx).hide_html(cx);
            m.update(cx, |m, cx| m.bind_window(window, cx));
        }
        self.render_passes += 1;
        if self.connect_sessions.asked() {
            // A prompt opens after this frame, not inside it.
            cx.defer_in(window, |this, window, cx| {
                this.confirm_connect_sessions(window, cx)
            });
        }
        if let Some((id, tab)) = self.pending_review.take()
            && self.workspace.tab_of(id).is_some()
        {
            self.focus_pane(id, window, cx);
            self.open_review(tab, window, cx);
        }
        self.run_worktree_deletes_after_turns(window, cx);
        for (project, path, delete) in std::mem::take(&mut self.worktree_ui.pending_merges) {
            self.merge_worktree(
                worktree_merge::MergeRequest {
                    project,
                    path,
                    delete,
                    force: false,
                    done: None,
                    caller: None,
                },
                window,
                cx,
            );
        }
        // Native fullscreen transitions resize the window, which redraws it.
        self.fullscreen = window.is_fullscreen();
        self.window_controls = corner_controls_width(window);
        // The corner's tools share the panel's header with client-drawn
        // window controls, so the panel keeps room for both. A Mono's icon
        // tabs need 252px (`corner_room`).
        let tools = if self.window_controls > 0. && self.mono_active(cx) {
            252.
        } else {
            crate::right_panel::WIDTH_MIN
        };
        self.right_panel_min = tools + self.window_controls;
        #[cfg(target_os = "linux")]
        {
            let client = matches!(
                window.window_decorations(),
                gpui::Decorations::Client { .. }
            );
            if self.client_decorations != client {
                self.client_decorations = client;
                self.invalidate_chrome(cx);
            }
        }
        if cx.reduce_motion() && (self.sidebar_slide.is_some() || self.right_slide.is_some()) {
            self.sidebar_slide = None;
            self.right_slide = None;
            self.sync_right_panel(cx);
        }
        let p = &self.workspace.preferences;
        let system_light = matches!(
            cx.window_appearance(),
            gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
        );
        crate::plugin_workers::set_context(&self.workspace.project, cx);
        crate::plugin_workers::set_scheme(!crate::theme::is_light(), cx);
        let project = &self.workspace.project;
        let animate = !cx.reduce_motion()
            && self
                .theme_project
                .as_ref()
                .is_some_and(|previous| previous != project);
        let project_theme = self
            .workspace
            .project_appearance
            .get(project)
            .and_then(|a| a.theme.as_ref());
        // Repainting bypasses cached views, so every surface follows the blend.
        if configure_project(p, project_theme, system_light, animate) {
            cx.refresh_windows();
        }
        if tweening() {
            window.request_animation_frame();
        }
        if self.theme_project.as_ref() != Some(project) {
            self.theme_project = Some(project.clone());
        }
        let glass = window_glass(p, system_light);
        if self.window_glass != Some(glass) {
            self.window_glass = Some(glass);
            window.set_background_appearance(crate::theme::window_backdrop(glass));
        }
        self.sync_settings(cx);
        self.sync_archive(cx);
        self.sidebar_fraction = match &self.sidebar_slide {
            Some(slide) => {
                let (fraction, done) = slide.at(std::time::Instant::now());
                if done {
                    self.sidebar_slide = None;
                } else {
                    window.request_animation_frame();
                }
                fraction
            }
            None => {
                let visible = if self.settings_fill_window() {
                    self.settings_nav_visible
                } else {
                    self.workspace.sidebar_visible
                };
                if visible { 1. } else { 0. }
            }
        };
        // The classic layout's settings nav is the project rail, which stays.
        if self.settings_fill_window() && self.workspace.classic_layout {
            self.sidebar_fraction = 1.;
        }
        let sidebar_width = self.workspace.sidebar_width * self.sidebar_fraction;
        if !self.window_observed {
            self.window_observed = true;
            self.shortcuts = Some(shortcuts::install(cx.weak_entity(), window, cx));
            self.observations
                .push(cx.on_focus_lost(window, |this, window, cx| {
                    // Cached editors and previews can outlive their rendered pane.
                    // Recover as soon as its focus node leaves the tree, including
                    // close paths without a Window in their original event.
                    let target = window
                        .focus_lost_restore_target(cx)
                        .filter(|target| !this.settings_dialog_open() || *target != this.focus)
                        .or_else(|| this.settings_dialog_focus(cx))
                        .unwrap_or_else(|| this.focus.clone());
                    window.focus(&target, cx);
                }));
            self.window_active = window.is_window_active();
            self.observations
                .push(cx.observe_window_activation(window, |this, window, cx| {
                    this.window_activation_changed(window.is_window_active(), cx);
                }));
            self.start_native_notifications(cx);
            let shell = cx.entity().downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.save_window_state(window, cx);
                        #[cfg(all(target_os = "macos", not(test)))]
                        if shell.workspace.preferences.close_to_tray
                            && shell.workspace.preferences.mono_menu_bar_icon
                            && shell
                                .monos
                                .as_ref()
                                .is_some_and(|m| !m.read(cx).roster.monos.is_empty())
                            && !shell.unsaved_files(cx)
                        {
                            crate::traffic_lights::hide(window);
                            return false;
                        }
                        if shell.unsaved_files(cx) {
                            shell.request_quit(window, cx);
                            false
                        } else {
                            true
                        }
                    })
                    .unwrap_or(true)
            });
            self.observations
                .push(cx.observe_window_activation(window, |this, window, cx| {
                    if !window.is_window_active() {
                        this.close_preview(cx);
                    } else {
                        this.resume_git(cx);
                        if let Some(center) = crate::accounts::get(cx) {
                            center.update(cx, |center, cx| center.app_reactivated(cx));
                        }
                    }
                }));
            self.observations
                .push(cx.observe_window_bounds(window, |this, window, cx| {
                    this.save_window_state(window, cx);
                    this.close_preview(cx);
                }));
        }
        self.viewport_width = window.viewport_size().width.as_f32();
        self.viewport_height = window.viewport_size().height.as_f32();
        self.refit_sidebar_to_room(window, cx);
        self.ensure_right_panel(window, cx);
        let full = self.right_panel_width();
        let right_width = match &self.right_slide {
            Some(slide) => {
                let (width, done) = slide.at(std::time::Instant::now());
                if done {
                    self.right_slide = None;
                    self.sync_right_panel(cx);
                    if self.workspace.right_panel_open
                        && !self.mono_active(cx)
                        && let Some(panel) = self.right_panel.clone()
                    {
                        panel.update(cx, |p, cx| p.finish_opening(window, cx));
                    }
                } else {
                    window.request_animation_frame();
                }
                width
            }
            None => full,
        };
        let right_shown = self.right_panel_shown(cx);
        self.right_drawn = if right_shown { right_width } else { 0. };
        let poll_git = self.window_active && !self.mono_active(cx);
        self.git.update(cx, |git, cx| {
            git.set_polling(poll_git && git.available(), cx)
        });
        if let Some(panel) = &self.right_panel {
            // The bar's tools leave the panel's top no tabs to make room for.
            let classic = self.workspace.boxy_layout() && !self.tool_bar_shown(cx);
            let tab_width = self.project_tabs_width(cx);
            panel.update(cx, |p, cx| {
                p.set_top_inset(if classic { TITLE_BAR_HEIGHT } else { 0. }, cx);
                p.set_tab_width(tab_width, cx);
                p.set_show_excluded(self.workspace.preferences.show_excluded_files, cx);
            });
        }
        if let Some(search) = &self.app_search {
            let original = self.workspace.classic_layout.then(|| {
                if self.workspace.project_rail_open {
                    12.
                } else {
                    self.strip_lead(cx) + 6.
                }
            });
            search
                .view
                .update(cx, |search, cx| search.set_original_header(original, cx));
        }
        if let Some(monos) = &self.monos {
            monos.update(cx, |monos, cx| {
                monos.set_original_chrome(self.workspace.classic_layout, cx)
            });
            let details = monos.read(cx).details.clone();
            // The title-bar corner's overview tabs sit over the panel's top,
            // in Classic too, so every Mono page starts below them.
            let inset = if self.workspace.boxy_layout() {
                TITLE_BAR_HEIGHT
            } else {
                0.
            };
            details.update(cx, |view, cx| {
                view.set_top_inset(inset, cx);
            });
        }
        self.sync_notices(window, cx);
        self.sync_tab_switcher(cx);
        // The rail sliding between modes, or held by a swipe.
        if self.settle_mode_motion(window, cx) {
            window.request_animation_frame();
            self.sidebar_frame.update(cx, |_, cx| cx.notify());
            self.projects_frame.update(cx, |_, cx| cx.notify());
        }
        let browser_mode = self.browser_mode();
        crate::modal::hide_native_views(window, self.settings_dialog_open());
        div()
            .id("monocode-workspace")
            .relative()
            .role(Role::Application)
            .aria_label("SOCode")
            .key_context(if browser_mode {
                "Workspace BrowserMode"
            } else {
                "Workspace"
            })
            .track_focus(&self.focus)
            .map(|root| self.browse_actions(root, cx))
            .map(|root| self.browse_split_actions(root, cx))
            .map(|root| self.browse_peek_actions(root, cx))
            .capture_key_up(cx.listener(|this, _, _, _| this.archive_shortcut_held = false))
            // ⇧⇧ opens Search Everywhere; any key or click between the taps
            // means Shift was used for something else.
            .on_modifiers_changed(cx.listener(
                |this, event: &gpui::ModifiersChangedEvent, window, cx| {
                    this.shift_changed(&event.modifiers, window, cx);
                    this.tab_switcher_modifiers(&event.modifiers, window, cx)
                },
            ))
            .capture_key_down(cx.listener(Self::tab_switcher_key))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                this.shift_taps.reset();
                // Escape drops a tree drag wherever the focus is.
                if event.keystroke.key == "escape"
                    && this.tree_drag.as_ref().is_some_and(|d| d.active)
                {
                    this.cancel_tree_drag(cx);
                    cx.stop_propagation();
                }
            }))
            .capture_any_mouse_down(
                cx.listener(|this, _: &MouseDownEvent, _, _| this.shift_taps.reset()),
            )
            .on_action(cx.listener(|this, _: &ArchiveSession, window, cx| {
                this.archive_active_session(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowArchive, window, cx| {
                this.open_archive(None, None, window, cx)
            }))
            .on_action(
                cx.listener(|this, open: &crate::image_lightbox::Open, window, cx| {
                    let view = cx.new(|cx| {
                        crate::image_lightbox::ImageLightbox::new(open.clone(), window, cx)
                    });
                    let closed =
                        cx.subscribe(&view, |this, _, _: &crate::image_lightbox::Closed, cx| {
                            this.image_lightbox = None;
                            cx.notify();
                        });
                    // Annotate's notes go to the chat the image was opened from.
                    let owner = this.terminal_owner();
                    let annotated = cx.subscribe(
                        &view,
                        move |this, _, notes: &crate::image_lightbox::Annotated, cx| {
                            this.send_image_notes(owner, notes, cx)
                        },
                    );
                    this.image_lightbox = Some((view, [closed, annotated]));
                    cx.notify();
                }),
            )
            .flex()
            .flex_col()
            .size_full()
            .bg(shell_fill())
            .text_color(content(1.))
            .font_family(crate::fonts::UI)
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if this.session_preview.as_ref().is_some_and(|preview| {
                    !preview
                        .surface
                        .get()
                        .is_some_and(|bounds| bounds.contains(&event.position))
                }) {
                    this.close_preview(cx);
                }
            }))
            .on_action(
                cx.listener(|this, event: &crate::api::SendCurl, window, cx| {
                    this.send_curl_to_api(event.0.clone(), window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, event: &crate::file_editor::OpenPath, window, cx| {
                    this.open_path(event.0.clone(), window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::Quit, window, cx| this.request_quit(window, cx)),
            )
            .on_action(cx.listener(|this, _: &GoToFile, window, cx| {
                this.open_everywhere(Some(crate::everywhere::Tab::Files), None, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &OpenCommandPalette, window, cx| {
                    this.open_palette(window, cx)
                }),
            )
            .on_action(cx.listener(
                |this, _: &crate::browser::history_view::ShowBrowserHistory, window, cx| {
                    this.open_browser_history(window, cx)
                },
            ))
            .on_action(cx.listener(
                |this, _: &crate::browser::ShowBrowserPasswords, window, cx| {
                    this.open_settings(crate::settings::Section::Browser, window, cx);
                    if let Some(settings) = this.settings.clone() {
                        settings.update(cx, |view, cx| view.open_browser_passwords(cx));
                    }
                },
            ))
            .on_action(cx.listener(|this, _: &SearchEverywhere, window, cx| {
                this.open_everywhere(Some(crate::everywhere::Tab::All), None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindInFiles, window, cx| {
                this.open_everywhere(Some(crate::everywhere::Tab::Content), None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SearchAgents, window, cx| {
                this.open_everywhere(Some(crate::everywhere::Tab::Agents), None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SwitchProject, window, cx| {
                this.open_everywhere(
                    Some(crate::everywhere::Tab::Projects),
                    Some(String::new()),
                    window,
                    cx,
                )
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings(crate::settings::Section::General, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenInbox, window, cx| this.open_inbox(window, cx)))
            .on_action(cx.listener(|this, _: &OpenNotes, window, cx| this.open_notes(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSprintBoard, window, cx| {
                this.open_sprint_board(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ToggleMySprint, window, cx| {
                    this.toggle_my_sprint(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &RefreshSprint, _, cx| this.refresh_sprint(cx)))
            .on_action(cx.listener(|this, _: &GitCommit, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| {
                    changes.open_commit_dialog(window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &GitNewPullRequest, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| {
                    changes.new_pull_request(window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &GitUpdate, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| {
                    let source = crate::update_dialog::Source::Update(UpdateMethod::Merge);
                    changes.open_update_dialog(source, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &GitUpdateRebase, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| {
                    let source = crate::update_dialog::Source::Update(UpdateMethod::Rebase);
                    changes.open_update_dialog(source, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &GitFetch, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| changes.fetch(window, cx))
            }))
            .on_action(cx.listener(|this, _: &GitPull, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| changes.pull(window, cx))
            }))
            .on_action(cx.listener(|this, _: &GitPush, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| changes.push(window, cx))
            }))
            .on_action(cx.listener(|this, _: &GitStash, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| {
                    changes.open_stash_dialog(crate::stash_dialog::Intent::Stash, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &GitUnstash, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| {
                    changes.open_stash_dialog(crate::stash_dialog::Intent::Manage, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &GitMerge, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| {
                    changes.open_merge_dialog(None, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &GitBranches, window, cx| {
                this.git_tool(window, cx, |changes, window, cx| {
                    changes.toggle_branch_picker(crate::changes::BranchPlace::Modal, window, cx)
                })
            }))
            .on_action(|_: &MinimizeWindow, window, _| window.minimize_window())
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.step_ui_scale(1, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.step_ui_scale(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetZoom, _, cx| {
                this.step_ui_scale(0, cx);
            }))
            .on_action(cx.listener(|this, _: &Reload, window, cx| this.request_reload(window, cx)))
            .on_action(
                cx.listener(|this, _: &crate::browser::ToggleBrowserDevTools, _, cx| {
                    this.toggle_browser_dev_tools(cx)
                }),
            )
            .on_action(cx.listener(|this, _: &SidebarAppearance, window, cx| {
                this.open_settings(crate::settings::Section::Appearance, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &WhatsNew, window, cx| this.open_whats_new(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FeatureTour, window, cx| this.open_feature_tour(window, cx)),
            )
            .on_action(|_: &About, window, cx| {
                let detail = format!("Version {}", crate::version());
                drop(window.prompt(
                    gpui::PromptLevel::Info,
                    "SOCode",
                    Some(&detail),
                    &["OK"],
                    cx,
                ));
            })
            .on_action(|_: &ZoomWindow, window, _| window.zoom_window())
            .on_action(
                cx.listener(|this, _: &session_groups::RenameSidebarItem, window, cx| {
                    this.rename_sidebar_item(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &NewCodex, window, cx| {
                // ⌘N in Browser mode (whose ⌘T is its own): a chat, in Dev.
                if this.browser_mode() {
                    this.set_mode(crate::modes::AppMode::Dev, window, cx);
                    this.new_chat(cx);
                    return;
                }
                // ⌘T in the focused dock opens another terminal there, and
                // in a browser page a new tab page.
                let page = (this.workspace.active)
                    .is_some_and(|id| this.workspace.browser_panes.contains_key(&id));
                if this.dock_focused(window, cx).is_some() {
                    this.new_terminal(window, cx);
                } else if page {
                    this.new_browser_pane(None, window, cx);
                } else {
                    this.new_chat(cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::file_editor::ToggleAutosave, _, cx| {
                    this.workspace.preferences.autosave = !this.workspace.preferences.autosave;
                    this.apply_preferences(cx);
                    this.persist(cx);
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &NewClaude, _, cx| this.create(Kind::Claude, cx)))
            .on_action(cx.listener(|this, _: &OpenProject, _, cx| this.open_project(cx)))
            .on_action(cx.listener(|this, _: &CloneRepository, window, cx| {
                this.open_clone_dialog(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                // A pinned tab stays put: ⌘W only closes what sits inside
                // it, a dock terminal, a review file or one pane of a split.
                let pinned = this.active_title_tab(cx).filter(|tab| this.tab_pinned(tab));
                if pinned
                    .as_ref()
                    .is_some_and(|tab| !matches!(tab, TitleTab::Session(_)))
                {
                    return;
                }
                if this.app_search.is_some() {
                    this.close_app_search(window, cx);
                    return;
                }
                // ⌘W in the focused dock closes its terminal.
                if let Some(ix) = this.dock_focused(window, cx) {
                    this.close_terminal(ix, window, cx);
                    return;
                }
                // A file pane closes through its review, so unsaved edits ask
                // first; its group's next tab takes over.
                if let Some(id) = this.workspace.active
                    && (this.review_focused || this.workspace.review_owners.contains_key(&id))
                    && let Some(review) = this.active_review(cx)
                {
                    review.update(cx, |r, cx| r.close_active(cx));
                    return;
                }
                if let Some(id) = this.workspace.active {
                    if pinned.is_some() && !this.closes_inside_its_tab(id) {
                        return;
                    }
                    // Close the focused tab (⌘W): the group's last used tab
                    // takes over, and its last tab closes the group.
                    this.request_close_pane(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
                this.reopen_closed_tab(window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.cycle(-1, window, cx)))
            .on_action(
                cx.listener(|this, _: &CycleNextTab, window, cx| this.switch_tab(1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CyclePreviousTab, window, cx| {
                    this.switch_tab(-1, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &VisitBack, window, cx| this.visit(-1, window, cx)))
            .on_action(cx.listener(|this, _: &VisitForward, window, cx| this.visit(1, window, cx)))
            .on_action(cx.listener(|this, _: &CloseAllTabs, window, cx| {
                // In a group: all its tabs but the pinned ones.
                if let Some(tabs) = this.focused_group_tabs(cx) {
                    let pinned = this.group_pinned(tabs[0]);
                    let closing = tabs.into_iter().filter(|id| !pinned.contains(id)).collect();
                    this.close_group_tabs(closing, window, cx);
                    return;
                }
                // An empty strip can still have a new-tab request in flight.
                this.navigation_revision += 1;
                // Pins survive the bulk closes, as in the tab menu.
                let tabs = this.strip_tabs(cx);
                this.request_close_title_tabs_then(tabs, None, window, cx, |this, window, cx| {
                    this.ensure_project_session(window, cx);
                });
            }))
            .on_action(
                cx.listener(|this, _: &CloseOtherTabs, window, cx| {
                    this.close_other_tabs(window, cx)
                }),
            )
            .on_action(cx.listener(|this, action: &ActivateTab, window, cx| {
                this.activate_tab(action.0, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousSession, window, cx| {
                this.step_session(-1, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextSession, window, cx| {
                this.step_session(1, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousSessionInTab, window, cx| {
                this.step_session(-1, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextSessionInTab, window, cx| {
                this.step_session(1, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousProject, window, cx| {
                this.step_project(-1, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &NextProject, window, cx| this.step_project(1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &MoveProjectBack, _, cx| this.move_current_project(-1, cx)),
            )
            .on_action(
                cx.listener(|this, _: &MoveProjectForward, _, cx| this.move_current_project(1, cx)),
            )
            .on_action(cx.listener(|this, _: &SleepProject, window, cx| {
                this.sleep_current_project(window, cx)
            }))
            .on_action(cx.listener(|this, _: &SleepOtherProjects, window, cx| {
                this.sleep_other_projects(window, cx)
            }))
            .on_action(cx.listener(|this, _: &SwitchModel, window, cx| {
                if let Some(view) = this.workspace.active.and_then(|id| this.sessions.get(&id)) {
                    view.update(cx, |v, cx| v.toggle_recent_models(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &DismissMenu, window, cx| {
                if this.cancel_project_rail_drag(cx) || this.cancel_space_drag(cx) {
                    return;
                }
                if this.cancel_classic_sidebar_tab(cx) {
                    return;
                }
                if this.palette.is_some() {
                    this.close_palette(window, cx);
                    return;
                }
                if this.close_browser_history(window, cx) || this.close_archive(window, cx) {
                    return;
                }
                if this.everywhere.is_some() {
                    this.close_everywhere(window, cx);
                    return;
                }
                if this.replace_in_files.is_some() {
                    this.close_replace_in_files(window, cx);
                    return;
                }
                if this.app_search.is_some() {
                    this.close_app_search(window, cx);
                    return;
                }
                if this.link_dialog.is_some() {
                    this.close_link_dialog(window, cx);
                    return;
                }
                if this.folder_dialog.is_some() {
                    this.close_folder_dialog(window, cx);
                    return;
                }
                if this.action_dialog.is_some() {
                    this.close_action_dialog(window, cx);
                    return;
                }
                // The project's dialogs (run configurations, the terminal
                // setup) close on Escape from whatever field has focus; the
                // key reaches this action before their own handler.
                if this.background_dialog.is_some() {
                    this.close_project_dialog(window, cx);
                    return;
                }
                if let Some(settings) = this.settings.clone() {
                    if !settings.update(cx, |s, cx| s.dismiss_transient(window, cx)) {
                        this.close_settings(window, cx);
                    }
                    return;
                }
                if let Some(monos) = this.monos.clone()
                    && monos.update(cx, |m, cx| m.dismiss_settings(window, cx))
                {
                    return;
                }
                if this.session_preview.is_some() {
                    this.close_preview(cx);
                    return;
                }
                if this.peek_open() && this.menu.is_none() {
                    this.set_peek(false, cx);
                    return;
                }
                if this.menu.is_none()
                    && this.right_panel_shown(cx)
                    && !this.mono_active(cx)
                    && let Some(panel) = &this.right_panel
                    && panel.read(cx).tab() == crate::right_panel::RightTab::Files
                {
                    let explorer = panel.read(cx).explorer.clone();
                    if explorer.update(cx, |explorer, cx| explorer.close_search(window, cx)) {
                        cx.stop_propagation();
                        return;
                    }
                }
                // `Session: Stop` when no menu is open to close; never from
                // Browser mode, where the chat is out of sight.
                if this.menu.is_none()
                    && !this.browser_mode()
                    && let Some(view) = this.workspace.active.and_then(|id| this.sessions.get(&id))
                {
                    view.update(cx, |v, cx| v.stop_by_user(cx));
                }
                this.close_menu(cx);
                this.strips.drag = None;
                this.folder_drag = None;
                this.cancel_tree_drag(cx);
                this.cancel_pane_drag(cx);
                this.pane_sash = None;
                this.invalidate_chrome(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                this.toggle_primary_sidebar(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleRightPanel, window, cx| {
                // The tree's Classic layout shows the right panel, not the
                // sessions column the list view's tools lived in.
                if this.workspace.classic_layout && !this.project_rail_tree_on() {
                    this.toggle_sidebar(window, cx)
                } else {
                    this.toggle_right_panel(window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ReplaceInFiles, window, cx| {
                this.open_replace_in_files(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SearchFiles, window, cx| {
                if this.settings_in_front() {
                    return;
                }
                this.close_app_search(window, cx);
                this.ensure_right_panel(window, cx);
                if this.workspace.classic_layout && !this.project_rail_tree_on() {
                    this.select_classic_sidebar_tab(
                        classic_sidebar::ClassicSidebarTab::Files,
                        window,
                        cx,
                    );
                    let explorer = this.right_panel.as_ref().unwrap().read(cx).explorer.clone();
                    explorer.update(cx, |explorer, cx| explorer.open_search(window, cx));
                    return;
                }
                this.set_right_panel_open(true, window, cx);
                if let Some(panel) = &this.right_panel {
                    let explorer = panel.read(cx).explorer.clone();
                    panel.update(cx, |panel, cx| {
                        panel.select(crate::right_panel::RightTab::Files, cx)
                    });
                    explorer.update(cx, |explorer, cx| explorer.open_search(window, cx));
                }
            }))
            .on_action(
                cx.listener(|this, _: &FocusSearch, window, cx| this.focus_search(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| {
                // Title bar terminals open a new tab each time.
                if this.terminal_in_title() {
                    this.new_title_terminal(window, cx)
                } else {
                    this.toggle_terminal(window, cx)
                }
            }))
            .on_action(
                cx.listener(|this, _: &NewTerminal, window, cx| this.new_terminal(window, cx)),
            )
            .on_action(cx.listener(|this, _: &NewBrowser, window, cx| {
                this.new_browser_pane(None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewMobileEmulator, window, cx| {
                this.new_emulator_pane(window, cx)
            }))
            .on_action(cx.listener(|this, _: &SplitTerminal, window, cx| {
                // Title bar terminals split beside the focused pane; the dock
                // and panel placements have no pane to split, so add a tab.
                if this.terminal_in_title() {
                    this.split_title_terminal(window, cx)
                } else {
                    this.new_terminal(window, cx)
                }
            }))
            .on_action(
                cx.listener(|this, _: &SplitRight, _, cx| this.split_session(SplitDir::Right, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SplitDown, _, cx| this.split_session(SplitDir::Down, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusPaneLeft, window, cx| {
                this.focus_neighbor(Edge::Left, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPaneRight, window, cx| {
                this.focus_neighbor(Edge::Right, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPaneUp, window, cx| {
                this.focus_neighbor(Edge::Top, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPaneDown, window, cx| {
                this.focus_neighbor(Edge::Bottom, window, cx)
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if let Some(monos) = &this.monos {
                    monos.update(cx, |m, cx| m.move_rail_drag(event, cx));
                }
                this.move_strip_drag(event, cx);
                this.move_dock_drag(event, cx);
                this.move_pane_drag(event, cx);
                this.move_folder_drag(event, cx);
                this.move_project_rail_drag(event, cx);
                this.move_tree_drag(event, cx);
                this.move_space_drag(event, window, cx);
                this.move_classic_sidebar_tab(event, cx);
                this.drag_sash(event, cx);
                this.drag_dock(event, cx);
                if let Some((start, width)) = this.project_resize {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_resize(
                            ResizeTarget::Projects,
                            width + (event.position.x - start).as_f32(),
                            cx,
                        );
                    } else {
                        this.release_resizes(cx);
                    }
                }
                if let Some((start, width)) = this.resize {
                    if event.pressed_button == Some(MouseButton::Left) {
                        let width = width + (event.position.x - start).as_f32();
                        this.drag_resize(ResizeTarget::Sidebar, width, cx);
                    } else {
                        this.release_resizes(cx);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.finish_strip_drag(window, cx);
                    this.finish_dock_drag(cx);
                    this.finish_pane_drag(window, cx);
                    this.finish_folder_drag(cx);
                    this.finish_project_rail_drag(cx);
                    this.finish_tree_drag(window, cx);
                    this.finish_space_drag(cx);
                    this.end_classic_sidebar_tab(cx);
                    if let Some(m) = this.monos.clone() {
                        m.update(cx, |m, cx| m.finish_reorder(cx));
                    }
                    this.release_resizes(cx);
                }),
            )
            .relative()
            .child(self.right_panel_resize_watch(cx))
            .children(self.layout_body(sidebar_width, right_shown, right_width, full, window, cx))
            .children(self.peek_watch(window, cx))
            .child(self.notices_overlay(cx))
            .children(self.tree_drag_ghost())
            .children(self.code_overlays(cx))
            // In Browser mode the menu draws in the child window.
            .children(
                (!self.browse_overlay_wanted())
                    .then(|| self.menu_layer(cx))
                    .flatten(),
            )
            .children(
                (!self.browse_overlay_wanted() && !self.settings_dialog_open())
                    .then(|| self.browse_user_form_layer(window, cx))
                    .flatten(),
            )
            .children(self.drag_ghost(cx))
            .children(self.settings_dialog_modal(window, cx))
            .children(self.background_modal(window, cx))
            .children((self.file_history.as_ref()).map(|(dialog, _)| {
                crate::modal::window_overlay(window, dialog.clone()).into_any_element()
            }))
            .children(self.link_modal(window, cx))
            .children(self.folder_modal(window, cx))
            .children(self.action_modal(window, cx))
            // The onboarding floats over the app it sets up.
            .children(self.onboarding_modal(window))
            .children(self.everywhere_modal(window, cx))
            .children(self.replace_in_files_modal(window, cx))
            .children(self.palette_modal(window, cx))
            .children(self.tab_switcher_layer(cx))
            .children(self.browser_history_modal(window, cx))
            .children(self.archive_modal(window, cx))
            .children(self.git_overlays(window, cx))
            .children(self.pr_conflict_overlay(window))
            .children(self.search_modal(window, cx))
            .children(
                self.close_session_modal(window, cx)
                    .map(|modal| self.over_settings(modal)),
            )
            // An agent's call waits on it: over every other dialog.
            .children((self.database_ask_modal(window, cx)).map(|ask| self.over_settings(ask)))
            .children(
                (self.worktree_modals(window, cx).into_iter())
                    .map(|modal| self.over_settings(modal)),
            )
            .children(
                self.clone_modal(window, cx)
                    .map(|modal| self.over_settings(modal)),
            )
            .children(
                self.feature_tour_modal(window, cx)
                    .map(|modal| self.over_settings(modal)),
            )
            .children(
                self.start_card_modal(window, cx)
                    .map(|modal| self.over_settings(modal)),
            )
            .children(self.send_kanban_overlay(cx))
            .children(self.folder_picker_popover(window, cx))
            .children(crate::accounts::get(cx).map(|accounts| self.over_settings(accounts)))
            .children(
                self.image_lightbox
                    .as_ref()
                    .map(|(view, _)| self.over_settings(crate::image_lightbox::overlay(view))),
            )
            // Hides the browser pages not painted in this frame or under an
            // overlay; Chromium's views sit above everything GPUI draws.
            // Plugin editors (`EmbeddedPage`) count too: they have no browser
            // pane, but their view floats over GPUI the same way.
            .when(
                !self.browser_pages.is_empty() || crate::browser::has_pages(),
                |root| root.child(crate::browser::sweep()),
            )
            .map(|root| {
                #[cfg(target_os = "linux")]
                let caption = self.client_decorations;
                // `resize_handles` stays empty on Windows: GPUI reports server
                // decorations and the native frame does the resizing.
                #[cfg(target_os = "windows")]
                let caption = WINDOWS_CONTROLS;
                #[cfg(any(target_os = "linux", target_os = "windows"))]
                let root = root
                    .when(caption && !self.fullscreen, |root| {
                        root.child(window_chrome::controls(
                            window,
                            cx.listener(|this, _, window, cx| this.request_quit(window, cx)),
                        ))
                    })
                    .children(window_chrome::resize_handles(window));
                root
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{EntityInputHandler, TestAppContext, WindowHandle};
    use socode_core::store::Store;
    #[gpui::test]
    fn window_state_is_saved_on_resize_and_restored_with_the_workspace(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        cx.refresh().unwrap();
        cx.run_until_parked();
        let dimensions = gpui::size(px(1440.), px(900.));
        cx.simulate_window_resize(window.into(), dimensions);
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                let saved = locked(&shell.store).unwrap().ui_state().unwrap().unwrap();
                assert_eq!(*shell.latest_state.lock().unwrap(), saved);
                let restored = Workspace::restore(Some(&saved), &[], "/work/monocode");
                assert_eq!(restored.window.bounds(cx).get_bounds().size, dimensions);
            })
            .unwrap();
    }
    #[gpui::test]
    fn window_state_preserves_fullscreen_when_backend_bounds_report_windowed(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = window(cx);
        let normal_size = gpui::size(px(1440.), px(900.));
        cx.simulate_window_resize(window.into(), normal_size);
        cx.run_until_parked();
        window
            .update(cx, |_, window, _| window.toggle_fullscreen())
            .unwrap();
        cx.simulate_window_resize(window.into(), gpui::size(px(1920.), px(1080.)));
        cx.run_until_parked();
        window
            .update(cx, |shell, window, cx| {
                // The test backend reproduces X11: fullscreen is tracked separately from bounds.
                assert!(window.is_fullscreen());
                assert!(matches!(
                    window.inner_window_bounds(),
                    gpui::WindowBounds::Windowed(_)
                ));
                let saved = locked(&shell.store).unwrap().ui_state().unwrap().unwrap();
                assert_eq!(*shell.latest_state.lock().unwrap(), saved);
                let restored = Workspace::restore(Some(&saved), &[], "/work/monocode");
                let bounds = restored.window.bounds(cx);
                assert!(matches!(bounds, gpui::WindowBounds::Fullscreen(_)));
                assert_eq!(bounds.get_bounds().size, normal_size);
            })
            .unwrap();
    }
    #[gpui::test]
    fn an_agent_in_its_own_worktree_does_not_block_git_in_the_project_checkout(
        cx: &mut TestAppContext,
    ) {
        let (window, _, b) = window(cx);
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&b].update(cx, |session, _| session.busy = true);
                assert!(shell.agent_working_in("/work/monocode", cx).is_some());
                shell.sessions[&b].update(cx, |session, _| {
                    session.settings.worktree_cwd = Some("/worktrees/feature".into());
                });
                assert_eq!(shell.agent_working_in("/work/monocode", cx), None);
                assert!(shell.agent_working_in("/worktrees/feature", cx).is_some());
            })
            .unwrap();
    }
    #[gpui::test]
    fn working_marks_animate_independently_and_completed_replies_clear_when_seen(
        cx: &mut TestAppContext,
    ) {
        let (window, a, b) = window(cx);
        let transcript = window
            .update(cx, |shell, _, cx| {
                shell.sessions[&a].update(cx, |session, cx| {
                    session.busy = true;
                    session.summary.cwd = "/work/monocode".into();
                    session.summary.has_messages = true;
                    cx.emit(SessionChanged);
                });
                shell.sessions[&b].read(cx).transcript.clone()
            })
            .unwrap();
        cx.run_until_parked();
        cx.refresh().unwrap();
        let before = transcript.read_with(cx, |view, _| view.render_passes);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(160));
        cx.run_until_parked();
        assert_eq!(
            before,
            transcript.read_with(cx, |view, _| view.render_passes)
        );
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&a].update(cx, |session, cx| {
                    session.busy = false;
                    cx.emit(SessionChanged);
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, window, cx| {
                assert!(
                    shell.unseen_finished.contains(&a),
                    "a reply completed in the background"
                );
                shell.open(a, window, cx);
                assert!(
                    !shell.unseen_finished.contains(&a),
                    "opening it restores the provider mark"
                );
            })
            .unwrap();
    }
    #[gpui::test]
    fn hover_preview_waits_and_never_materializes_a_conversation(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        let (id, count) = window
            .update(cx, |shell, window, cx| {
                // Classic previews remain available without loading a conversation.
                shell.workspace.classic_layout = true;
                let mut summary = locked(&shell.store)
                    .unwrap()
                    .create("codex", "/work/monocode")
                    .unwrap();
                summary.has_messages = true;
                let id = summary.id;
                shell.order.push(id);
                shell.session_summaries.insert(id, summary);
                let anchor = AnchorSlot::default();
                anchor.set(Some(Bounds::new(
                    window.mouse_position() - gpui::point(px(5.), px(5.)),
                    gpui::size(px(20.), px(20.)),
                )));
                let count = shell.sessions.len();
                shell.hover_session(id, anchor, true, true, window, cx);
                assert!(shell.session_preview.is_none());
                (id, count)
            })
            .unwrap();
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(130));
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(
                    shell.session_preview.as_ref().map(|preview| preview.id),
                    Some(id)
                );
                assert_eq!(shell.sessions.len(), count);
                assert!(!shell.sessions.contains_key(&id));
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_memory_item_sits_in_the_footer_and_opens_its_panel(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        cx.update(|cx| {
            crate::popover::bind(cx);
            crate::memory_panel::bind(cx);
        });
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let item = visual.debug_bounds("footer-memory").unwrap();
        let viewport = window.update(visual, |_, w, _| w.viewport_size()).unwrap();
        assert!(
            viewport.height - item.bottom() < px(10.),
            "the item sits in the footer"
        );
        visual.simulate_click(item.center(), Default::default());
        visual.run_until_parked();
        let panel = visual.debug_bounds("memory-panel").unwrap();
        assert!(
            panel.bottom() <= item.top(),
            "the panel opens above the item"
        );
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.debug_bounds("memory-panel").is_none());
        assert!(visual.debug_bounds("footer-memory").is_some());
    }
    #[gpui::test]
    fn usage_footer_follows_active_tabs_and_provider_changes(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                assert_eq!(shell.usage_footer.read(cx).kind(), Kind::Claude);
                shell.open(a, w, cx);
                assert_eq!(shell.usage_footer.read(cx).kind(), Kind::Codex);
                shell.close(a, w, cx);
                assert_eq!(shell.workspace.project, "/work/another-project");
                assert_eq!(shell.workspace.active, None);
                shell.open(b, w, cx);
                assert_eq!(shell.usage_footer.read(cx).kind(), Kind::Claude);
                shell.sessions[&b].update(cx, |conversation, cx| {
                    conversation.summary.provider = "codex".into();
                    cx.emit(SessionChanged);
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.usage_footer.read(cx).kind(), Kind::Codex);
            })
            .unwrap();
    }
    #[gpui::test]
    fn context_menu_click_does_not_activate_the_tab_beneath_it(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        let c = window
            .update(cx, |shell, w, cx| {
                shell.open(b, w, cx);
                let summary = locked(&shell.store)
                    .unwrap()
                    .create("codex", &shell.workspace.project)
                    .unwrap();
                let c = summary.id;
                shell.add(summary, cx);
                shell.open_in_workspace(c, OpenIn::default(), w, cx);
                assert_eq!(shell.workspace.group_tabs(b), [b, c]);
                let anchor = Anchor::Point(gpui::point(px(600.), px(5.)));
                shell.open_menu(MenuTarget::GroupTab(b), anchor, w, cx);
                c
            })
            .unwrap();
        cx.refresh().unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        // The first actions overlap the strip. Pin without selecting it.
        let pin = visual.debug_bounds("menu-action-pin").unwrap();
        visual.simulate_click(pin.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert_eq!(shell.workspace.tabs.len(), 2);
                assert!(shell.workspace.tab_of(a).is_some());
                let group = shell.workspace.group_of(b).unwrap();
                assert_eq!(shell.workspace.groups[group].pinned, [b]);
                assert_eq!(shell.workspace.active, Some(c));
                assert!(shell.menu.is_none());
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_close_all_stays_in_the_selected_project(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open(a, w, cx);
                shell.run_title_tab_menu(TitleTab::Session(a), "all", w, cx);
            })
            .unwrap();
        cx.run_until_parked();
        // The started session is asked about; keeping it keeps this test's
        // close a plain tab close.
        window
            .update(cx, |shell, w, cx| {
                shell.answer_close_dialog(Some(session_close::CloseChoice::Keep), w, cx)
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.workspace.project, "/work/another-project");
                // Closing everything leaves everything closed: the empty
                // workspace, not a blank chat.
                assert_eq!(shell.visible_tabs(cx).len(), 0);
                assert_eq!(shell.workspace.active, None);
                assert!(shell.empty_workspace_showing(cx));
                assert!(shell.sessions.contains_key(&a) && shell.sessions.contains_key(&b));
                assert!(shell.history.back.iter().all(|id| *id == b));
                assert!(shell.history.forward.is_empty());
                let saved = locked(&shell.store).unwrap().ui_state().unwrap().unwrap();
                let saved: Workspace = serde_json::from_str(&saved).unwrap();
                assert_eq!(saved.project, shell.workspace.project);
                assert_eq!(saved.tabs, shell.workspace.tabs);
                assert_eq!(saved.active, shell.workspace.active);
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_new_and_split_requests_do_not_undo_project_navigation(
        cx: &mut TestAppContext,
    ) {
        let (window, a, b) = window(cx);
        for split in [false, true] {
            window
                .update(cx, |shell, w, cx| {
                    shell.open(b, w, cx);
                    if split {
                        shell.split_session(SplitDir::Right, cx);
                    } else {
                        shell.create(Kind::Codex, cx);
                    }
                    shell.select_project("/work/another-project".into(), w, cx);
                })
                .unwrap();
            cx.run_until_parked();
            window
                .update(cx, |shell, _, _| {
                    assert_eq!(shell.workspace.project, "/work/another-project");
                    assert_eq!(shell.workspace.active, Some(a));
                    assert_eq!(shell.workspace.tabs, [a, b]);
                    assert!(shell.workspace.layouts.is_empty());
                })
                .unwrap();
        }
    }
    #[gpui::test]
    fn tab_lifecycle_closing_an_inactive_tab_keeps_notes_and_focus(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open_notes(w, cx);
                let notes = shell.workspace.active.unwrap();
                shell.close(a, w, cx);
                assert!(shell.notes.is_some());
                assert_eq!(shell.workspace.active, Some(notes));
                assert_eq!(shell.workspace.group_tabs(b), [b, notes]);
                assert_eq!(shell.workspace.project, "/work/monocode");
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_closing_an_inactive_split_pane_keeps_notes(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                let summary = locked(&shell.store)
                    .unwrap()
                    .create("codex", "/work/another-project")
                    .unwrap();
                let c = summary.id;
                shell.add(summary, cx);
                shell.open(a, w, cx);
                shell.workspace.split(c, SplitDir::Right);
                shell.open(b, w, cx);
                shell.open_notes(w, cx);
                let notes = shell.workspace.active.unwrap();
                shell.close_pane(a, w, cx);
                assert!(shell.notes.is_some());
                assert_eq!(shell.workspace.active, Some(notes));
                assert_eq!(shell.workspace.group_tabs(b), [b, notes]);
                assert_eq!(shell.workspace.tabs.len(), 2);
                assert_eq!(shell.workspace.tab_of(b), Some(notes), "Notes in front");
                assert_eq!(shell.workspace.project, "/work/monocode");
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_pending_project_blanks_are_not_duplicated(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                for _ in 0..5 {
                    shell.select_project("/work/empty".into(), w, cx);
                }
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.workspace.project, "/work/empty");
                assert_eq!(
                    shell
                        .sessions
                        .values()
                        .filter(|s| s.read(cx).summary.cwd == "/work/empty")
                        .count(),
                    0,
                    "selecting a project with nothing open creates no chat"
                );
                assert!(shell.workspace.active.is_none());
                assert!(shell.empty_workspace_showing(cx));
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_close_all_shortcut_keeps_the_project(cx: &mut TestAppContext) {
        let (window, a, _) = window(cx);
        cx.update(bind_keys);
        window
            .update(cx, |shell, w, cx| shell.open(a, w, cx))
            .unwrap();
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.simulate_keystrokes(window.into(), &format!("{modifier}-shift-w"));
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                shell.answer_close_dialog(Some(session_close::CloseChoice::Keep), w, cx)
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.workspace.project, "/work/another-project");
                assert_eq!(shell.visible_tabs(cx).len(), 0);
                assert_eq!(shell.workspace.active, None);
                assert!(shell.empty_workspace_showing(cx));
            })
            .unwrap();
    }
    #[gpui::test]
    fn bulk_close_shortcuts_keep_pinned_tabs(cx: &mut TestAppContext) {
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        for keys in ["shift-w", "alt-t"] {
            let (window, a, b) = same_project_window(cx);
            cx.update(bind_keys);
            window
                .update(cx, |shell, w, cx| {
                    // One project, one title tab: b joins a's group.
                    shell.open(a, w, cx);
                    assert_eq!(shell.workspace.group_tabs(a), [a, b]);
                    shell.workspace.set_pinned(b, true);
                    shell.open(a, w, cx);
                })
                .unwrap();
            cx.simulate_keystrokes(window.into(), &format!("{modifier}-{keys}"));
            cx.run_until_parked();
            window
                .update(cx, |shell, _, _| {
                    assert!(shell.workspace.tab_of(b).is_some(), "{keys} closed the pin");
                    assert_eq!(shell.group_pinned(b), [b]);
                })
                .unwrap();
        }
    }
    #[gpui::test]
    fn tab_lifecycle_close_stays_in_project_and_keeps_running_drafts(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.sessions[&b].update(cx, |s, cx| {
                    s.busy = true;
                    s.input.update(cx, |i, cx| {
                        i.replace_text_in_range(None, "Keep this draft", w, cx)
                    });
                });
                shell.close(b, w, cx);
                assert!(shell.focus.is_focused(w));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                assert_eq!(shell.workspace.project, "/work/monocode");
                // b was the project's only tab: it shows the empty workspace,
                // and the other project's tab is untouched.
                assert_eq!(shell.workspace.active, None);
                assert!(shell.empty_workspace_showing(cx));
                assert_eq!(shell.workspace.tabs, [a]);
                assert!(shell.sessions[&b].read(cx).busy);
                shell.open(b, w, cx);
                assert_eq!(
                    shell.sessions[&b].read(cx).input.read(cx).content.as_ref(),
                    "Keep this draft"
                );
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_opening_a_conversation_leaves_the_empty_workspace(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.sessions[&b].update(cx, |s, _| s.summary.has_messages = true);
                shell.close(b, w, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                assert_eq!(shell.workspace.active, None);
                assert_eq!(shell.workspace.tabs, [a]);
                shell.open(b, w, cx);
                assert_eq!(shell.workspace.tabs, [a, b]);
                assert_eq!(shell.workspace.active, Some(b));
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_close_hands_over_to_the_last_used_tab_in_the_same_project(
        cx: &mut TestAppContext,
    ) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                let mut extra = Vec::new();
                for _ in 0..2 {
                    let summary = locked(&shell.store)
                        .unwrap()
                        .create("codex", "/work/monocode")
                        .unwrap();
                    extra.push(summary.id);
                    shell.add(summary, cx);
                    shell.open(*extra.last().unwrap(), w, cx);
                }
                let (c, d) = (extra[0], extra[1]);
                assert_eq!(shell.workspace.group_tabs(d), [b, c, d]);
                shell.open(c, w, cx);
                shell.request_close_pane(c, w, cx);
                assert_eq!(shell.workspace.active, Some(d), "d was used last");
                shell.request_close_pane(b, w, cx);
                assert_eq!(shell.workspace.active, Some(d));
                let before = shell.workspace.tabs.clone();
                shell.request_close_pane(c, w, cx);
                shell.run_menu(MenuTarget::GroupTab(d), "unknown", None, w, cx);
                assert_eq!(shell.workspace.tabs, before);
                assert_eq!(shell.workspace.active, Some(d));
                // Another project's tab is not in this strip to close others of.
                shell.run_title_tab_menu(TitleTab::Session(a), "others", w, cx);
                assert_eq!(shell.workspace.tabs, [a, d]);
                assert_eq!(shell.workspace.active, Some(d));
                assert_eq!(shell.workspace.project, "/work/monocode");
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_project_switches_remember_the_last_focused_tab(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                let summary = locked(&shell.store)
                    .unwrap()
                    .create("codex", "/work/monocode")
                    .unwrap();
                let c = summary.id;
                shell.add(summary, cx);
                shell.open(c, w, cx);
                shell.open(b, w, cx);
                shell.select_project("/work/another-project".into(), w, cx);
                assert_eq!(shell.workspace.active, Some(a));
                shell.select_project("/work/monocode".into(), w, cx);
                assert_eq!(shell.workspace.active, Some(b));
                let saved = serde_json::to_string(&shell.workspace).unwrap();
                let summaries: Vec<_> = shell
                    .sessions
                    .iter()
                    .map(|(id, s)| (*id, s.read(cx).summary.cwd.clone()))
                    .collect();
                let restored = Workspace::restore(Some(&saved), &summaries, "/work/monocode");
                assert_eq!(restored.project_focus["/work/monocode"], b);
                assert_eq!(restored.project_focus["/work/another-project"], a);
                assert_eq!(restored.active, Some(b));
            })
            .unwrap();
    }
    #[gpui::test]
    fn tab_lifecycle_closing_a_file_only_tab_leaves_the_empty_workspace(cx: &mut TestAppContext) {
        let (window, a, b) = window(cx);
        let pane = window
            .update(cx, |shell, w, cx| {
                shell.open_review(
                    crate::review::ReviewTab::Commit {
                        cwd: "/work/monocode".into(),
                        sha: "abcdef1".into(),
                        short_sha: "abcdef1".into(),
                        subject: "Fix".into(),
                    },
                    w,
                    cx,
                );
                let pane = shell.workspace.active.unwrap();
                // The chat beside it closes first: the file is the tab's last.
                shell.request_close_pane(b, w, cx);
                assert_eq!(
                    shell
                        .workspace
                        .tab_of(pane)
                        .map(|t| shell.workspace.layout(t).leaf_ids()),
                    Some(vec![pane])
                );
                shell.reviews[&pane].update(cx, |r, cx| r.close_active(cx));
                pane
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.workspace.project, "/work/monocode");
                assert!(shell.workspace.tabs.contains(&a));
                assert!(!shell.reviews.contains_key(&pane));
                // Closing the file left nothing open in the project: the
                // empty workspace shows, not a blank chat.
                assert!(shell.workspace.active.is_none());
                assert!(shell.empty_workspace_showing(cx));
            })
            .unwrap();
    }
    #[gpui::test]
    fn projects_without_tabs_show_the_empty_workspace_and_create_no_chat(cx: &mut TestAppContext) {
        let (window, _, b) = window(cx);
        let before = window
            .update(cx, |shell, w, cx| {
                shell.workspace.add_project("/work/empty");
                let before = shell.sessions.len();
                shell.select_project("/work/empty".into(), w, cx);
                before
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.active, None);
                assert!(shell.empty_workspace_showing(cx));
                assert_eq!(shell.sessions.len(), before);
            })
            .unwrap();
        assert!(visual.debug_bounds("empty-workspace").is_some());
        // New session starts a chat as before; closing its tab and coming
        // back leaves the project empty again, with that chat kept.
        window
            .update(visual, |shell, _, cx| shell.new_chat(cx))
            .unwrap();
        visual.run_until_parked();
        let first = window
            .update(visual, |shell, w, cx| {
                let id = shell.workspace.active.expect("New session opens a chat");
                assert_eq!(shell.sessions[&id].read(cx).summary.cwd, "/work/empty");
                shell.close(id, w, cx);
                shell.open(b, w, cx);
                shell.select_project("/work/empty".into(), w, cx);
                id
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.workspace.active, None);
                assert!(shell.empty_workspace_showing(cx));
                assert_eq!(shell.sessions.len(), before + 1);
                assert!(shell.sessions.contains_key(&first));
                assert!(!shell.workspace.tabs.contains(&first));
            })
            .unwrap();
    }
    #[gpui::test]
    fn header_menu_switches_projects_from_its_picker_flyout(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        cx.update(|cx| {
            input::bind(cx);
            crate::popover::bind(cx);
        });
        let before = window
            .update(cx, |shell, w, cx| {
                let anchor = Anchor::Slot(shell.project_anchor.clone());
                shell.open_menu(MenuTarget::Header, anchor, w, cx);
                shell.workspace.project.clone()
            })
            .unwrap();
        cx.run_until_parked();
        // Switch worktree is first; skip the separator to Switch project, open
        // its picker (which focuses the search field), and take the next project.
        cx.simulate_keystrokes(window.into(), "down right down enter");
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert!(shell.menu.is_none());
                assert_ne!(shell.workspace.project, before);
            })
            .unwrap();
    }
    #[gpui::test]
    fn project_appearance_menu_edits_and_background_dialog_persist_per_project(
        cx: &mut TestAppContext,
    ) {
        use socode_core::project_appearance::{Background, COLORS, Effect, Scope};
        let (window, _, active) = window(cx);
        cx.update(|cx| {
            input::bind(cx);
            crate::popover::bind(cx);
            cx.set_reduce_motion(true);
        });
        window
            .update(cx, |shell, w, cx| {
                let anchor = Anchor::Slot(shell.project_anchor.clone());
                shell.open_menu(MenuTarget::Header, anchor, w, cx);
            })
            .unwrap();
        cx.run_until_parked();
        // The settings flyout opens beside the header menu and focuses its name.
        cx.simulate_keystrokes(window.into(), "down down right");
        cx.run_until_parked();
        cx.simulate_input(window.into(), "Small");
        cx.simulate_keystrokes(window.into(), "space");
        cx.simulate_input(window.into(), "Studio");
        cx.run_until_parked();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let flyout = window
            .update(visual, |shell, _, cx| {
                shell
                    .menu
                    .as_ref()
                    .unwrap()
                    .menu
                    .read(cx)
                    .submenu_region()
                    .get()
                    .unwrap()
            })
            .unwrap();
        let controls = visual.debug_bounds("project-appearance-controls").unwrap();
        let name = visual.debug_bounds("project-appearance-name").unwrap();
        let logo = visual.debug_bounds("choose-project-logo").unwrap();
        // TabGroupMenu's p-2 belongs to the whole card, including its actions.
        for inset in [
            controls.left() - flyout.left(),
            flyout.right() - controls.right(),
            name.top() - flyout.top(),
        ] {
            assert_eq!(inset, px(9.), "8px of padding inside the card's 1px frame");
        }
        assert_eq!(name.left(), controls.left());
        assert_eq!(logo.left() - controls.left(), px(2.));
        assert_eq!(logo.top() - name.bottom(), px(8.));
        assert_eq!(logo.size, gpui::size(px(36.), px(36.)));
        let background = visual.debug_bounds("menu-action-background").unwrap();
        assert_eq!(background.left() - flyout.left(), px(9.));
        assert_eq!(flyout.right() - background.right(), px(9.));
        let color = visual
            .debug_bounds("project-color-4")
            .expect("appearance controls in the flyout");
        visual.simulate_click(color.center(), Default::default());
        visual.run_until_parked();
        let mascot = visual.debug_bounds("project-mascot-3").unwrap();
        visual.simulate_click(mascot.center(), Default::default());
        visual.run_until_parked();
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, w, cx| {
                assert!(shell.menu.is_none());
                assert_eq!(shell.project_label("/work/monocode"), "Small Studio");
                let appearance = shell
                    .workspace
                    .project_appearance
                    .get_mut("/work/monocode")
                    .unwrap();
                assert_eq!(appearance.color, Some(COLORS[4]));
                assert_eq!(appearance.mascot.as_deref(), Some("cat"));
                appearance.background = Some(Background {
                    path: concat!(env!("CARGO_MANIFEST_DIR"), "/assets/socode.png").into(),
                    ..Default::default()
                });
                assert!(
                    !shell
                        .workspace
                        .project_appearance
                        .contains_key("/work/another-project")
                );
                shell.open_menu(
                    MenuTarget::Project {
                        path: "/work/monocode".into(),
                        rail: false,
                    },
                    Anchor::Point(gpui::point(px(300.), px(60.))),
                    w,
                    cx,
                );
            })
            .unwrap();
        visual.run_until_parked();
        let card = window
            .update(visual, |shell, _, cx| {
                let menu = shell.menu.as_ref().unwrap().menu.read(cx);
                menu.surface_region().get().unwrap()
            })
            .unwrap();
        let background_row = visual.debug_bounds("menu-action-background").unwrap();
        let last_row = visual.debug_bounds("menu-action-delete").unwrap();
        assert_eq!(background_row.left() - card.left(), px(9.));
        assert_eq!(card.right() - background_row.right(), px(9.));
        assert_eq!(background_row.size.height, px(32.));
        assert_eq!(card.bottom() - last_row.bottom(), px(9.));
        visual.simulate_click(background_row.center(), Default::default());
        visual.run_until_parked();
        assert!(visual.debug_bounds("project-background-dialog").is_some());
        let dialog = visual.debug_bounds("project-background-dialog").unwrap();
        let header = visual.debug_bounds("background-dialog-header").unwrap();
        let preview = visual.debug_bounds("background-dialog-preview").unwrap();
        let change = visual
            .debug_bounds("project-settings-Change image")
            .unwrap();
        let effect = visual.debug_bounds("background-effect-row").unwrap();
        let scope = visual.debug_bounds("background-scope-row").unwrap();
        let scope_control = visual.debug_bounds("background-scope-control").unwrap();
        let empty_row = visual.debug_bounds("background-empty-row").unwrap();
        let session_row = visual.debug_bounds("background-session-row").unwrap();
        let remove = visual
            .debug_bounds("project-settings-Remove background image")
            .unwrap();
        // Modal.tsx + ProjectBackgroundDialog.tsx: match the React box metrics.
        assert_eq!(dialog.size.width, px(418.));
        assert_eq!(preview.size, gpui::size(px(386.), px(162.)));
        assert_eq!(preview.left() - dialog.left(), px(16.));
        assert_eq!(preview.top() - header.bottom(), px(16.));
        assert_eq!(change.top() - preview.bottom(), px(8.));
        assert_eq!(change.size.height, px(32.));
        assert_eq!(effect.size.height, px(57.5));
        assert_eq!(scope_control.size, gpui::size(px(176.), px(32.)));
        for (before, after) in [
            (effect, scope),
            (scope, empty_row),
            (empty_row, session_row),
            (session_row, remove),
        ] {
            assert_eq!(after.top() - before.bottom(), px(20.));
        }
        assert_eq!(dialog.bottom() - remove.bottom(), px(16.));
        window
            .update(visual, |_, w, _| {
                assert_eq!(
                    w.painted_quads()
                        .iter()
                        .filter(|q| q.background == content(0.15).into()
                            && q.bounds.size.width.0 == 172. * w.scale_factor()
                            && q.bounds.size.height.0 == 4. * w.scale_factor())
                        .count(),
                    2
                );
            })
            .unwrap();
        let effect_trigger = visual.debug_bounds("project-background-effect").unwrap();
        assert_eq!(effect_trigger.size, gpui::size(px(144.), px(36.)));
        assert_eq!(effect_trigger.right(), preview.right());
        visual.simulate_click(effect_trigger.center(), Default::default());
        visual.run_until_parked();
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.debug_bounds("project-background-dialog").is_some());
        assert!(visual.debug_bounds("project-settings-Haze").is_none());
        visual.simulate_click(effect_trigger.center(), Default::default());
        visual.run_until_parked();
        for selector in ["project-settings-Haze", "project-settings-Empty only"] {
            let bounds = visual.debug_bounds(selector).unwrap();
            visual.simulate_click(bounds.center(), Default::default());
            visual.run_until_parked();
        }
        let opacity = visual.debug_bounds("empty-background-opacity").unwrap();
        visual.simulate_click(opacity.center(), Default::default());
        visual.simulate_keystrokes("right");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                let background = shell.workspace.project_appearance["/work/monocode"]
                    .background
                    .as_ref()
                    .unwrap();
                assert_eq!(background.effect, Effect::GradientBlur);
                assert_eq!(background.scope, Scope::Empty);
                assert!((background.empty_opacity - 0.36).abs() < 0.001);
                let restored = Workspace::restore(
                    Some(&serde_json::to_string(&shell.workspace).unwrap()),
                    &[(active, "/work/monocode".into())],
                    "/work/monocode",
                );
                assert_eq!(
                    restored.project_appearance,
                    shell.workspace.project_appearance
                );
            })
            .unwrap();
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(shell.background_dialog.is_none())
            })
            .unwrap();
        assert!(visual.debug_bounds("project-chat-background").is_some());
        // Empty-only backgrounds disappear once a conversation has messages.
        window
            .update(visual, |shell, _, cx| {
                shell.sessions[&active].update(cx, |session, cx| {
                    session.summary.has_messages = true;
                    cx.notify();
                });
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("project-chat-background").is_none());
        visual.simulate_resize(gpui::size(px(820.), px(520.)));
        window
            .update(visual, |shell, w, cx| {
                shell.open_background_dialog("/work/monocode".into(), w, cx);
            })
            .unwrap();
        visual.run_until_parked();
        let compact = visual.debug_bounds("project-background-dialog").unwrap();
        let body = visual.debug_bounds("background-dialog-body").unwrap();
        assert!(compact.top() >= px(16.));
        assert!(compact.bottom() <= px(504.));
        assert!(body.bottom() <= compact.bottom());
    }
    #[gpui::test]
    fn theme_colors_dialog_saves_a_project_theme_and_can_return_to_app_colors(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = window(cx);
        cx.update(|cx| {
            input::bind(cx);
            crate::popover::bind(cx);
            cx.set_reduce_motion(true);
        });
        let project = window
            .update(cx, |shell, w, cx| {
                let project = shell.workspace.project.clone();
                shell.open_project_theme(project.clone(), w, cx);
                project
            })
            .unwrap();
        cx.run_until_parked();
        let theme = |cx: &mut TestAppContext| {
            window
                .update(cx, |shell, _, _| shell.appearance(&project).theme)
                .unwrap()
        };
        assert_eq!(theme(cx), None, "opening the dialog alone changes nothing");
        // The modal centers itself once its height is measured.
        cx.refresh().unwrap();
        cx.run_until_parked();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let dialog = visual.debug_bounds("project-theme-dialog").unwrap();
        assert!(dialog.top() >= px(16.));
        let harbor = visual.debug_bounds("project-theme-palette-harbor").unwrap();
        visual.simulate_click(harbor.center(), gpui::Modifiers::none());
        let red = visual.debug_bounds("project-theme-accent-4").unwrap();
        visual.simulate_click(red.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        let saved = theme(visual).expect("the first pick gives the project its colors");
        assert_eq!(saved.workspace_theme, "harbor");
        assert_eq!(saved.accent_color.as_deref(), Some("#ef4444"));
        assert_eq!(crate::theme::accent_color(), gpui::rgb(0xef4444).into());
        let reset = visual
            .debug_bounds("project-settings-Use app colors")
            .unwrap();
        visual.simulate_click(reset.center(), gpui::Modifiers::none());
        visual.run_until_parked();
        assert_eq!(theme(visual), None);
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, _| {
                assert!(shell.background_dialog.is_none())
            })
            .unwrap();
    }
    #[gpui::test]
    fn backgrounds_survive_tab_and_notes_switches_until_the_tab_closes(cx: &mut TestAppContext) {
        use socode_core::project_appearance::{Background, Effect, ProjectAppearance};
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, _, cx| {
                for path in ["/work/another-project", "/work/monocode"] {
                    shell.workspace.project_appearance.insert(
                        path.into(),
                        ProjectAppearance {
                            background: Some(Background {
                                path: concat!(env!("CARGO_MANIFEST_DIR"), "/assets/socode.png")
                                    .into(),
                                effect: Effect::Dither,
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    );
                }
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        cx.refresh().unwrap();
        cx.run_until_parked();
        let background_b = window
            .update(cx, |shell, _, _| shell.backgrounds[&b].clone())
            .unwrap();
        let image_b =
            background_b.read_with(cx, |background, _| background.prepared_image().unwrap());
        window
            .update(cx, |shell, w, cx| shell.open(a, w, cx))
            .unwrap();
        cx.run_until_parked();
        cx.refresh().unwrap();
        cx.run_until_parked();
        let background_a = window
            .update(cx, |shell, _, _| shell.backgrounds[&a].clone())
            .unwrap();
        let image_a =
            background_a.read_with(cx, |background, _| background.prepared_image().unwrap());
        assert!(
            Arc::ptr_eq(&image_a, &image_b),
            "projects using the same artwork share its texture"
        );
        for _ in 0..3 {
            window
                .update(cx, |shell, w, cx| {
                    shell.open(b, w, cx);
                    shell.create(Kind::Codex, cx);
                })
                .unwrap();
            cx.run_until_parked();
            window
                .update(cx, |shell, w, cx| {
                    let new = shell.workspace.active.unwrap();
                    assert_ne!(new, b);
                    let prepared = shell.backgrounds[&new].read(cx).prepared_image().unwrap();
                    assert!(
                        Arc::ptr_eq(&prepared, &image_b),
                        "new tabs must reuse the already decoded artwork"
                    );
                    // It shares b's group: closing it hands back to b.
                    shell.request_close_pane(new, w, cx);
                })
                .unwrap();
            cx.run_until_parked();
        }
        for id in [b, a, b, a, b] {
            window
                .update(cx, |shell, w, cx| shell.open(id, w, cx))
                .unwrap();
            cx.run_until_parked();
            window
                .update(cx, |shell, _, cx| {
                    for (id, background, image) in
                        [(a, &background_a, &image_a), (b, &background_b, &image_b)]
                    {
                        assert_eq!(
                            shell.backgrounds[&id].entity_id(),
                            background.entity_id(),
                            "hidden tabs retain the original background view"
                        );
                        let prepared = shell.backgrounds[&id].read(cx).prepared_image().unwrap();
                        assert!(
                            Arc::ptr_eq(&prepared, image),
                            "switching tabs must not regenerate the texture"
                        );
                    }
                })
                .unwrap();
        }
        window
            .update(cx, |shell, w, cx| shell.open_notes(w, cx))
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                assert_eq!(shell.backgrounds.len(), 2);
                shell.open(b, w, cx);
                shell.close(a, w, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert!(
                    !shell.backgrounds.contains_key(&a),
                    "closing a tab releases its background"
                );
                assert_eq!(shell.backgrounds[&b].entity_id(), background_b.entity_id());
                assert!(Arc::ptr_eq(
                    &shell.backgrounds[&b].read(cx).prepared_image().unwrap(),
                    &image_b
                ));
            })
            .unwrap();
    }
    #[gpui::test]
    fn sidebar_shortcut_keeps_working_after_hiding_focused_search(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        cx.update(|cx| {
            input::bind(cx);
            bind_keys(cx);
        });
        window
            .update(cx, |shell, w, cx| shell.focus_search(w, cx))
            .unwrap();
        cx.refresh().unwrap();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        // In Classic the shortcut shows and hides the project rail.
        let open = window
            .update(cx, |shell, _, _| shell.workspace.project_rail_open)
            .unwrap();
        for open in [!open, open, !open, open] {
            cx.simulate_keystrokes(window.into(), &format!("{m}-b"));
            cx.run_until_parked();
            window
                .update(cx, |shell, _, _| {
                    assert_eq!(shell.workspace.project_rail_open, open)
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn right_panel_shortcut_keeps_working_after_hiding_focused_history(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            bind_keys(cx);
        });
        window
            .update(cx, |shell, w, cx| {
                shell.toggle_right_panel(w, cx);
                let panel = shell.right_panel.clone().unwrap();
                panel.update(cx, |p, cx| {
                    p.select(crate::right_panel::RightTab::Graph, cx)
                });
                let history = panel.read(cx).history.clone();
                w.focus(&history.focus_handle(cx), cx);
            })
            .unwrap();
        cx.refresh().unwrap();
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        for open in [false, true, false, true] {
            cx.simulate_keystrokes(window.into(), &format!("{m}-shift-b"));
            cx.run_until_parked();
            window
                .update(cx, |shell, _, _| {
                    assert_eq!(shell.workspace.right_panel_open, open)
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn title_tabs_draw_their_own_session_marks(cx: &mut TestAppContext) {
        let (window, a, _) = window(cx);
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&a].update(cx, |session, cx| {
                    session.busy = true;
                    cx.emit(SessionChanged);
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                // One entity drawn in both the sidebar and the cached tab strip
                // only repaints along one path, freezing the tab's spinner.
                assert_ne!(
                    shell.tab_marks[&a].entity_id(),
                    shell.session_marks[&a].entity_id()
                );
                assert!(shell.tab_marks[&a].read(cx).state() == MarkState::Working);
            })
            .unwrap();
    }

    #[gpui::test]
    fn titlebar_panel_buttons_keep_window_bounds_for_single_and_double_clicks(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = window(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        window
            .update(cx, |shell, w, cx| shell.focus_active(w, cx))
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let original = window.update(cx, |_, w, _| w.window_bounds()).unwrap();
        for selector in ["toggle-sidebar", "toggle-right-panel"] {
            for click_count in [1, 2, 1, 2] {
                let position = cx.debug_bounds(selector).unwrap().center();
                cx.simulate_mouse_move(position, None, Default::default());
                cx.run_until_parked();
                let before = window
                    .update(cx, |shell, _, _| {
                        (
                            shell.workspace.project_rail_open,
                            shell.workspace.right_panel_open,
                        )
                    })
                    .unwrap();
                cx.simulate_event(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count,
                    first_mouse: false,
                    modifiers: Default::default(),
                });
                cx.simulate_event(gpui::MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count,
                    modifiers: Default::default(),
                });
                cx.run_until_parked();
                window
                    .update(cx, |shell, w, _| {
                        assert_eq!(w.window_bounds(), original);
                        if selector == "toggle-sidebar" {
                            assert_eq!(shell.workspace.project_rail_open, !before.0);
                        } else {
                            assert_eq!(shell.workspace.right_panel_open, !before.1);
                        }
                    })
                    .unwrap();
            }
        }
    }

    #[gpui::test]
    fn panel_tab_switches_and_animated_reversals_keep_shortcuts_live(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            bind_keys(cx);
        });
        window
            .update(cx, |shell, w, cx| {
                shell.focus_active(w, cx);
                shell.toggle_right_panel(w, cx);
                shell.open_review(
                    crate::review::ReviewTab::File {
                        cwd: "/work/monocode".into(),
                        path: "README.md".into(),
                    },
                    w,
                    cx,
                );
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        // Classic's boxy frame shows the panel's tabs as corner buttons.
        for (selector, header) in [
            ("right-panel-history", "history-toolbar"),
            ("project-diff-stat", "changes-header"),
            ("right-panel-explorer", "explorer-header"),
        ] {
            let tab = cx.debug_bounds(selector).unwrap();
            cx.simulate_click(tab.center(), Default::default());
            cx.run_until_parked();
            // The panel's header row lines up with the group strips.
            assert_eq!(
                cx.debug_bounds(header).unwrap().top(),
                cx.debug_bounds("title-tab-strip").unwrap().bottom(),
                "tool headers start where the panes' bodies do"
            );
        }
        cx.update(|_, cx| cx.set_reduce_motion(false));
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        for open in [false, true, false, true, false] {
            cx.simulate_keystrokes(&format!("{m}-shift-b"));
            cx.run_until_parked();
            window
                .update(cx, |shell, w, cx| {
                    assert_eq!(shell.workspace.right_panel_open, open);
                    assert!(shell.focus.contains_focused(w, cx));
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn toggling_the_sidebar_after_its_cached_frames_does_not_replay_stale_paint(
        cx: &mut TestAppContext,
    ) {
        let (window, a, b) = window(cx);
        let draw = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, w, cx| {
                w.simulate_next_frame(cx);
                w.draw(cx).clear(cx);
            })
            .unwrap();
        };
        // The sidebar's search records its paint behind a long tab strip.
        window
            .update(cx, |shell, _, cx| {
                for _ in 0..30 {
                    shell.workspace.tabs.extend([a, b]);
                }
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        draw(cx);
        // The strip shrinks while the sidebar replays its cached frame.
        window
            .update(cx, |shell, _, cx| {
                shell.workspace.tabs.truncate(2);
                cx.notify();
            })
            .unwrap();
        draw(cx);
        // Sliding paints the sidebar uncached; its search must not replay
        // the indices it recorded two frames ago.
        window
            .update(cx, |shell, w, cx| shell.toggle_sidebar(w, cx))
            .unwrap();
        draw(cx);
        draw(cx);
    }
    #[gpui::test]
    fn switching_session_in_current_tab_keeps_its_slot_and_selection_settled(
        cx: &mut TestAppContext,
    ) {
        let (window, first, current) = same_project_window(cx);
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            input::bind(cx);
            bind_keys(cx);
        });
        let next = window
            .update(cx, |shell, w, cx| {
                let mut summary = locked(&shell.store)
                    .unwrap()
                    .create("codex", &shell.workspace.project)
                    .unwrap();
                summary.has_messages = true;
                summary.updated_at = 3;
                let next = summary.id;
                shell.add(summary, cx);
                for (id, updated_at) in [(first, 1), (current, 2)] {
                    shell.sessions[&id].update(cx, |session, _| {
                        session.summary.has_messages = true;
                        session.summary.updated_at = updated_at;
                    });
                }
                shell.open(current, w, cx);
                next
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        for (step, expected) in [(-1, next), (1, current), (-1, next), (1, current)] {
            window
                .update(visual, |shell, w, cx| {
                    shell.workspace.preferences.tab_animations = true;
                    shell.step_session(step, true, w, cx);
                    assert_eq!(shell.workspace.active, Some(expected));
                    // One project, one title tab: first waits in its group.
                    let tabs = shell.visible_tabs(cx);
                    assert_eq!(tabs, [TitleTab::Session(expected)]);
                    assert_eq!(shell.workspace.group_tabs(expected), [expected, first]);
                })
                .unwrap();
            visual.run_until_parked();
            // The session took the slot in place: no tab opens or closes.
            window
                .update(visual, |shell, _, _| {
                    assert!(shell.pane_motion.is_none());
                    assert!(shell.strips.shifts.is_empty());
                })
                .unwrap();
            assert!(
                visual
                    .debug_bounds(Box::leak(format!("group-tab-{expected}").into_boxed_str()))
                    .is_some()
            );
            assert!(
                visual
                    .debug_bounds(Box::leak(
                        format!("group-tab-closing-{expected}").into_boxed_str()
                    ))
                    .is_none()
            );
        }
        // Also exercise the actual shortcuts from the focused composer.
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        for (key, expected) in [("up", next), ("down", current)] {
            visual.simulate_keystrokes(&format!("{modifier}-{key}"));
            visual.run_until_parked();
            window
                .update(visual, |shell, _, _| {
                    assert_eq!(shell.workspace.active, Some(expected));
                    assert_eq!(shell.workspace.tabs.len(), 1);
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn tab_project_and_session_keys_follow_monocode(cx: &mut TestAppContext) {
        let (window, a, b) = same_project_window(cx);
        cx.update(|cx| {
            input::bind(cx);
            bind_keys(cx);
        });
        let m = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        let active = |cx: &mut TestAppContext| {
            window
                .update(cx, |shell, _, _| shell.workspace.active)
                .unwrap()
        };
        let keys = |keys: String, cx: &mut TestAppContext| {
            cx.simulate_keystrokes(window.into(), &keys);
            cx.run_until_parked();
        };
        window
            .update(cx, |shell, w, cx| shell.focus_active(w, cx))
            .unwrap();
        // Tabs are [a, b]: slots, the last slot, and wrapping next/previous.
        keys(format!("{m}-1"), cx);
        assert_eq!(active(cx), Some(a));
        keys(format!("{m}-9"), cx);
        assert_eq!(active(cx), Some(b));
        keys(format!("{m}-}}"), cx);
        assert_eq!(active(cx), Some(a));
        keys(format!("{m}-shift-["), cx);
        assert_eq!(active(cx), Some(b));
        keys("ctrl-tab".into(), cx);
        assert_eq!(active(cx), Some(a));

        // An empty composer hands Cmd+Shift+Right to project navigation...
        let project = |cx: &mut TestAppContext| {
            window
                .update(cx, |shell, _, _| shell.workspace.project.clone())
                .unwrap()
        };
        let before = project(cx);
        keys(format!("{m}-shift-right"), cx);
        let after = project(cx);
        assert_ne!(after, before);
        // The next project has nothing open: the empty workspace, with no
        // composer for the shortcut to reach.
        window
            .update(cx, |shell, _, cx| {
                assert!(shell.empty_workspace_showing(cx))
            })
            .unwrap();
        keys(format!("{m}-shift-left"), cx);
        let after = project(cx);
        assert_eq!(after, before);
        // ...but with a draft it selects text, as in any field.
        window
            .update(cx, |shell, w, cx| {
                let id = shell.workspace.active.unwrap();
                let input = shell.sessions[&id].read(cx).input.clone();
                w.focus(&input.focus_handle(cx), cx);
                input.update(cx, |i, cx| i.replace_text_in_range(None, "draft", w, cx));
            })
            .unwrap();
        keys(format!("{m}-shift-right"), cx);
        assert_eq!(project(cx), after);

        // Close the other tabs, keeping the active one.
        keys(format!("{m}-alt-t"), cx);
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(
                    shell.visible_tabs(cx),
                    [TitleTab::Session(shell.workspace.active_tab().unwrap())]
                );
            })
            .unwrap();
    }
    #[gpui::test]
    fn session_menu_copies_ids_through_its_submenu(cx: &mut TestAppContext) {
        let (window, a, _) = window(cx);
        cx.update(crate::popover::bind);
        window
            .update(cx, |shell, w, cx| {
                let anchor = Anchor::Point(gpui::point(px(40.), px(120.)));
                shell.open_menu(MenuTarget::Session(a), anchor, w, cx);
            })
            .unwrap();
        cx.run_until_parked();
        // Pin → Rename → Copy session ID, open it, then skip the harness ID
        // (this session has none) for the SOCode one.
        cx.simulate_keystrokes(window.into(), "down down right down enter");
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| assert!(shell.menu.is_none()))
            .unwrap();
        let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
        assert_eq!(copied, Some(a.to_string()));
    }
    #[gpui::test]
    fn desktop_database_sessions_load_and_copy_their_original_ids(cx: &mut TestAppContext) {
        let mut store = Store::open_monocode(std::path::Path::new(":memory:")).unwrap();
        let summary = store.create("codex", "/work/monocode").unwrap();
        let id = summary.id;
        let original = store.persisted_session_id(id).unwrap();
        store
            .write_rows(
                id,
                0,
                &[socode_core::transcript::Row {
                    role: "user".into(),
                    text: "Existing desktop history".into(),
                    first: true,
                    sent_at: Some(123),
                }],
            )
            .unwrap();
        let summaries = store.sessions().unwrap();
        let mut state = Workspace::default();
        state.open(id);
        let saved = serde_json::to_string(&state).unwrap();
        let database = Arc::new(Mutex::new(store));
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    Shell::new(
                        database,
                        summaries,
                        "/work/monocode".into(),
                        Some(saved),
                        cx,
                    )
                })
            })
            .unwrap()
        });
        cx.refresh().unwrap();
        cx.run_until_parked();
        cx.update(crate::popover::bind);
        window
            .update(cx, |shell, w, cx| {
                assert_eq!(shell.workspace.active, Some(id));
                let transcript = shell.sessions[&id].read(cx).transcript.read(cx);
                assert_eq!(transcript.source_rows()[0].text, "Existing desktop history");
                shell.open_menu(
                    MenuTarget::Session(id),
                    Anchor::Point(gpui::point(px(40.), px(120.))),
                    w,
                    cx,
                );
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "down down right down enter");
        cx.run_until_parked();
        let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
        assert_eq!(copied, Some(original));
    }
    #[gpui::test]
    fn many_blank_tabs_fit_without_creating_sidebar_conversations(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        window
            .update(cx, |shell, _, cx| {
                for _ in 0..18 {
                    let summary = locked(&shell.store)
                        .unwrap()
                        .create("codex", "/work/monocode")
                        .unwrap();
                    let id = summary.id;
                    assert!(!summary.has_messages);
                    shell.add(summary, cx);
                    shell.workspace.open(id);
                }
                shell.invalidate_chrome(cx);
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                let id = shell.workspace.active.unwrap();
                let anchor = Anchor::Point(gpui::point(px(400.), px(30.)));
                shell.open_menu(MenuTarget::GroupTab(id), anchor, w, cx);
                // Closing every tab leaves the empty workspace, not a fresh
                // blank session in the sidebar.
                for id in shell.workspace.tabs.clone() {
                    shell.close(id, w, cx);
                }
                assert!(shell.workspace.tabs.is_empty());
                assert!(shell.empty_workspace_showing(cx));
            })
            .unwrap();
        cx.run_until_parked();
    }
    fn same_project_window(cx: &mut TestAppContext) -> (WindowHandle<Shell>, i64, i64) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&a].update(cx, |s, _| s.summary.cwd = "/work/monocode".into());
                shell.invalidate_chrome(cx);
            })
            .unwrap();
        cx.run_until_parked();
        (window, a, b)
    }
    #[gpui::test]
    fn selected_file_reference_preserves_the_live_draft_and_requests_focus(
        cx: &mut TestAppContext,
    ) {
        let (window, _, active) = window(cx);
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&active].update(cx, |chat, cx| {
                    chat.input.update(cx, |input, cx| {
                        input.set_text("Existing draft\n".into(), cx)
                    });
                });
                shell.add_to_chat(active, "@src/main.rs (lines 2-4)", cx);
                let chat = shell.sessions[&active].read(cx);
                assert_eq!(
                    chat.input.read(cx).content,
                    "Existing draft\n\n@src/main.rs (lines 2-4)\n\n"
                );
                assert_eq!(shell.pending_composer_focus, Some(active));
            })
            .unwrap();
    }
    pub(super) fn window(cx: &mut TestAppContext) -> (WindowHandle<Shell>, i64, i64) {
        let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let mut a = store.create("codex", "/work/another-project").unwrap();
        let b = store.create("claude", "/work/monocode").unwrap();
        store
            .write_rows(
                a.id,
                0,
                &[socode_core::transcript::Row {
                    role: "assistant".into(),
                    text: "History loaded when the adjacent tab becomes active".into(),
                    first: true,
                    sent_at: None,
                }],
            )
            .unwrap();
        a.has_messages = true;
        let ids = (a.id, b.id);
        // Layout tests start from the rounded frame and opt into boxy.
        let mut state = Workspace {
            new_layout_boxy: false,
            ..Default::default()
        };
        state.add_project("/work/another-project");
        state.add_project("/work/monocode");
        state.open(a.id);
        state.open(b.id);
        let saved = serde_json::to_string(&state).unwrap();
        let store = Arc::new(Mutex::new(store));
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    let mut shell =
                        Shell::new(store, vec![b, a], "/work/monocode".into(), Some(saved), cx);
                    // This shared fixture intentionally exposes both entities to
                    // interaction tests; production restoration stays lazy.
                    shell.ensure_session(ids.0, cx);
                    shell
                })
            })
            .unwrap()
        });
        cx.refresh().unwrap();
        cx.run_until_parked();
        (window, ids.0, ids.1)
    }
    #[gpui::test]
    fn slash_menu_stays_below_tabs_with_centered_and_docked_input(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _, id) = window(cx);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        for boxy in [false, true] {
            for height in [700., 500.] {
                visual.simulate_resize(gpui::size(px(1200.), px(height)));
                for has_messages in [false, true] {
                    window
                        .update(visual, |shell, window, cx| {
                            shell.workspace.new_layout_boxy = boxy;
                            shell.layout_changed(cx);
                            shell.open(id, window, cx);
                            shell.sessions[&id].update(cx, |view, cx| {
                                view.summary.has_messages = has_messages;
                                window.focus(&view.input.focus_handle(cx), cx);
                                view.input
                                    .update(cx, |input, cx| input.set_text("/".into(), cx));
                                cx.notify();
                            });
                        })
                        .unwrap();
                    visual.run_until_parked();
                    visual.refresh().unwrap();
                    let tabs = visual.debug_bounds("title-tab-strip").unwrap();
                    let menu = visual.debug_bounds("composer-completion-list").unwrap();
                    let composer = visual.debug_bounds("composer-box").unwrap();
                    assert!(
                        menu.top() >= tabs.bottom(),
                        "slash menu must leave the tabs visible"
                    );
                    assert!(menu.bottom() <= composer.top() - px(6.));
                    assert!((menu.left() - composer.left()).abs() <= px(2.));
                    assert!((menu.right() - composer.right()).abs() <= px(2.));
                }
            }
        }
    }

    #[gpui::test]
    fn pane_surfaces_follow_the_edge_at_a_constant_width(cx: &mut TestAppContext) {
        use std::time::Duration;
        let (window, _, id) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open(id, w, cx);
                shell.toggle_right_panel(w, cx);
            })
            .unwrap();
        for ms in [30, 65, 110, 170] {
            window
                .update(cx, |shell, _, cx| {
                    shell
                        .right_slide
                        .as_ref()
                        .unwrap()
                        .freeze_elapsed(Duration::from_millis(ms));
                    cx.notify();
                })
                .unwrap();
            cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            })
            .unwrap();
            let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
            let clip = visual.debug_bounds("right-panel-frame").unwrap();
            let content = visual.debug_bounds("right-panel-content").unwrap();
            assert!((content.left() - clip.left()).abs() < px(2.));
            let full = window
                .update(visual, |shell, _, _| shell.workspace.right_panel_width)
                .unwrap();
            assert!((content.size.width - px(full - 1.)).abs() < px(1.));
            assert!(content.size.width > clip.size.width);
        }
        // A file no longer slides in beside its chat: it opens as a pane of
        // its own, which the pane motion brings in.
        cx.update(|cx| cx.set_reduce_motion(true));
        cx.update_window(window.into(), |_, window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        })
        .unwrap();
        window
            .update(cx, |shell, _, _| {
                assert!(shell.right_slide.is_none());
            })
            .unwrap();
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    #[ignore = "Manual CoreText CPU frame-cost measurement; opens no native window"]
    fn pane_motion_frame_cost_with_long_history(cx: &mut TestAppContext) {
        use std::time::{Duration, Instant};
        let cx = &mut TestAppContext::build_with_text_system(
            cx.dispatcher.clone(),
            Some("pane_motion_frame_cost"),
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        let (window, _, id) = window(cx);
        let transcript = window.update(cx, |shell, w, cx| {
            shell.open(id, w, cx);
            let session = shell.sessions[&id].clone();
            session.update(cx, |session, cx| {
                session.summary.has_messages = true;
                let mut history = socode_core::transcript::Transcript::default();
                for _ in 0..10_000 {
                    history.begin("assistant");
                    history.append("A conversation with enough text to wrap while its pane changes width.\nA second line of native text.");
                }
                session.transcript.update(cx, |view, cx| view.patch(0, history.rows, cx));
                cx.notify();
                session.transcript.clone()
            })
        }).unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let mut frames = Vec::new();
        let mut settling_passes = 0;
        for opening in [true, false] {
            window
                .update(cx, |shell, w, cx| {
                    shell.toggle_right_panel(w, cx);
                    if let Some(slide) = &shell.right_slide {
                        slide.freeze_elapsed(Duration::ZERO);
                    }
                })
                .unwrap();
            for frame in 1..=40 {
                let root = window.root(cx).unwrap();
                let (before, sliding) = root.read_with(cx, |shell, _| {
                    (shell.render_passes, shell.right_slide.is_some())
                });
                let start = Instant::now();
                window
                    .update(cx, |shell, _, cx| {
                        if let Some(slide) = &shell.right_slide {
                            slide.freeze_elapsed(Duration::from_secs_f32(frame as f32 / 120.));
                        }
                        cx.notify();
                    })
                    .unwrap();
                if root.read_with(cx, |shell, _| shell.render_passes) == before {
                    cx.update_window(window.into(), |_, window, cx| {
                        window.simulate_next_frame(cx);
                        window.draw(cx).clear(cx);
                    })
                    .unwrap();
                }
                let (after, settled) = root.read_with(cx, |shell, _| {
                    (shell.render_passes, shell.right_slide.is_none())
                });
                let passes = after - before;
                // Finishing the slide installs the settled panel layout and
                // can notify the shell once more. Include that work in this
                // sample; every other frame must still render exactly once.
                assert!(
                    passes == 1 || (passes == 2 && sliding && settled),
                    "expected one render, or two at settling; got {passes}"
                );
                settling_passes += passes - 1;
                frames.push(start.elapsed().as_secs_f64() * 1000.);
                let rendered = transcript.read_with(cx, |view, _| view.rendered);
                assert!(
                    rendered > 0 && rendered < 100,
                    "expected visible history work, got {rendered}"
                );
            }
            window
                .update(cx, |shell, _, _| {
                    assert_eq!(shell.workspace.right_panel_open, opening)
                })
                .unwrap();
        }
        frames.sort_by(f64::total_cmp);
        eprintln!(
            "CoreText, 10,000 messages, {} simulated 120Hz frames: CPU p50={:.2}ms p95={:.2}ms max={:.2}ms ({settling_passes} extra settling passes included; excludes presentation/GPU)",
            frames.len(),
            frames[frames.len() / 2],
            frames[frames.len() * 95 / 100],
            frames.last().unwrap()
        );
    }

    #[gpui::test]
    fn explorer_files_get_their_own_pane_and_dirty_close_can_cancel_or_save(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        use gpui::EntityInputHandler;
        let path =
            std::env::temp_dir().join(format!("monocode-file-pane-{}.rs", std::process::id()));
        std::fs::write(&path, "fn main() {}\n").unwrap();
        let (window, _, id) = window(cx);
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let file = window
            .update(cx, |shell, w, cx| {
                shell.open(id, w, cx);
                shell.open_review(
                    crate::review::ReviewTab::File {
                        cwd: "/tmp".into(),
                        path: path.to_string_lossy().into_owned(),
                    },
                    w,
                    cx,
                );
                let file = shell.workspace.active.unwrap();
                assert_ne!(file, id, "the file is a pane of its own");
                file
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                let pane = shell.reviews[&file].clone();
                pane.update(cx, |pane, cx| {
                    pane.navigate_file(1, 4, cx);
                    let editor = pane.active_editor().unwrap();
                    let input = editor.read(cx).input.clone();
                    input.update(cx, |i, cx| i.replace_text_in_range(None, " edited", w, cx));
                });
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert!(shell.unsaved_files(cx));
                shell.reviews[&file].update(cx, |pane, cx| pane.close_active(cx));
            })
            .unwrap();
        cx.refresh().unwrap();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert_eq!(shell.reviews[&file].read(cx).state.tabs.len(), 1);
                assert!(shell.unsaved_files(cx));
                shell.reviews[&file].update(cx, |pane, cx| pane.close_active(cx));
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        assert!(std::fs::read_to_string(&path).unwrap().contains(" edited"));
        window
            .update(cx, |shell, _, cx| {
                assert!(!shell.reviews.contains_key(&file));
                assert!(shell.workspace.tab_of(file).is_none());
                assert_eq!(
                    shell.workspace.active,
                    Some(id),
                    "the chat is back in front"
                );
                assert!(!shell.unsaved_files(cx));
            })
            .unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[gpui::test]
    fn panes_split_resize_and_take_drops_from_panes_tabs_and_the_sidebar(cx: &mut TestAppContext) {
        use gpui::{Modifiers, point};
        let (window, a, b) = window(cx);
        cx.update(|cx| {
            bind_keys(cx);
            cx.set_reduce_motion(true);
        });
        window
            .update(cx, |shell, w, cx| {
                shell.sessions[&b].update(cx, |chat, _| chat.summary.has_messages = true);
                shell.open(b, w, cx);
                shell.focus_active(w, cx);
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let close_selector: &'static str =
            Box::leak(format!("group-tab-close-{b}").into_boxed_str());
        assert!(
            cx.debug_bounds(close_selector).is_some(),
            "a single pane can still be closed"
        );
        cx.simulate_keystrokes("cmd-d");
        cx.run_until_parked();
        let new = window
            .update(cx, |shell, _, _| {
                let new = shell.workspace.active.unwrap();
                assert_eq!(shell.workspace.tabs, [a, b]);
                assert_eq!(shell.workspace.layout(b).leaf_ids(), [b, new]);
                new
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        // Each group draws its own strip; the new one is focused.
        for id in [b, new] {
            assert!(
                cx.debug_bounds(Box::leak(format!("group-strip-{id}").into_boxed_str()))
                    .is_some()
            );
        }
        assert!(
            cx.debug_bounds(Box::leak(format!("group-tab-focus-{new}").into_boxed_str()))
                .is_some()
        );
        assert!(
            cx.debug_bounds(Box::leak(format!("group-tab-focus-{b}").into_boxed_str()))
                .is_none()
        );
        let left = cx
            .debug_bounds(Box::leak(format!("pane-{b}").into_boxed_str()))
            .unwrap();
        let right = cx
            .debug_bounds(Box::leak(format!("pane-{new}").into_boxed_str()))
            .unwrap();
        assert!((left.right() - right.left()).abs() < px(1.));
        assert!((left.size.width - right.size.width).abs() < px(2.));

        // The sash between them drags the split.
        let sash = point(left.right(), left.center().y);
        cx.simulate_mouse_down(sash, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            sash - point(px(100.), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            sash - point(px(100.), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                let leaves = shell.workspace.layout(b).leaves();
                assert!(leaves[0].rect.w < 0.45, "{leaves:?}");
            })
            .unwrap();

        // A session dragged from a list (as the operator rail's cards do)
        // and dropped on a pane's lower half stacks under it, and the tab
        // that held it closes.
        window
            .update(cx, |shell, _, cx| {
                shell.sessions[&a].update(cx, |s, _| {
                    s.summary.cwd = "/work/monocode".into();
                    s.summary.has_messages = true;
                });
                shell.invalidate_chrome(cx);
            })
            .unwrap();
        cx.run_until_parked();
        let row = point(px(40.), px(300.));
        let below = point(right.center().x, right.bottom() - px(20.));
        window
            .update(cx, |shell, _, _| {
                shell.pane_drag = Some(PaneDrag {
                    source: DragSource::Session(a),
                    start: row,
                    position: row,
                    active: false,
                    over: None,
                    group: None,
                });
            })
            .unwrap();
        cx.simulate_mouse_move(
            row + point(px(20.), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(below, MouseButton::Left, Modifiers::default());
        window
            .update(cx, |shell, _, _| {
                let drag = shell.pane_drag.as_ref().unwrap();
                assert_eq!(drag.over, Some((new, Edge::Bottom)));
            })
            .unwrap();
        cx.simulate_mouse_up(below, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.workspace.tabs, [b]);
                assert_eq!(shell.workspace.layout(b).leaf_ids(), [b, new, a]);
                assert_eq!(shell.workspace.active, Some(a));
                assert!(shell.pane_drag.is_none());
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();

        // Its strip tab dragged onto the middle of the first pane joins that
        // group, in front; its own group closes.
        let grip = cx
            .debug_bounds(Box::leak(format!("group-tab-{a}").into_boxed_str()))
            .unwrap()
            .center();
        let middle = left.center();
        cx.simulate_mouse_down(grip, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            grip + point(px(0.), px(60.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(middle, MouseButton::Left, Modifiers::default());
        window
            .update(cx, |shell, _, _| {
                let drag = shell.pane_drag.as_ref().unwrap();
                assert_eq!(drag.group, Some(group_strip::GroupDrop::Center(b)));
            })
            .unwrap();
        cx.run_until_parked();
        assert!(
            cx.debug_bounds(Box::leak(format!("pane-centre-hint-{b}").into_boxed_str()))
                .is_some()
        );
        cx.simulate_mouse_up(middle, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.workspace.tabs.len(), 1);
                let tab = shell.workspace.tab_of(a).unwrap();
                assert_eq!(shell.workspace.layout(tab).leaf_ids(), [a, new]);
                assert_eq!(shell.workspace.group_tabs(a), [b, a]);
                assert_eq!(shell.workspace.active, Some(a));
                assert_eq!(shell.workspace.visible_of(a), Some(a));
                assert_eq!(shell.workspace.open_sessions().len(), 3);
            })
            .unwrap();

        // ⌘W closes the focused tab only; its group's other tab takes over.
        cx.simulate_keystrokes("cmd-w");
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                shell.answer_close_dialog(Some(session_close::CloseChoice::Keep), w, cx)
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.workspace.tabs, [b]);
                let mut leaves = shell.workspace.layout(b).leaf_ids();
                leaves.sort();
                let mut expected = vec![b, new];
                expected.sort();
                assert_eq!(leaves, expected);
                assert!(shell.workspace.tab_of(a).is_none());
                assert!(
                    shell.session_summaries.contains_key(&a),
                    "only the tab closed"
                );
            })
            .unwrap();
    }
    #[gpui::test]
    fn a_split_pane_slides_in_from_its_edge_then_settles(cx: &mut TestAppContext) {
        let (window, new, b) = same_project_window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.open(b, w, cx);
                shell.focus_active(w, cx);
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                // Freeze before the first paint: keyboard simulation can draw
                // enough slow frames for the animation to finish on CI. The
                // shortcut itself is covered by the split-and-drag test above.
                let before = shell.active_leaves();
                shell.workspace.split(new, SplitDir::Right);
                shell.begin_pane_motion(before, cx);
                shell
                    .pane_motion
                    .as_ref()
                    .unwrap()
                    .slide
                    .freeze_elapsed(std::time::Duration::from_millis(16));
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        cx.refresh().unwrap();
        let new = window
            .update(cx, |shell, _, _| {
                let new = shell.workspace.active.unwrap();
                let motion = shell.pane_motion.as_ref().expect("the split animates");
                assert_eq!(motion.entering.get(&new), Some(&Edge::Right));
                assert_eq!(motion.from[&b].w, 1.);
                new
            })
            .unwrap();
        let entering = cx
            .debug_bounds(Box::leak(format!("pane-{new}").into_boxed_str()))
            .unwrap();
        let pane = cx
            .debug_bounds(Box::leak(format!("pane-{b}").into_boxed_str()))
            .unwrap();
        // Mid-slide: the chat still holds most of the width.
        assert!(
            entering.size.width < pane.size.width,
            "{entering:?} {pane:?}"
        );
        window
            .update(cx, |shell, _, cx| {
                shell
                    .pane_motion
                    .as_ref()
                    .unwrap()
                    .slide
                    .elapsed(std::time::Duration::from_secs(1));
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| assert!(shell.pane_motion.is_none()))
            .unwrap();
        let entering = cx
            .debug_bounds(Box::leak(format!("pane-{new}").into_boxed_str()))
            .unwrap();
        let pane = cx
            .debug_bounds(Box::leak(format!("pane-{b}").into_boxed_str()))
            .unwrap();
        assert!((entering.size.width - pane.size.width).abs() < px(2.));
    }
    #[gpui::test]
    fn a_closed_pane_slides_out_to_its_edge_while_its_neighbour_grows(cx: &mut TestAppContext) {
        let (window, _, b) = window(cx);
        cx.update(|cx| {
            bind_keys(cx);
            cx.set_reduce_motion(true);
        });
        window
            .update(cx, |shell, w, cx| {
                shell.open(b, w, cx);
                shell.focus_active(w, cx);
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.simulate_keystrokes("cmd-d");
        cx.run_until_parked();
        cx.update(|_, cx| cx.set_reduce_motion(false));
        let new = window
            .update(cx, |shell, w, cx| {
                let new = shell.workspace.active.unwrap();
                shell.close_pane(new, w, cx);
                let motion = shell.pane_motion.as_ref().expect("closing animates");
                assert_eq!(motion.leaving.len(), 1);
                assert_eq!(
                    (motion.leaving[0].0.id, motion.leaving[0].1),
                    (new, Edge::Right)
                );
                assert_eq!(shell.workspace.layout(b).leaf_ids(), [b]);
                new
            })
            .unwrap();
        cx.refresh().unwrap();
        assert!(
            cx.debug_bounds(Box::leak(
                format!("group-strip-leaving-{new}").into_boxed_str()
            ))
            .is_some(),
            "its strip is still painted while it slides out"
        );
        window
            .update(cx, |shell, _, _| {
                // Midway it has slid half its width toward the right edge,
                // and the lone pane has grown over the same distance.
                let motion = shell.pane_motion.as_ref().unwrap();
                let (leaf, _, to) = motion.leaving[0];
                let mid = leaf.rect.lerp(to, 0.5);
                let grown = motion.from[&b].lerp(Rect::FULL, 0.5);
                assert!((mid.x - (grown.x + grown.w)).abs() < 1e-5);
                assert!((mid.w - 0.25).abs() < 1e-5);
            })
            .unwrap();
        window
            .update(cx, |shell, _, cx| {
                let motion = shell.pane_motion.as_ref().unwrap();
                motion.slide.elapsed(std::time::Duration::from_secs(1));
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| assert!(shell.pane_motion.is_none()))
            .unwrap();
        assert!(
            cx.debug_bounds(Box::leak(format!("pane-{new}").into_boxed_str()))
                .is_none()
        );
    }
    /// The kinds of pane besides a chat a group can close with.
    #[derive(Clone, Copy, Debug)]
    enum ClosingKind {
        File,
        Terminal,
        Browser,
        View,
    }
    #[gpui::test]
    fn a_closed_file_pane_slides_out_like_a_chat(cx: &mut TestAppContext) {
        assert_pane_slides_out(cx, ClosingKind::File);
    }
    #[gpui::test]
    fn a_closed_terminal_pane_slides_out_like_a_chat(cx: &mut TestAppContext) {
        assert_pane_slides_out(cx, ClosingKind::Terminal);
    }
    #[gpui::test]
    fn a_closed_browser_pane_slides_out_like_a_chat(cx: &mut TestAppContext) {
        assert_pane_slides_out(cx, ClosingKind::Browser);
    }
    #[gpui::test]
    fn a_closed_view_pane_slides_out_like_a_chat(cx: &mut TestAppContext) {
        assert_pane_slides_out(cx, ClosingKind::View);
    }
    /// A group whose last tab is `kind` closes the way a chat group does:
    /// it rides out to its edge, still drawn, while its neighbour grows.
    fn assert_pane_slides_out(cx: &mut TestAppContext, kind: ClosingKind) {
        let (window, _, b) = window(cx);
        cx.update(|cx| {
            bind_keys(cx);
            crate::terminal::bind(cx);
            cx.set_reduce_motion(true);
        });
        let pane = window
            .update(cx, |shell, w, cx| {
                shell.open(b, w, cx);
                match kind {
                    ClosingKind::File => {
                        shell.open_review(
                            crate::review::ReviewTab::File {
                                cwd: "/work/monocode".into(),
                                path: "/tmp/slide-out.rs".into(),
                            },
                            w,
                            cx,
                        );
                        shell.workspace.active.unwrap()
                    }
                    ClosingKind::Terminal => {
                        shell.workspace.preferences.terminal_placement = "tab".into();
                        shell.split_title_terminal(w, cx);
                        shell.workspace.active.unwrap()
                    }
                    ClosingKind::Browser => {
                        let pane = shell.create_browser_pane(b, "about:blank".into());
                        shell.workspace.place(pane, b, Edge::Right);
                        pane
                    }
                    ClosingKind::View => {
                        let pane = shell.workspace.next_pane_id();
                        shell.workspace.view_panes.insert(pane, TitleTab::Search);
                        shell.workspace.place(pane, b, Edge::Right);
                        pane
                    }
                }
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        cx.refresh().unwrap();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.workspace.layout(b).leaf_ids(), [b, pane], "{kind:?}");
            })
            .unwrap();
        cx.update(|_, cx| cx.set_reduce_motion(false));
        window
            .update(cx, |shell, w, cx| {
                shell.close_pane(pane, w, cx);
                let motion = shell.pane_motion.as_ref().expect("closing animates");
                assert_eq!(motion.leaving.len(), 1, "{kind:?}");
                assert_eq!(
                    (motion.leaving[0].0.id, motion.leaving[0].1),
                    (pane, Edge::Right)
                );
                if !matches!(kind, ClosingKind::File) {
                    assert!(
                        motion.leaving_bodies.contains_key(&pane),
                        "{kind:?} keeps drawing its view while it leaves"
                    );
                }
                assert_eq!(shell.workspace.layout(b).leaf_ids(), [b]);
                // Midway it has slid half its width toward the right edge,
                // and the chat has grown over the same distance.
                let (leaf, _, to) = motion.leaving[0];
                let mid = leaf.rect.lerp(to, 0.5);
                let grown = motion.from[&b].lerp(Rect::FULL, 0.5);
                assert!((mid.x - (grown.x + grown.w)).abs() < 1e-5);
                assert!((mid.w - 0.25).abs() < 1e-5);
            })
            .unwrap();
        cx.refresh().unwrap();
        let sliding = Box::leak(format!("pane-{pane}").into_boxed_str());
        let strip = Box::leak(format!("group-strip-leaving-{pane}").into_boxed_str());
        assert!(
            cx.debug_bounds(sliding).is_some(),
            "{kind:?} is drawn while it slides"
        );
        assert!(cx.debug_bounds(strip).is_some(), "{kind:?} keeps its strip");
        window
            .update(cx, |shell, _, cx| {
                let motion = shell.pane_motion.as_ref().unwrap();
                motion.slide.elapsed(std::time::Duration::from_secs(1));
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| assert!(shell.pane_motion.is_none()))
            .unwrap();
        assert!(cx.debug_bounds(sliding).is_none(), "{kind:?}");
    }
    #[gpui::test]
    fn a_closed_chat_pane_strip_is_gone_on_the_settling_frame(cx: &mut TestAppContext) {
        assert_closed_header_stays_hidden(cx, false);
    }

    #[gpui::test]
    fn a_closed_file_pane_strip_is_gone_on_the_settling_frame(cx: &mut TestAppContext) {
        assert_closed_header_stays_hidden(cx, true);
    }

    fn assert_closed_header_stays_hidden(cx: &mut TestAppContext, file: bool) {
        use std::time::Duration;
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, session, other) = same_project_window(cx);
        // A file is a pane of its own: it closes like a split chat does.
        let closing = window
            .update(cx, |shell, w, cx| {
                shell.open(session, w, cx);
                if file {
                    shell.open_review(
                        crate::review::ReviewTab::File {
                            cwd: "/work/monocode".into(),
                            path: "/tmp/header-close.rs".into(),
                        },
                        w,
                        cx,
                    );
                    let file = shell.workspace.active.unwrap();
                    shell.open(session, w, cx);
                    file
                } else {
                    shell.workspace.place(other, session, Edge::Right);
                    shell.open(session, w, cx);
                    other
                }
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let header = Box::leak(format!("group-strip-{closing}").into_boxed_str());
        let leaving = Box::leak(format!("group-strip-leaving-{closing}").into_boxed_str());
        assert!(visual.debug_bounds(header).is_some());
        visual.update(|_, cx| cx.set_reduce_motion(false));
        window
            .update(visual, |shell, w, cx| {
                shell.close_pane(closing, w, cx);
            })
            .unwrap();

        // Inspect the exact frame that consumes the finished animation. A
        // later refresh would hide a one-frame return of the full header.
        visual
            .update_window(window.into(), |_, w, cx| {
                let root = w.root::<Shell>().flatten().unwrap();
                root.update(cx, |shell, _| {
                    shell
                        .pane_motion
                        .as_ref()
                        .unwrap()
                        .slide
                        .elapsed(Duration::from_secs(1));
                });
                w.refresh();
                w.draw(cx).clear(cx);
            })
            .unwrap();
        assert!(
            visual.debug_bounds(header).is_none() && visual.debug_bounds(leaving).is_none(),
            "the settled frame must already omit the closed pane's strip"
        );
        let transcript = window
            .update(visual, |shell, _, cx| {
                shell.sessions[&session].read(cx).transcript.clone()
            })
            .unwrap();
        let settled = transcript.read_with(visual, |t, _| t.list.viewport_bounds());
        visual
            .update_window(window.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
            .unwrap();
        assert!(visual.debug_bounds(header).is_none() && visual.debug_bounds(leaving).is_none());
        assert_eq!(
            transcript.read_with(visual, |t, _| t.list.viewport_bounds()),
            settled,
            "the transcript must not jump after the closing animation settles"
        );
    }

    #[gpui::test]
    fn a_split_session_starts_with_the_default_access(cx: &mut TestAppContext) {
        let (window, _, b) = window(cx);
        cx.update(|cx| {
            bind_keys(cx);
            cx.set_reduce_motion(true);
            cx.set_global(crate::settings::Preferences::default());
            crate::conversation::remember_access(
                socode_core::agent::AccessMode::from_id("auto"),
                cx,
            );
        });
        window
            .update(cx, |shell, w, cx| {
                shell.open(b, w, cx);
                shell.focus_active(w, cx);
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        for keys in ["cmd-d", "cmd-shift-d"] {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            window
                .update(cx, |shell, _, cx| {
                    let new = shell.workspace.active.unwrap();
                    assert_ne!(new, b, "{keys} opens a new pane");
                    let saved = locked(&shell.store)
                        .unwrap()
                        .agent_settings(new)
                        .unwrap()
                        .expect("the split session saves its settings");
                    assert_eq!(saved.access.id(), "auto", "{keys} keeps the default access");
                    let live = shell.sessions[&new].read(cx).settings.access;
                    assert_eq!(live.id(), "auto", "{keys} shows the default access");
                })
                .unwrap();
        }
    }
    #[gpui::test]
    fn reordered_tabs_slide_into_place_instead_of_jumping(cx: &mut TestAppContext) {
        use gpui::{Modifiers, point};
        let (window, a, b) = same_project_window(cx);
        let (first, second) = window
            .update(cx, |shell, w, cx| {
                if !shell.workspace.group_tabs(a).contains(&b) {
                    assert!(shell.workspace.add_to_group(b, a, None, false));
                }
                shell.open(a, w, cx);
                let tabs = shell.workspace.group_tabs(a);
                (tabs[0], tabs[1])
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let left = cx
            .debug_bounds(Box::leak(format!("group-tab-{first}").into_boxed_str()))
            .unwrap();
        let right = cx
            .debug_bounds(Box::leak(format!("group-tab-{second}").into_boxed_str()))
            .unwrap();
        let slot = (right.left() - left.left()).as_f32();
        let grab = left.center();
        cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            grab + point(px(slot * 0.8), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                // The neighbour makes room by easing toward the vacated slot.
                let shift = shell.strips.shifts[&second];
                assert_eq!(shift.to, -slot);
                assert!(shift.at(shift.start).0 == 0.);
                let (later, _) = shift.at(shift.start + std::time::Duration::from_millis(80));
                assert!(later < 0. && later > -slot);
                assert!(shell.pane_drag.is_none(), "it reorders, it does not split");
            })
            .unwrap();
        cx.simulate_mouse_up(
            grab + point(px(slot * 0.8), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.workspace.group_tabs(a), [second, first]);
                // Released short of its slot, the tab glides the rest of
                // the way rather than snapping there.
                let shift = shell.strips.shifts[&first];
                assert!((shift.from - (-slot * 0.2)).abs() < 2., "{}", shift.from);
                assert_eq!(shift.to, 0.);
                let end = shift.start + std::time::Duration::from_millis(200);
                assert_eq!(shift.at(end), (0., true));
            })
            .unwrap();
    }
    #[gpui::test]
    fn the_terminal_dock_toggles_adds_closes_and_moves(cx: &mut TestAppContext) {
        let (window, _, b) = window(cx);
        cx.update(|cx| {
            bind_keys(cx);
            crate::terminal::bind(cx);
            cx.set_reduce_motion(true);
        });
        window
            .update(cx, |shell, w, cx| {
                shell.workspace.preferences.terminal_placement = "dock".into();
                shell.open(b, w, cx);
                shell.focus_active(w, cx);
            })
            .unwrap();
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("terminal-dock").is_none());
        cx.simulate_keystrokes("cmd-j");
        cx.run_until_parked();
        let project = window
            .update(cx, |shell, w, cx| {
                let project = shell.workspace.project.clone();
                let dock = &shell.workspace.docks[&project];
                assert!(dock.open);
                assert_eq!(dock.terminals.as_slice(), std::slice::from_ref(&project));
                assert_eq!(shell.terminals[&project].len(), 1);
                // The new terminal has the keys.
                assert_eq!(shell.dock_focused(w, cx), Some(0));
                project
            })
            .unwrap();
        let dock = cx.debug_bounds("terminal-dock").unwrap();
        assert!((dock.size.height - px(220.)).abs() < px(2.));
        // ⌘T in the dock opens another terminal, not a session tab.
        let tabs = window.update(cx, |s, _, _| s.workspace.tabs.len()).unwrap();
        cx.simulate_keystrokes("cmd-t");
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                assert_eq!(shell.workspace.tabs.len(), tabs);
                assert_eq!(shell.workspace.docks[&project].terminals.len(), 2);
                assert_eq!(shell.workspace.docks[&project].active, 1);
                assert_eq!(shell.dock_focused(w, cx), Some(1));
            })
            .unwrap();
        assert!(cx.debug_bounds("terminal-tab-1").is_some());
        // ⌘W closes the focused terminal; the session tab stays.
        cx.simulate_keystrokes("cmd-w");
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.workspace.tabs.len(), tabs);
                assert_eq!(shell.workspace.docks[&project].terminals.len(), 1);
                assert_eq!(shell.terminals[&project].len(), 1);
            })
            .unwrap();
        // Docked right, it takes width.
        cx.simulate_resize(gpui::size(px(1000.), px(800.)));
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                shell.workspace.docks.get_mut(&project).unwrap().size = 360.;
                shell.set_dock_side(DockSide::Right, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let dock = cx.debug_bounds("terminal-dock").unwrap();
        assert!((dock.size.width - px(360.)).abs() < px(2.), "{dock:?}");
        // ⌘J hides it and the composer takes the keys back.
        window
            .update(cx, |shell, w, cx| shell.focus_terminal(w, cx))
            .unwrap();
        cx.simulate_keystrokes("cmd-j");
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                assert!(!shell.workspace.docks[&project].open);
                assert_eq!(shell.dock_focused(w, cx), None);
            })
            .unwrap();
        assert!(cx.debug_bounds("terminal-dock").is_none());
    }
    #[gpui::test]
    fn closing_the_last_review_tab_removes_the_pane(cx: &mut TestAppContext) {
        let (window, _, b) = window(cx);
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        let pane = window
            .update(cx, |shell, window, cx| {
                shell.open(b, window, cx);
                shell.open_review(
                    crate::review::ReviewTab::Commit {
                        cwd: "/work/monocode".into(),
                        sha: "abcdef1".into(),
                        short_sha: "abcdef1".into(),
                        subject: "Fix".into(),
                    },
                    window,
                    cx,
                );
                shell.workspace.active.unwrap()
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, w, cx| {
                assert!(shell.reviews.contains_key(&pane));
                assert!(!shell.reviews.contains_key(&b), "no file beside the chat");
                assert_eq!(shell.workspace.reviews[&pane].tabs.len(), 1);
                // The commit's tab is titled by the commit, the chat's by the chat.
                let label = shell.workspace.reviews[&pane].tabs[0].label();
                assert_eq!(shell.tab_face(pane, cx).unwrap().title, label);
                shell.sessions[&b].update(cx, |s, _| s.summary.title = "Fix login".into());
                shell.open(b, w, cx);
                assert_eq!(shell.tab_face(b, cx).unwrap().title, "Fix login");
                let review = shell.reviews[&pane].clone();
                review.update(cx, |r, cx| r.close_active(cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                assert!(!shell.reviews.contains_key(&pane));
                assert!(!shell.workspace.reviews.contains_key(&pane));
                assert!(shell.workspace.tab_of(pane).is_none());
                assert_eq!(shell.workspace.active, Some(b));
                // Rendering again never rebuilds an empty pane.
                assert!(shell.review_for(pane, cx).is_none());
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert!(!shell.reviews.contains_key(&pane))
            })
            .unwrap();
    }
    #[gpui::test]
    fn closing_and_reopening_tabs_preserves_busy_session_draft_and_history(
        cx: &mut TestAppContext,
    ) {
        let (window, a, b) = window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.sessions[&b].update(cx, |v, cx| {
                    v.busy = true;
                    v.input.update(cx, |i, cx| {
                        i.replace_text_in_range(None, "A retained draft 🙂", w, cx)
                    });
                });
                shell.close(b, w, cx);
                assert_eq!(shell.workspace.active, None);
                assert_eq!(shell.workspace.project, "/work/monocode");
                assert!(shell.sessions[&b].read(cx).busy);
                shell.open(a, w, cx);
                shell.open(b, w, cx);
                assert_eq!(shell.workspace.active, Some(b));
                assert_eq!(
                    shell.sessions[&b].read(cx).input.read(cx).content.as_ref(),
                    "A retained draft 🙂"
                );
                shell.close(a, w, cx);
                shell.close(b, w, cx);
                assert!(shell.workspace.tabs.is_empty());
                assert!(shell.workspace.active.is_none());
                assert_eq!(shell.sessions.len(), 2);
                shell.open(b, w, cx);
                assert_eq!(shell.workspace.tabs, vec![b]);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, cx| {
                let saved = locked(&shell.store).unwrap().ui_state().unwrap().unwrap();
                let saved: Workspace = serde_json::from_str(&saved).unwrap();
                assert_eq!(saved.tabs, vec![b]);
                assert_eq!(
                    shell.sessions[&a]
                        .read(cx)
                        .transcript
                        .read(cx)
                        .list
                        .item_count(),
                    4,
                    "reopening a closed session must load its receipt, answer, actions and footer"
                );
            })
            .unwrap();
    }
    #[gpui::test]
    fn typing_and_streaming_do_not_rebuild_the_sidebar(cx: &mut TestAppContext) {
        let (window, _, b) = window(cx);
        let root = window.root(cx).unwrap();
        // The project rail's tree lists the sessions.
        let sidebar = root.read_with(cx, |s, _| s.projects_frame.clone());
        let before = sidebar.read_with(cx, |v, _| v.renders);
        assert!(
            before > 0,
            "the cached project rail must have actually rendered"
        );
        window
            .update(cx, |shell, w, cx| {
                shell.sessions[&b].update(cx, |v, cx| {
                    v.input.update(cx, |i, cx| {
                        i.replace_text_in_range(None, "Local keystrokes", w, cx)
                    });
                    v.transcript.update(cx, |t, cx| {
                        t.patch(
                            0,
                            vec![socode_core::transcript::Row {
                                role: "assistant".into(),
                                text: "Streaming output".into(),
                                first: true,
                                sent_at: None,
                            }],
                            cx,
                        )
                    });
                    cx.notify();
                })
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        assert_eq!(
            sidebar.read_with(cx, |v, _| v.renders),
            before,
            "chat changes must reuse the project rail"
        );
    }
}
