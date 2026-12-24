//! Sidebar.tsx's inset `RightPanel`: the project tools beside the card, with
//! reorderable Explorer / Changes / History tabs in the title bar, and a
//! trailing Terminal tab when the terminal lives in the panel.
use crate::{
    changes::Changes,
    explorer::Explorer,
    git_status::{GitChanged, ProjectGit},
    history::History,
    project_tabs::{TabLabel, TabReveal, tab_button},
    theme::*,
};
use gpui::{
    AnyElement, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, FontFeatures,
    FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Role, SharedString,
    Stateful, StyleRefinement, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub(crate) const WIDTH_MIN: f32 = 220.;
pub(crate) const WIDTH_MAX: f32 = 640.;
pub(crate) const WIDTH_DEFAULT: f32 = 288.;
/// `count` 26px icon tabs, one unfolded label with 4px extra padding, and the gaps.
pub(crate) fn tabs_width(count: usize) -> f32 {
    tab_icons_width(count) + 64. + 4.
}
pub(crate) fn tab_icons_width(count: usize) -> f32 {
    count as f32 * 26. + count.saturating_sub(1) as f32 * 2.
}

pub(crate) fn tab_label_width(width: f32, count: usize) -> f32 {
    // The selected tab adds 2px of padding per side. Below 30px there is
    // insufficient room for a useful abbreviated label and its 6px gap.
    let available = (width - tab_icons_width(count) - 4.).max(0.);
    if available < 30. { 0. } else { available }
}

// Separators inside the inset card use its 4% hairline; dark selection is 10%.
pub(crate) fn stroke() -> Hsla {
    content(0.04)
}
pub(crate) fn selection() -> Hsla {
    content(0.1)
}
pub(crate) const DIFF_ADD: u32 = 0x6ee7b7;
pub(crate) const DIFF_DEL: u32 = 0xfda4af;
// Tailwind v4.
pub(crate) const AMBER_400: u32 = 0xffb900;
pub(crate) const BLUE_400: u32 = 0x51a2ff;
pub(crate) const RED_400: u32 = 0xff6467;
/// `--color-background-base` in the default dark theme, hsl(240 0% 9%).
pub(crate) const BACKGROUND_BASE: u32 = 0x171717;

pub(crate) fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum RightTab {
    /// The panel's retired Terminal tab was saved as "terminal".
    #[default]
    #[serde(alias = "terminal")]
    Files,
    Changes,
    Graph,
    /// The project's worktrees and where each stands against its base.
    Worktrees,
    /// A tab a code feature added (`code_shell::panel_tabs`), by its id. It
    /// is there only while the feature shows it, so it is never saved as
    /// the open tab.
    #[serde(skip)]
    Extra(ExtraTab),
}
/// The id of a tab a code feature added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ExtraTab(pub(crate) &'static str);
/// A feature's tab is saved as Explorer, which is what a restart shows in
/// its place; the strip's own order is kept by key in the workspace.
impl Serialize for RightTab {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Files | Self::Extra(_) => "files",
            Self::Changes => "changes",
            Self::Graph => "graph",
            Self::Worktrees => "worktrees",
        })
    }
}
impl RightTab {
    fn label(self) -> &'static str {
        match self {
            Self::Files => "Explorer",
            Self::Changes => "Changes",
            Self::Graph => "History",
            Self::Worktrees => "Worktrees",
            Self::Extra(tab) => tab.0,
        }
    }
    /// The name the strip's saved order knows the tab by.
    fn key(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Changes => "changes",
            Self::Graph => "graph",
            Self::Worktrees => "worktrees",
            Self::Extra(tab) => tab.0,
        }
    }
    /// loadRightPanelTabOrder: unique known tabs, the missing ones appended.
    /// Changes has no tab; the title bar's diff stat opens it.
    pub(crate) fn normalize(order: &[RightTab]) -> Vec<RightTab> {
        let mut out = Vec::new();
        for tab in order
            .iter()
            .chain(&[Self::Files, Self::Graph, Self::Worktrees])
        {
            if !matches!(tab, Self::Changes | Self::Extra(_)) && !out.contains(tab) {
                out.push(*tab);
            }
        }
        out
    }
}

pub(crate) enum PanelEvent {
    Tab(RightTab),
    /// The built-in tabs' new order.
    Reordered(Vec<RightTab>),
    /// The whole strip's new order by key, feature tabs included.
    Strip(Vec<String>),
    /// The built-in tabs the strip's menu took out.
    Hidden(Vec<RightTab>),
}

/// Tool headers share the open-file tab bar's height and bottom rule.
pub(crate) fn pane_header(id: &'static str, label: &'static str) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Toolbar)
        .aria_label(label)
        .h(px(PANE_HEADER_HEIGHT))
        .flex_shrink_0()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .border_b_1()
        .border_color(stroke())
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(content(0.85))
}

/// GitChangesPanel's `IconAction`: a 20px square, ink at 55%.
pub(crate) fn icon_action(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    path: &'static str,
    enabled: bool,
) -> Stateful<gpui::Div> {
    icon_action_tinted(id, label, path, enabled, None)
}
/// [`icon_action`] whose icon keeps the colour `tint`, under the pointer
/// too: a run or debug control.
pub(crate) fn icon_action_tinted(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    path: &'static str,
    enabled: bool,
    tint: Option<gpui::Hsla>,
) -> Stateful<gpui::Div> {
    let id = id.into();
    let group: SharedString = format!("icon-action-{id:?}").into();
    let hover_ink = tint.unwrap_or(content(1.));
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.into())
        .group(group.clone())
        .size(px(20.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .when(!enabled, |d| d.opacity(0.4))
        .when(enabled, |d| d.hover(|s| s.bg(content(0.1))))
        .child(
            icon(path, 14.)
                .text_color(tint.unwrap_or(content(0.55)))
                .when(enabled, |i| {
                    i.group_hover(group, |s| s.text_color(hover_ink))
                }),
        )
}

/// The `animate-spin` Loader.
pub(crate) fn spinner(id: impl Into<gpui::ElementId>, path: &'static str, side: f32) -> AnyElement {
    use gpui::{Transformation, percentage};
    crate::pulse::looping(
        id,
        std::time::Duration::from_secs(1),
        crate::pulse::Rate::Smooth,
        move |delta| {
            icon(path, side).with_transformation(Transformation::rotate(percentage(delta)))
        },
    )
    .into_any_element()
}

pub(crate) fn format_integer(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if value < 0 { format!("-{out}") } else { out }
}

pub(crate) fn diff_stat_width(stats: Option<&socode_core::scm::DiffStats>) -> f32 {
    let added = format_integer(stats.map_or(0, |s| s.additions.max(0)));
    let deleted = format_integer(stats.map_or(0, |s| s.deletions.max(0)));
    // Tabular digits at 10px, the signs, a 6px gap and 6px padding per side.
    (added.len() + deleted.len() + 2) as f32 * 6.5 + 18.
}

/// Fit the complete diff label together so one number cannot push the other
/// outside its slot. Callers include any gap that scales with their text.
pub(crate) fn diff_stat_scale(available: f32, natural: f32) -> f32 {
    (available.max(0.) / natural.max(f32::EPSILON)).clamp(0.1, 1.)
}

pub(crate) fn diff_stat(
    stats: Option<&socode_core::scm::DiffStats>,
    width: f32,
) -> Stateful<gpui::Div> {
    let added = format_integer(stats.map_or(0, |s| s.additions.max(0)));
    let deleted = format_integer(stats.map_or(0, |s| s.deletions.max(0)));
    let label = format!("Open Changes: {added} lines added, {deleted} lines deleted");
    let scale = diff_stat_scale(width - 18., diff_stat_width(stats) - 18.);
    div()
        .id("project-diff-stat")
        .debug_selector(|| "project-diff-stat".into())
        .role(Role::Button)
        .aria_label(label.clone())
        .tooltip(tip(label))
        .w(px(width))
        .h(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(6.))
        .px_1p5()
        .rounded_md()
        .whitespace_nowrap()
        .text_size(px(10. * scale))
        .font_weight(FontWeight::MEDIUM)
        .font_features(tabular())
        .child(
            div()
                .text_color(gpui::rgb(DIFF_ADD))
                .child(format!("+{added}")),
        )
        .child(
            div()
                .text_color(gpui::rgb(DIFF_DEL))
                .child(format!("-{deleted}")),
        )
}

struct TabDrag {
    tab: RightTab,
    origin: Pixels,
    offset: Pixels,
    active: bool,
}

/// The title-bar strip observes the panel so selection and drag motion
/// repaint independently of the cached pane and session tabs.
pub(crate) struct ProjectTabs {
    panel: WeakEntity<RightPanel>,
    _subscription: Subscription,
}

impl Render for ProjectTabs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.panel
            .update(cx, |panel, cx| panel.tab_strip(window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

pub(crate) struct RightPanel {
    pub tabs: Entity<ProjectTabs>,
    pub explorer: Entity<Explorer>,
    pub changes: Entity<Changes>,
    pub history: Entity<History>,
    pub worktrees: Entity<crate::worktrees_pane::WorktreesPane>,
    focus: FocusHandle,
    tab: RightTab,
    order: Vec<RightTab>,
    shown: bool,
    sidebar_tab: Option<RightTab>,
    /// Classic reserves the title bar's height; rounded content starts at
    /// the card's top edge, below the window-wide title bar.
    top_inset: f32,
    tab_width: f32,
    drag: Option<TabDrag>,
    reveal: Option<TabReveal>,
    skip_click: bool,
    tab_bounds: Vec<crate::popover::AnchorSlot>,
    /// The tabs code features are showing, in `order` by their ids.
    extras: Vec<crate::code_shell::panel_tabs::PanelTab>,
    /// The strip's last saved order by key, for placing a tab that returns.
    strip: Vec<String>,
    /// The built-in tabs taken out of the strip from its menu. Never Explorer,
    /// which is what the panel falls back to.
    hidden: Vec<RightTab>,
    /// The strip's right-click menu of the tabs it can show.
    strip_menu: Option<StripMenu>,
    _subscriptions: Vec<Subscription>,
}
struct StripMenu {
    at: gpui::Point<Pixels>,
    menu: Entity<crate::popover::Menu>,
    _events: Subscription,
}
impl EventEmitter<PanelEvent> for RightPanel {}
impl Focusable for RightPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl RightPanel {
    pub(crate) fn new(
        git: Entity<ProjectGit>,
        tab: RightTab,
        order: Vec<RightTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let explorer = cx.new(|cx| Explorer::new(git.clone(), window, cx));
        let changes = cx.new(|cx| {
            let mut changes = Changes::new(git.clone(), window, cx);
            changes.overlays_in_shell = true;
            changes.offers_all_projects = true;
            changes
        });
        let history = cx.new(|cx| History::new(git.clone(), window, cx));
        let worktrees = cx.new(|cx| crate::worktrees_pane::WorktreesPane::new(git.clone(), cx));
        let subscriptions = vec![
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.subscribe(&git, |_, _, _: &GitChanged, cx| cx.notify()),
            crate::code_shell::panel_tabs::observe(cx, |this: &mut Self, cx| this.sync_extras(cx)),
        ];
        let panel = cx.entity();
        let tabs = cx.new(|cx| ProjectTabs {
            panel: panel.downgrade(),
            _subscription: cx.observe(&panel, |_, _, cx| cx.notify()),
        });
        Self {
            tabs,
            focus: cx.focus_handle(),
            explorer,
            changes,
            history,
            worktrees,
            tab,
            order: RightTab::normalize(&order),
            shown: false,
            sidebar_tab: None,
            top_inset: 0.,
            tab_width: tabs_width(4),
            drag: None,
            reveal: None,
            skip_click: false,
            tab_bounds: (0..5).map(|_| Default::default()).collect(),
            extras: Vec::new(),
            strip: Vec::new(),
            hidden: Vec::new(),
            strip_menu: None,
            _subscriptions: subscriptions,
        }
    }
    /// The strip's saved order, then the feature tabs already showing.
    pub(crate) fn set_strip(&mut self, strip: Vec<String>, cx: &mut Context<Self>) {
        self.strip = strip;
        self.sync_extras(cx);
    }
    /// The feature tabs in strip order, as the title bar's corner tabs list
    /// them: element id, label, icon and tab.
    pub(crate) fn extra_tabs(&self) -> Vec<(&'static str, &'static str, &'static str, RightTab)> {
        (self.order.iter())
            .filter_map(|tab| {
                let extra = self.extra(*tab)?;
                Some((extra.id, extra.title, extra.icon, *tab))
            })
            .collect()
    }
    fn extra(&self, tab: RightTab) -> Option<&crate::code_shell::panel_tabs::PanelTab> {
        match tab {
            RightTab::Extra(tab) => self.extras.iter().find(|extra| extra.id == tab.0),
            _ => None,
        }
    }
    /// Follows the tabs code features are showing: one that went leaves the
    /// strip (and Explorer takes over if it was open), a new one goes where
    /// it was last dragged to, else to the end.
    fn sync_extras(&mut self, cx: &mut Context<Self>) {
        self.extras = crate::code_shell::panel_tabs::tabs(cx);
        let shown = |tab: &RightTab| match tab {
            RightTab::Extra(tab) => self.extras.iter().any(|extra| extra.id == tab.0),
            _ => true,
        };
        let mut order: Vec<RightTab> = self.order.iter().copied().filter(shown).collect();
        for extra in &self.extras {
            let tab = RightTab::Extra(ExtraTab(extra.id));
            if order.contains(&tab) {
                continue;
            }
            // After the nearest tab before it in the saved strip that is here.
            let at = match self.strip.iter().position(|key| key == extra.id) {
                Some(saved) => (self.strip[..saved].iter().rev())
                    .find_map(|key| order.iter().position(|tab| tab.key() == key))
                    .map_or(0, |ix| ix + 1),
                None => order.len(),
            };
            order.insert(at, tab);
        }
        self.order = order;
        let count = self.order.len() + 1;
        if self.tab_bounds.len() < count {
            self.tab_bounds.resize_with(count, Default::default);
        }
        if !shown(&self.tab) {
            self.select(RightTab::Files, cx);
        }
        cx.notify();
    }
    /// A right click on the tab strip, the title bar's corner tabs or the
    /// empty bar beside them: every tab the strip can show, the ones in it
    /// checked. The panel draws the menu itself, so it shows whichever strip
    /// the shell is drawing.
    pub(crate) fn open_strip_menu(
        &mut self,
        at: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::popover::{Menu, MenuAction, MenuEvent, MenuItem};
        let scratches = crate::scratches::tab_shown(cx);
        let mut items = vec![
            MenuItem::Header("Panel tabs".into()),
            // The panel falls back to Explorer, so it stays.
            MenuAction::new("files", RightTab::Files.label())
                .checked(true)
                .disabled(true)
                .into(),
        ];
        for tab in [RightTab::Graph, RightTab::Worktrees] {
            items.push(
                MenuAction::new(tab.key(), tab.label())
                    .checked(self.shows(tab))
                    .into(),
            );
        }
        if let Some(shown) = scratches {
            items.push(
                MenuAction::new("scratches", "Scratches")
                    .checked(shown)
                    .into(),
            );
        }
        let menu = cx.new(|cx| Menu::new("Panel tabs", items, window, cx));
        let events = cx.subscribe(&menu, move |this, _, event: &MenuEvent, cx| {
            if this.strip_menu.take().is_none() {
                return;
            }
            if let MenuEvent::Picked(id, _) = event {
                match id.as_ref() {
                    "scratches" => {
                        let shown = scratches.unwrap_or(false);
                        // The registry tells this panel in turn; not from
                        // inside it.
                        cx.defer(move |cx| crate::scratches::set_tab_shown(!shown, cx));
                    }
                    key => {
                        let picked = [RightTab::Graph, RightTab::Worktrees]
                            .into_iter()
                            .find(|tab| tab.key() == key);
                        if let Some(tab) = picked {
                            this.set_tab_hidden(tab, this.shows(tab), cx);
                        }
                    }
                }
            }
            cx.notify();
        });
        self.strip_menu = Some(StripMenu {
            at,
            menu,
            _events: events,
        });
        cx.notify();
    }
    fn strip_menu(&self, cx: &App) -> Option<AnyElement> {
        let open = self.strip_menu.as_ref()?;
        Some(
            crate::popover::menu_popover(&open.menu, crate::popover::Anchor::Point(open.at), cx)
                .into_any_element(),
        )
    }
    /// Closes a feature's tab that allows it, the way the feature would.
    pub(crate) fn close_extra(&mut self, tab: RightTab, cx: &mut Context<Self>) {
        if let Some(extra) = self.extra(tab).filter(|extra| extra.closable) {
            let id = extra.id;
            // The registry tells this panel in turn; not from inside it.
            cx.defer(move |cx| crate::code_shell::panel_tabs::remove(id, cx));
        }
    }
    pub(crate) fn tab(&self) -> RightTab {
        self.tab
    }
    /// The tabs in strip order.
    pub(crate) fn tabs(&self) -> Vec<RightTab> {
        (self.order.iter().copied())
            .filter(|tab| self.shows(*tab))
            .collect()
    }
    /// Whether the tab is in the strip, not taken out from its menu.
    pub(crate) fn shows(&self, tab: RightTab) -> bool {
        !self.hidden.contains(&tab)
    }
    /// The tabs taken out when the workspace was saved.
    pub(crate) fn set_hidden_tabs(&mut self, hidden: Vec<RightTab>, cx: &mut Context<Self>) {
        self.hidden = (hidden.into_iter())
            .filter(|tab| matches!(tab, RightTab::Graph | RightTab::Worktrees))
            .collect();
        if !self.shows(self.tab) {
            self.select(RightTab::Files, cx);
        }
        cx.notify();
    }
    fn set_tab_hidden(&mut self, tab: RightTab, hidden: bool, cx: &mut Context<Self>) {
        if hidden == !self.shows(tab) || !matches!(tab, RightTab::Graph | RightTab::Worktrees) {
            return;
        }
        if hidden {
            self.hidden.push(tab);
            if self.tab == tab {
                self.select(RightTab::Files, cx);
            }
        } else {
            self.hidden.retain(|known| *known != tab);
        }
        cx.emit(PanelEvent::Hidden(self.hidden.clone()));
        cx.notify();
    }
    pub(crate) fn set_show_excluded(&mut self, show: bool, cx: &mut Context<Self>) {
        self.explorer
            .update(cx, |explorer, cx| explorer.set_show_excluded(show, cx));
    }
    pub(crate) fn set_top_inset(&mut self, height: f32, cx: &mut Context<Self>) {
        if self.top_inset != height {
            self.top_inset = height;
            cx.notify();
        }
    }
    pub(crate) fn set_tab_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.tab_width != width {
            self.tab_width = width;
            cx.notify();
        }
    }
    /// The panes read and poll only while their tab is on screen.
    pub(crate) fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.shown == shown {
            return;
        }
        self.shown = shown;
        self.sync_panes(cx);
    }
    pub(crate) fn select(&mut self, tab: RightTab, cx: &mut Context<Self>) {
        // A tab a feature asks for comes back into the strip.
        self.set_tab_hidden(tab, false, cx);
        if self.tab != tab {
            self.reveal = Some(TabReveal::new(tab, self.tab));
        }
        self.tab = tab;
        self.sync_panes(cx);
        cx.emit(PanelEvent::Tab(tab));
        cx.notify();
    }
    pub(crate) fn set_sidebar_tab(&mut self, tab: Option<RightTab>, cx: &mut Context<Self>) {
        if self.sidebar_tab != tab {
            self.sidebar_tab = tab;
            self.sync_panes(cx);
        }
    }
    fn sync_panes(&mut self, cx: &mut Context<Self>) {
        let (shown, tab) = match self.sidebar_tab {
            Some(tab) => (true, tab),
            None => (self.shown, self.tab),
        };
        self.explorer.update(cx, |e, cx| {
            e.set_enabled(shown && tab == RightTab::Files, cx)
        });
        self.changes.update(cx, |c, cx| {
            c.set_enabled(shown && tab == RightTab::Changes, cx)
        });
        self.history.update(cx, |h, cx| {
            h.set_enabled(shown && tab == RightTab::Graph, cx)
        });
        self.worktrees.update(cx, |w, cx| {
            w.set_enabled(shown && tab == RightTab::Worktrees, cx)
        });
    }
    pub(crate) fn focus_pane(&self, window: &mut Window, cx: &mut App) {
        let focus = match (self.shown, self.tab) {
            (true, RightTab::Files) => self.explorer.focus_handle(cx),
            (true, RightTab::Graph) => self.history.focus_handle(cx),
            (true, RightTab::Worktrees) => self.worktrees.focus_handle(cx),
            (true, tab @ RightTab::Extra(_)) => (self.extra(tab))
                .and_then(|extra| extra.focus.clone())
                .unwrap_or_else(|| self.focus.clone()),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }
    pub(crate) fn finish_opening(&self, window: &mut Window, cx: &mut App) {
        if self.focus.is_focused(window) {
            self.focus_pane(window, cx);
        }
    }

    fn start_drag(&mut self, tab: RightTab, event: &MouseDownEvent) {
        self.drag = Some(TabDrag {
            tab,
            origin: event.position.x,
            offset: px(0.),
            active: false,
        });
    }
    fn move_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let tabs = self.tabs();
        let Some(drag) = &mut self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_drag(cx);
            return;
        }
        drag.offset = event.position.x - drag.origin;
        if !drag.active && drag.offset.abs() < px(4.) {
            return;
        }
        drag.active = true;
        // Swap with a neighbour once the dragged tab's centre crosses its centre.
        let Some(from) = tabs.iter().position(|t| *t == drag.tab) else {
            return;
        };
        let bounds: Vec<Option<Bounds<Pixels>>> = tabs
            .iter()
            .zip(&self.tab_bounds)
            .map(|(_, slot)| slot.get())
            .collect();
        if let Some(Some(own)) = bounds.get(from) {
            let centre = own.center().x + drag.offset;
            let target = bounds
                .iter()
                .enumerate()
                .filter(|(ix, _)| *ix != from)
                .find(|(ix, b)| {
                    b.is_some_and(|b| {
                        if *ix > from {
                            centre > b.center().x
                        } else {
                            centre < b.center().x
                        }
                    })
                })
                .map(|(ix, _)| ix);
            if let Some(to) = target
                && let Some(Some(other)) = bounds.get(to)
            {
                // A selected tab includes its label, so moving right crosses
                // the other tabs' widths rather than the selected tab's width.
                let shift = if to > from {
                    other.right() - own.right()
                } else {
                    other.left() - own.left()
                };
                let (a, b) = (
                    self.order.iter().position(|t| *t == tabs[from]),
                    self.order.iter().position(|t| *t == tabs[to]),
                );
                if let (Some(a), Some(b)) = (a, b) {
                    self.order.swap(a, b);
                }
                drag.origin += shift;
                drag.offset -= shift;
            }
        }
        cx.notify();
    }
    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.drag.take()
            && drag.active
        {
            self.skip_click = true;
            self.strip = self.order.iter().map(|tab| tab.key().to_owned()).collect();
            cx.emit(PanelEvent::Reordered(RightTab::normalize(&self.order)));
            cx.emit(PanelEvent::Strip(self.strip.clone()));
            cx.notify();
        }
    }

    fn tab_strip(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let progress = self
            .reveal
            .as_ref()
            .and_then(|reveal| reveal.progress(self.tab, window, cx));
        let dragging = self
            .drag
            .as_ref()
            .filter(|d| d.active)
            .map(|d| (d.tab, d.offset));
        let count = self.tabs().len();
        let tabs: Vec<AnyElement> = self
            .tabs()
            .into_iter()
            .enumerate()
            .map(|(ix, tab)| {
                let active = self.tab == tab;
                let (id, path, label) = match tab {
                    RightTab::Files => ("right-panel-tab-Explorer", "file-script", tab.label()),
                    RightTab::Changes => ("right-panel-tab-Changes", "git-branch", tab.label()),
                    RightTab::Graph => ("right-panel-tab-History", "clock", tab.label()),
                    RightTab::Worktrees => ("right-panel-tab-Worktrees", "layers-01", tab.label()),
                    RightTab::Extra(ExtraTab(id)) => match self.extra(tab) {
                        Some(extra) => (id, extra.icon, extra.title),
                        None => (id, "file-script", tab.label()),
                    },
                };
                let unfolded = match progress {
                    Some((_, p)) if active => p,
                    Some((closing, p)) if tab == closing => 1. - p,
                    _ if active => 1.,
                    _ => 0.,
                };
                let shift = dragging.filter(|(t, _)| *t == tab).map(|(_, o)| o);
                div()
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .items_stretch()
                    // Keep the measured slot still while its button follows
                    // the pointer; drag offsets are relative to the slot.
                    .child(self.tab_bounds[ix].probe())
                    .child(
                        tab_button(
                            id,
                            TabLabel::from(label).max_width(tab_label_width(self.tab_width, count)),
                            path,
                            active,
                            false,
                            unfolded,
                            window,
                        )
                        .relative()
                        .when_some(shift, |d, o| d.left(o))
                        .when(!active && shift.is_some(), |d| {
                            d.opacity(1.).text_color(content(1.))
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, _| {
                                this.start_drag(tab, event)
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |this, _, _, cx| this.close_extra(tab, cx)),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if std::mem::take(&mut this.skip_click) {
                                    return;
                                }
                                this.select(tab, cx);
                                this.focus_pane(window, cx);
                            },
                        )),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .id("right-panel-tabs")
            .debug_selector(|| "right-panel-tabs".into())
            .role(Role::TabList)
            .aria_label("Project")
            .h(px(TITLE_BAR_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .on_mouse_move(
                cx.listener(|this, event: &MouseMoveEvent, _, cx| this.move_drag(event, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_drag(cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    // The press must not move the focus the menu just took.
                    window.prevent_default();
                    cx.stop_propagation();
                    this.open_strip_menu(event.position, window, cx)
                }),
            )
            .children(tabs)
            .into_any_element()
    }
}

impl Render for RightPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.strip_menu(cx);
        let pane: AnyElement = match self.tab {
            RightTab::Files => self
                .explorer
                .clone()
                .cached(StyleRefinement::default().flex_1().min_h_0().w_full())
                .into_any_element(),
            RightTab::Changes => self
                .changes
                .clone()
                .cached(StyleRefinement::default().flex_1().min_h_0().w_full())
                .into_any_element(),
            RightTab::Graph => self
                .history
                .clone()
                .cached(StyleRefinement::default().flex_1().min_h_0().w_full())
                .into_any_element(),
            RightTab::Worktrees => self
                .worktrees
                .clone()
                .cached(StyleRefinement::default().flex_1().min_h_0().w_full())
                .into_any_element(),
            tab @ RightTab::Extra(_) => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .children(self.extra(tab).map(|extra| extra.view.clone()))
                .into_any_element(),
        };
        div()
            .id("right-panel")
            .track_focus(&self.focus)
            .role(Role::Group)
            .aria_label("Project tools")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .when(self.top_inset > 0., |d| {
                d.child(
                    div()
                        .h(px(self.top_inset))
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(stroke()),
                )
            })
            .child(pane)
            .children(menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tab_order_keeps_known_tabs_once() {
        assert_eq!(
            RightTab::normalize(&[RightTab::Graph, RightTab::Graph]),
            [RightTab::Graph, RightTab::Files, RightTab::Worktrees]
        );
        assert_eq!(
            RightTab::normalize(&[RightTab::Changes, RightTab::Graph]),
            [RightTab::Graph, RightTab::Files, RightTab::Worktrees]
        );
        assert_eq!(format_integer(1234567), "1,234,567");
        assert_eq!(format_integer(12), "12");
    }
}
