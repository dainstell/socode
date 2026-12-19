//! The "My sprint" panel (docs/native/sprint-board.md): a tab of the right
//! panel in Dev mode listing the signed-in user's cards in the active
//! sprint of the project's board, grouped by lane in the board's order.
//! Each row has Start (Continue when a chat works on the card); a click
//! opens the card's sheet (`card_detail::CardDetail`, on its own) in the
//! panel, with a way back.
//!
//! It loads like the board (`super::fetch`: the cache at once, then
//! monday.com through the cache's freshness rules) and polls on the same
//! clock, every minute while its tab is in front and every five minutes
//! otherwise. It never lists the account's boards: without a binding or a
//! picked board it says so and offers the board.
use super::{
    Loaded, OFF_SCREEN, ON_SCREEN, POLL, Request,
    card_detail::{self, CardDetail},
    fetch,
    header::button,
    model::{self, LaneLayout, SprintPrefs},
    today,
};
use crate::{monday_color::swatch, theme::*};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    Role, SharedString, Subscription, Task, Window, div, prelude::*, px,
};
use socode_core::integrations::{
    Account, Provider, TrackerError,
    sprint::{Card, Sprint, SprintBoard, SprintView},
    start::CardLinks,
};
use std::{path::PathBuf, time::Instant};

/// The panel's id in the right panel's strip (`code_shell::panel_tabs`).
pub(crate) const TAB: &str = "sprint-mine";

pub(crate) enum Event {
    /// Start work on a card, or continue it (`Shell::start_sprint_card`).
    StartCard { item_id: String, board_id: String },
    /// Show the whole board (to pick one when the project has none).
    OpenBoard,
    /// Open Settings → Integrations to connect monday.com.
    OpenIntegrations,
    /// The panel's own hide button.
    Hide,
}

/// The card sheet open in the panel.
struct Detail {
    view: Entity<CardDetail>,
    _events: Subscription,
}

pub(crate) struct MySprint {
    focus: FocusHandle,
    data_dir: Option<PathBuf>,
    project: Option<PathBuf>,
    prefs: SprintPrefs,
    /// A fetch has answered for this project.
    resolved: bool,
    /// The project has a binding or a picked board.
    has_board: bool,
    /// The tracker the board comes from.
    provider: Provider,
    /// The binding's board, which the board keys its lane layout by.
    board_key: Option<String>,
    /// `set_project` has been called once.
    started: bool,
    account: Option<Account>,
    connected: Option<bool>,
    data: Option<SprintView>,
    no_sprints: bool,
    error: Option<String>,
    links: CardLinks,
    loading: bool,
    pub(crate) visible: bool,
    last_refresh: Option<Instant>,
    generation: u64,
    detail: Option<Detail>,
    fetch: Option<Task<()>>,
    cache_fetch: Option<Task<()>>,
    _poll: Task<()>,
}

impl EventEmitter<Event> for MySprint {}

impl Focusable for MySprint {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The lanes holding `me`'s cards, in the order the board shows its lanes
/// (`layout`, else monday's), each with those cards.
pub(crate) fn my_lanes<'a>(
    board: &'a SprintBoard,
    layout: &LaneLayout,
    me: &str,
) -> Vec<(usize, Vec<&'a Card>)> {
    layout
        .arrange(&board.lanes)
        .into_iter()
        .filter_map(|ix| {
            let cards: Vec<&Card> = (board.lanes[ix].cards.iter())
                .filter(|card| card.people_ids.iter().any(|id| id == me))
                .collect();
            (!cards.is_empty()).then_some((ix, cards))
        })
        .collect()
}

impl MySprint {
    pub(crate) fn new(
        prefs: SprintPrefs,
        data_dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let alive = this.update(cx, |this, cx| {
                    let interval = if this.visible { ON_SCREEN } else { OFF_SCREEN };
                    let due = this.last_refresh.is_some_and(|at| at.elapsed() >= interval);
                    if due && !this.loading {
                        this.reload(false, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        Self {
            focus: cx.focus_handle(),
            data_dir,
            project: None,
            prefs,
            resolved: false,
            has_board: false,
            provider: super::FALLBACK_PROVIDER,
            board_key: None,
            started: false,
            account: None,
            connected: None,
            data: None,
            no_sprints: false,
            error: None,
            links: CardLinks::default(),
            loading: false,
            visible: false,
            last_refresh: None,
            generation: 0,
            detail: None,
            fetch: None,
            cache_fetch: None,
            _poll: poll,
        }
    }

    /// Follows the project in front; the same one again changes nothing.
    pub(crate) fn set_project(&mut self, project: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.started && self.project == project {
            return;
        }
        self.started = true;
        self.project = project;
        self.resolved = false;
        self.has_board = false;
        self.data = None;
        self.no_sprints = false;
        self.error = None;
        self.detail = None;
        self.reload(false, cx);
        self.load_cached(cx);
        cx.notify();
    }

    /// The board's saved choices: a board picked for the project, the
    /// lanes' order.
    pub(crate) fn set_prefs(&mut self, prefs: SprintPrefs, cx: &mut Context<Self>) {
        if self.prefs == prefs {
            return;
        }
        let picked_changed = self.prefs.boards != prefs.boards;
        self.prefs = prefs;
        if picked_changed {
            self.reload(false, cx);
        }
        cx.notify();
    }

    /// Whether the panel's tab is on screen. Coming back after a while
    /// refreshes it.
    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible
            && self
                .last_refresh
                .is_some_and(|at| at.elapsed() >= ON_SCREEN)
            && !self.loading
        {
            self.reload(false, cx);
        }
    }

    /// Asks monday.com now (⌘R on the board, "Sprint: Refresh").
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.reload(true, cx);
    }

    /// Reads the card links again (a start recorded one).
    pub(crate) fn refresh_links(&mut self, cx: &mut Context<Self>) {
        if !self.loading {
            self.reload(false, cx);
        }
    }

    /// Card `id` and the sprint, for the Start dialog.
    pub(crate) fn start_seed(&self, id: &str) -> Option<(Card, Option<Sprint>)> {
        let data = self.data.as_ref()?;
        let card = data.board.card(id)?.clone();
        Some((card, data.board.sprint.clone()))
    }

    /// The signed-in user's cards shown, in order.
    pub(crate) fn my_cards(&self) -> Vec<&Card> {
        let (Some(data), Some(me)) = (&self.data, self.me()) else {
            return Vec::new();
        };
        my_lanes(&data.board, &self.layout(), me)
            .into_iter()
            .flat_map(|(_, cards)| cards)
            .collect()
    }

    /// Points the panel at a data folder (tests have no store folder).
    #[cfg(test)]
    pub(crate) fn set_context(
        &mut self,
        data_dir: PathBuf,
        project: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.data_dir = Some(data_dir);
        self.started = false;
        self.set_project(project, cx);
    }

    #[cfg(test)]
    pub(crate) fn detail_item(&self, cx: &App) -> Option<String> {
        (self.detail.as_ref()).map(|d| d.view.read(cx).item_id().to_owned())
    }

    fn me(&self) -> Option<&str> {
        self.account.as_ref().map(|a| a.id.as_str())
    }

    /// The lanes' order as the board shows them (`SprintBoardView::layout`).
    fn layout(&self) -> LaneLayout {
        (self.board_key.clone())
            .or_else(|| self.data.as_ref().map(|d| d.board.board_id.clone()))
            .and_then(|key| self.prefs.lanes.get(&key).cloned())
            .unwrap_or_default()
    }

    fn request(&self, dir: PathBuf, refresh: bool, live: bool) -> Request {
        let picked = (self.project.as_ref())
            .and_then(|p| self.prefs.boards.get(&*p.to_string_lossy()).cloned());
        Request {
            dir,
            project: self.project.clone(),
            picked,
            focus: None,
            sprint: None,
            refresh,
            live,
            backlog: false,
            boards: false,
            today: today(),
        }
    }

    fn reload(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        self.last_refresh = Some(Instant::now());
        let request = self.request(dir, refresh, true);
        let work = cx
            .background_executor()
            .spawn(async move { fetch(request) });
        self.fetch = Some(cx.spawn(async move |this, cx| {
            let loaded = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                this.apply(loaded, true, cx);
            });
        }));
        cx.notify();
    }

    fn load_cached(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        let generation = self.generation;
        let request = self.request(dir, false, false);
        let work = cx
            .background_executor()
            .spawn(async move { fetch(request) });
        self.cache_fetch = Some(cx.spawn(async move |this, cx| {
            let loaded = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation && this.loading {
                    this.apply(loaded, false, cx);
                }
            });
        }));
    }

    fn apply(&mut self, loaded: Loaded, live: bool, cx: &mut Context<Self>) {
        self.resolved = true;
        self.has_board = loaded.binding.is_some();
        self.provider = loaded.provider;
        self.board_key = (loaded.binding.as_ref())
            .map(|b| b.board.clone())
            .filter(|b| !b.is_empty());
        self.links = loaded.links;
        if loaded.account.is_some() {
            self.account = loaded.account;
        }
        if live {
            self.connected = loaded.connected;
        }
        let offline = self.connected == Some(false);
        match loaded.view {
            None => {
                self.data = None;
                self.no_sprints = false;
            }
            Some(Ok(Some(view))) => {
                self.no_sprints = false;
                if live && !offline {
                    self.error = None;
                }
                self.data = Some(view);
            }
            Some(Ok(None)) if live || self.data.is_none() => {
                self.data = None;
                self.no_sprints = true;
            }
            Some(Ok(None)) => {}
            Some(Err(error)) => {
                if live && !offline {
                    self.error = Some(match error {
                        TrackerError::NotConnected => {
                            format!("{} is not connected.", self.provider.label())
                        }
                        error => error.to_string(),
                    });
                }
            }
        }
        cx.notify();
    }

    /// Opens card `id`'s sheet in the panel.
    pub(crate) fn open_detail(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.data.as_ref().and_then(|d| d.board.card(&id)) else {
            return;
        };
        let (provider, board) = (card.provider, card.board_id.clone());
        let (data_dir, project) = (self.data_dir.clone(), self.project.clone());
        let view = cx
            .new(|cx| CardDetail::standalone(provider, id, board, data_dir, project, cx).filling());
        let events = cx.subscribe(
            &view,
            |this, _, event: &card_detail::Event, cx| match event {
                card_detail::Event::Close => {
                    this.detail = None;
                    cx.notify();
                }
                card_detail::Event::StartCard { item_id, board_id } => cx.emit(Event::StartCard {
                    item_id: item_id.clone(),
                    board_id: board_id.clone(),
                }),
                // monday.com took an edit: the list follows.
                card_detail::Event::Changed { .. } => this.reload(false, cx),
                card_detail::Event::Edit { .. }
                | card_detail::Event::Delete { .. }
                | card_detail::Event::Notice(_) => {}
            },
        );
        window.focus(&view.focus_handle(cx), cx);
        self.detail = Some(Detail {
            view,
            _events: events,
        });
        cx.notify();
    }
}

impl gpui::Render for MySprint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("my-sprint")
            .debug_selector(|| "my-sprint".into())
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(content(0.92));
        if let Some(detail) = &self.detail {
            return root.child(detail.view.clone());
        }
        let body = match self.empty(cx) {
            Some(empty) => empty,
            None => self.list(cx),
        };
        root.child(self.header(cx)).child(body)
    }
}

impl MySprint {
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let sprint = self.data.as_ref().and_then(|d| d.board.sprint.as_ref());
        let subtitle = sprint.map(|sprint| {
            let mut text = sprint.name.clone();
            if let Some(days) = sprint.days_left(today()) {
                text.push_str(&match days {
                    0 => " · over".to_owned(),
                    1 => " · last day".to_owned(),
                    n => format!(" · {n} days left"),
                });
            }
            text
        });
        div()
            .flex_shrink_0()
            .pl_3()
            .pr_1p5()
            .py_2()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(content(0.06))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("My sprint"),
                    )
                    .when_some(subtitle, |d, text| {
                        d.child(
                            div()
                                .debug_selector(|| "my-sprint-name".into())
                                .truncate()
                                .text_size(px(11.))
                                .text_color(content(0.5))
                                .child(text),
                        )
                    }),
            )
            .child(
                icon_button("my-sprint-refresh", "Refresh", "refresh-cw")
                    .size(px(26.))
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                icon_button("my-sprint-open-board", "Open Sprint board", "kanban")
                    .size(px(26.))
                    .debug_selector(|| "my-sprint-open-board".into())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::OpenBoard))),
            )
            .child(
                icon_button("my-sprint-hide", "Hide My sprint", "x")
                    .size(px(26.))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Hide))),
            )
            .into_any_element()
    }

    /// A message instead of the list: not connected, no board, no sprints,
    /// a failed first load, nothing of the user's.
    fn empty(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let message = |name: &'static str, title: String, body: String| (name, title, body);
        let (name, title, body) = if self.data_dir.is_none() {
            message(
                "my-sprint-unavailable",
                "Sprints are unavailable".into(),
                "SOCode has no data folder to keep tracker boards in.".into(),
            )
        } else if !self.resolved {
            message("my-sprint-loading", "Loading…".into(), String::new())
        } else if self.data.is_none() && self.connected == Some(false) && self.has_board {
            let label = self.provider.label();
            let body = format!("Add your {label} API token in Settings → Integrations.");
            return Some(
                self.message(
                    "my-sprint-not-connected",
                    format!("{label} is not connected"),
                    body,
                    Some(
                        button("my-sprint-connect", "Open Settings → Integrations")
                            .child("Open Settings → Integrations")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::OpenIntegrations)))
                            .into_any_element(),
                    ),
                ),
            );
        } else if !self.has_board {
            let not_connected = self.connected == Some(false);
            return Some(self.message(
                "my-sprint-no-board",
                "No sprint board for this project".into(),
                if not_connected {
                    format!(
                        "Connect {} in Settings → Integrations, then pick the team's board.",
                        self.provider.label()
                    )
                } else {
                    "Bind a board in the project's Integrations settings, or pick one on the \
                     Sprint board."
                        .into()
                },
                Some(if not_connected {
                    button("my-sprint-connect", "Open Settings → Integrations")
                        .child("Open Settings → Integrations")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::OpenIntegrations)))
                        .into_any_element()
                } else {
                    button("my-sprint-pick-board", "Open Sprint board")
                        .child("Open Sprint board")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::OpenBoard)))
                        .into_any_element()
                }),
            ));
        } else if self.no_sprints {
            message(
                "my-sprint-no-sprints",
                "No sprints found".into(),
                "The board has no sprints SOCode recognises.".into(),
            )
        } else if let (None, Some(error)) = (&self.data, &self.error) {
            message(
                "my-sprint-error",
                "The sprint could not be read".into(),
                error.clone(),
            )
        } else if self.data.is_none() {
            message("my-sprint-loading", "Loading…".into(), String::new())
        } else if self.my_cards().is_empty() {
            let sprint = (self.data.as_ref())
                .and_then(|d| d.board.sprint.as_ref())
                .map_or_else(|| "this sprint".to_owned(), |s| s.name.clone());
            message(
                "my-sprint-empty",
                "No cards of yours".into(),
                if self.me().is_none() {
                    format!("{} has not said who you are yet.", self.provider.label())
                } else {
                    format!("Nothing in {sprint} is assigned to you.")
                },
            )
        } else {
            return None;
        };
        Some(self.message(name, title, body, None))
    }

    fn message(
        &self,
        name: &'static str,
        title: String,
        body: String,
        action: Option<AnyElement>,
    ) -> AnyElement {
        div()
            .debug_selector(move || name.into())
            .flex_1()
            .min_h_0()
            .p_5()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .text_center()
            .child(icon("kanban", 20.).text_color(content(0.4)))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(content(0.85))
                    .child(title),
            )
            .when(!body.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.55))
                        .child(body),
                )
            })
            .children(action.map(|a| div().mt_1().child(a)))
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(data) = &self.data else {
            return div().into_any_element();
        };
        let me = self.me().unwrap_or_default();
        let lanes = my_lanes(&data.board, &self.layout(), me);
        let offline = self.connected == Some(false);
        let mut rows: Vec<AnyElement> = Vec::new();
        for (ix, cards) in lanes {
            let lane = &data.board.lanes[ix];
            let color = swatch(lane.color.as_deref());
            rows.push(
                div()
                    .debug_selector(move || format!("my-sprint-lane-{ix}"))
                    .px_3()
                    .pt_3()
                    .pb_1()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(content(0.55))
                    .child(div().size(px(7.)).rounded_full().bg(color))
                    .child(div().truncate().child(lane.title().to_owned()))
                    .child(
                        div()
                            .text_color(content(0.38))
                            .child(cards.len().to_string()),
                    )
                    .into_any_element(),
            );
            for card in cards {
                rows.push(self.row(card, lane.title(), color, cx));
            }
        }
        div()
            .id("my-sprint-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pb_3()
            .when(offline, |d| {
                d.child(
                    div()
                        .debug_selector(|| "my-sprint-offline".into())
                        .mx_3()
                        .mt_2()
                        .text_size(px(11.))
                        .text_color(content(0.45))
                        .child("Offline · the saved copy"),
                )
            })
            .children(rows)
            .into_any_element()
    }

    fn row(
        &self,
        card: &Card,
        status: &str,
        color: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = card.id.clone();
        let linked = !self.links.links(&id).is_empty();
        let label = if linked { "Continue" } else { "Start" };
        let (open_id, start_id, board_id) = (id.clone(), id.clone(), card.board_id.clone());
        let start = div()
            .id(SharedString::from(format!("my-sprint-start-{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("my-sprint-start-{id}")
            })
            .role(Role::Button)
            .aria_label(label)
            .flex_shrink_0()
            .h(px(22.))
            .px_2()
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap_1()
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(accent_color())
            .bg(accent_color().opacity(0.1))
            .cursor_pointer()
            .hover(|s| s.bg(accent_color().opacity(0.18)))
            .child(icon(if linked { "chat" } else { "play" }, 10.).text_color(accent_color()))
            .child(label)
            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                cx.emit(Event::StartCard {
                    item_id: start_id.clone(),
                    board_id: board_id.clone(),
                });
            }));
        div()
            .id(SharedString::from(format!("my-sprint-card-{id}")))
            .debug_selector({
                let id = id.clone();
                move || format!("my-sprint-card-{id}")
            })
            .role(Role::ListItem)
            .aria_label(SharedString::from(card.title.clone()))
            .mx_1p5()
            .px_2()
            .py(px(7.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(content(0.06)))
            .flex()
            .flex_col()
            .gap_1()
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_detail(open_id.clone(), window, cx)
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(crate::fonts::mono())
                            .text_size(px(10.5))
                            .text_color(content(0.42))
                            .child(format!("#{id}")),
                    )
                    .child(div().flex_1())
                    .when_some(card.points, |d, points| {
                        d.child(
                            div()
                                .min_w(px(18.))
                                .h(px(16.))
                                .px(px(5.))
                                .rounded_full()
                                .bg(content(0.07))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(content(0.7))
                                .child(model::points_label(points)),
                        )
                    }),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(17.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(content(if card.done { 0.55 } else { 0.92 }))
                    .line_clamp(2)
                    .child(card.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(160.))
                            .h(px(18.))
                            .px(px(6.))
                            .rounded(px(5.))
                            .bg(color.opacity(if is_light() { 0.16 } else { 0.2 }))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(content(0.8))
                            .child(div().size(px(6.)).rounded_full().flex_shrink_0().bg(color))
                            .child(div().truncate().child(status.to_owned())),
                    )
                    .child(div().flex_1())
                    .child(start),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Event, MySprint, my_lanes};
    use crate::sprint_board::{model::LaneLayout, tests::seed};
    use gpui::{AppContext, TestAppContext, VisualTestContext, px};
    use std::{cell::RefCell, rc::Rc};

    #[gpui::test]
    fn the_panel_lists_my_cards_by_lane_and_a_row_opens_its_sheet(cx: &mut TestAppContext) {
        let seeded = seed();
        cx.update(|cx| {
            crate::input::bind(cx);
            crate::popover::bind(cx);
            cx.set_reduce_motion(true);
        });
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| MySprint::new(Default::default(), None, cx))
            })
            .unwrap()
        });
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.simulate_resize(gpui::size(px(360.), px(800.)));
        let started = Rc::new(RefCell::new(Vec::new()));
        let seen = started.clone();
        let (data, project) = (seeded.data_dir(), seeded.project_dir());
        window
            .update(visual, |panel, _, cx| {
                cx.subscribe_self(move |_, event: &Event, _| {
                    if let Event::StartCard { item_id, board_id } = event {
                        seen.borrow_mut().push((item_id.clone(), board_id.clone()));
                    }
                })
                .detach();
                panel.set_context(data, Some(project), cx);
                panel.set_visible(true, cx);
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |panel, _, _| {
                let ids: Vec<&str> = panel.my_cards().iter().map(|c| c.id.as_str()).collect();
                // Ada's cards only: "Export CSV" is Grace's.
                assert_eq!(ids, ["1", "3"]);
                let data = panel.data.as_ref().unwrap();
                let lanes: Vec<&str> = my_lanes(&data.board, &LaneLayout::default(), "7")
                    .into_iter()
                    .map(|(ix, _)| data.board.lanes[ix].title())
                    .collect();
                assert_eq!(lanes, ["To do", "Done"]);
                // The board's own lane order is followed.
                let layout = LaneLayout {
                    order: vec!["Done".into(), "To do".into()],
                    hidden: vec![],
                };
                let first = my_lanes(&data.board, &layout, "7")[0].0;
                assert_eq!(data.board.lanes[first].title(), "Done");
            })
            .unwrap();
        visual.refresh().unwrap();
        for selector in [
            "my-sprint",
            "my-sprint-name",
            "my-sprint-card-1",
            "my-sprint-offline",
        ] {
            assert!(visual.debug_bounds(selector).is_some(), "{selector}");
        }
        assert!(visual.debug_bounds("my-sprint-card-2").is_none());
        let start = visual.debug_bounds("my-sprint-start-1").unwrap();
        visual.simulate_click(start.center(), Default::default());
        visual.run_until_parked();
        assert_eq!(*started.borrow(), [("1".to_owned(), "201".to_owned())]);
        // A click on the row opens its sheet; back returns to the list.
        let row = visual.debug_bounds("my-sprint-card-3").unwrap();
        visual.simulate_click(
            row.origin + gpui::point(px(12.), px(8.)),
            Default::default(),
        );
        visual.run_until_parked();
        window
            .update(visual, |panel, _, cx| {
                assert_eq!(panel.detail_item(cx).as_deref(), Some("3"));
            })
            .unwrap();
        visual.refresh().unwrap();
        let back = visual.debug_bounds("sprint-detail-back").unwrap();
        visual.simulate_click(back.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |panel, _, cx| {
                assert!(panel.detail_item(cx).is_none())
            })
            .unwrap();
    }

    #[gpui::test]
    fn without_a_board_the_panel_says_so(cx: &mut TestAppContext) {
        let seeded = seed();
        let elsewhere = tempfile::tempdir().unwrap();
        let window = cx.update(|cx| {
            cx.set_reduce_motion(true);
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| MySprint::new(Default::default(), None, cx))
            })
            .unwrap()
        });
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let data = seeded.data_dir();
        let project = elsewhere.path().to_path_buf();
        window
            .update(visual, |panel, _, cx| {
                panel.set_context(data, Some(project), cx)
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(visual.debug_bounds("my-sprint-no-board").is_some());
    }
}
