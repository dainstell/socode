//! Onboard: the modal that sets SOCode up around the user's projects,
//! floating over the app it sets up. A step rail on the left (Welcome,
//! Appearance, Agents, Performance, Projects, Project setup, Connections,
//! Layout, Done); every step can be skipped and Back works.
//!
//! A fresh install opens it instead of listing a folder picked for the
//! user ([`first_launch`]); the command palette's "Onboard: set up SOCode"
//! and "Onboard: set up <project>", and Settings → General, open it again.
//! It always starts from what is saved ([`model::Draft::from_saved`]) and
//! Done applies only the differences ([`model::changes`]); the look
//! applies live and Discard puts it back. The shell does the applying
//! (`shell/onboard.rs`).
mod controls;
pub(crate) mod discover;
pub(crate) mod model;
mod steps;
#[cfg(test)]
mod tests;

use crate::input::{self, Input};
use crate::theme::*;
use crate::workspace::Workspace;
use controls::ok_color;
use discover::Agent;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Render,
    Role, ScrollHandle, SharedString, Subscription, Task, Window, div, prelude::*, px,
};
pub(crate) use model::{Appearance, Change, Mode, Saved, Step};
use model::{Draft, Setup};
use socode_core::browser::import::InstalledBrowser;
use socode_core::project_scan::Missing;
use std::path::PathBuf;

/// A fresh install that has not been onboarded: no projects, no sessions,
/// and preferences that say so.
pub(crate) fn first_launch(workspace: &Workspace, sessions: &[(i64, String)]) -> bool {
    !workspace.preferences.onboarded
        && sessions.is_empty()
        && workspace
            .projects
            .iter()
            .all(|project| workspace.is_chats(project))
}

/// [`first_launch`] for the saved workspace, before it is restored.
pub(crate) fn first_launch_saved(saved: Option<&str>) -> bool {
    let Some(state) = saved.and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()) else {
        return false;
    };
    state["preferences"]["onboarded"].as_bool() == Some(false)
        && state["projects"].as_array().is_none_or(|p| p.is_empty())
}

/// What the shell hands the onboarding when it opens it.
pub(crate) struct Setting {
    pub mode: Mode,
    pub saved: Saved,
    /// The app's data folder (monday.com's sign-in lives there).
    pub data_dir: Option<PathBuf>,
    pub home: PathBuf,
    /// Folders the app has known (archived projects, sessions' folders).
    pub recent: Vec<String>,
    /// Look things up on this Mac; tests leave it off.
    pub discover: bool,
}

pub(crate) enum Event {
    /// The look changed: apply it now.
    Look(Appearance),
    /// Install or Set up an agent CLI: its own sign-in.
    SignIn(socode_core::provider::Kind),
    /// Done: apply these, then show the workspace.
    Finish(Vec<Change>),
    /// Discard (a re-run): put this look back and change nothing else.
    Discard(Appearance),
}

/// The connection test of a database being fixed.
#[derive(Clone, Debug, PartialEq)]
enum Probe {
    Idle,
    Running,
    Passed,
    Failed(String),
}

/// A database whose missing fields are open for filling in.
struct Fix {
    project: String,
    index: usize,
    fields: Vec<(Missing, Entity<Input>)>,
    probe: Probe,
}

pub(crate) struct OnboardingView {
    mode: Mode,
    saved: Saved,
    pub(crate) draft: Draft,
    step: Step,
    /// The furthest step reached; the rail ticks those before it.
    reached: usize,
    agents: Option<Vec<Agent>>,
    /// The GitHub CLI's sign-in, once looked up (see `discover::github`).
    github: Option<Option<Option<String>>>,
    monday: Option<bool>,
    browsers: Option<Vec<InstalledBrowser>>,
    /// The Project setup step's tab.
    tab: usize,
    fix: Option<Fix>,
    filter: Entity<Input>,
    data_dir: Option<PathBuf>,
    home: PathBuf,
    scroll: ScrollHandle,
    focus: FocusHandle,
    /// Agents whose Install was clicked: their row says how to install.
    install_hints: Vec<socode_core::provider::Kind>,
    /// The Layout step's row under the pointer, outlined in its preview.
    hovered_app: Option<&'static str>,
    tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Event> for OnboardingView {}
impl Focusable for OnboardingView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OnboardingView {
    pub(crate) fn new(setting: Setting, cx: &mut Context<Self>) -> Self {
        let Setting {
            mode,
            saved,
            data_dir,
            home,
            recent,
            discover,
        } = setting;
        let mut draft = Draft::from_saved(&saved);
        if let Mode::Project(project) = &mode {
            draft.candidates.retain(|c| &c.path == project);
            if draft.candidates.is_empty() {
                draft.candidates.push(discover::candidate(
                    std::path::Path::new(project),
                    "In the sidebar".into(),
                ));
                draft.candidates[0].ticked = true;
            }
        }
        let filter = cx.new(|cx| Input::field("Filter projects", "Filter", content(0.35), cx));
        let subscriptions = vec![cx.subscribe(&filter, |_, _, _: &input::Changed, cx| cx.notify())];
        let step = Step::of(&mode)[0];
        let mut this = Self {
            mode,
            saved,
            draft,
            step,
            reached: 0,
            agents: None,
            github: None,
            monday: None,
            browsers: None,
            tab: 0,
            fix: None,
            filter,
            data_dir,
            home,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            install_hints: Vec::new(),
            hovered_app: None,
            tasks: Vec::new(),
            _subscriptions: subscriptions,
        };
        if discover {
            this.look_around(recent, cx);
        } else {
            this.agents = Some(Vec::new());
            this.github = Some(None);
            this.monday = Some(false);
            this.browsers = Some(Vec::new());
        }
        this.scan_chosen(cx);
        this
    }

    pub(crate) fn mode(&self) -> &Mode {
        &self.mode
    }

    #[cfg(test)]
    pub(crate) fn step(&self) -> Step {
        self.step
    }

    /// What Done would apply now.
    pub(crate) fn changes(&self) -> Vec<Change> {
        model::changes(&self.mode, &self.saved, &self.draft)
    }

    /// Repositories, agents, GitHub, monday.com and browsers, each in the
    /// background.
    fn look_around(&mut self, recent: Vec<String>, cx: &mut Context<Self>) {
        let home = self.home.clone();
        let projects = !matches!(self.mode, Mode::Project(_));
        let found = cx.background_executor().spawn(async move {
            if projects {
                discover::candidates(&home, &recent)
            } else {
                Vec::new()
            }
        });
        self.tasks.push(cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                this.draft.offer(found);
                cx.notify();
            });
        }));
        self.refresh_agents(cx);
        let data_dir = self.data_dir.clone();
        let connections = cx
            .background_executor()
            .spawn(async move { (discover::github(), discover::monday(data_dir)) });
        self.tasks.push(cx.spawn(async move |this, cx| {
            let (github, monday) = connections.await;
            let _ = this.update(cx, |this, cx| {
                this.github = Some(github);
                this.monday = Some(monday);
                cx.notify();
            });
        }));
        let importer = crate::browser::import::importer(cx);
        let browsers = cx
            .background_executor()
            .spawn(async move { importer.discover() });
        self.tasks.push(cx.spawn(async move |this, cx| {
            let browsers = browsers.await;
            let _ = this.update(cx, |this, cx| {
                this.browsers = Some(browsers);
                cx.notify();
            });
        }));
    }

    /// Looks for the agent CLIs again (after an install or a sign-in).
    pub(crate) fn refresh_agents(&mut self, cx: &mut Context<Self>) {
        let work = cx.background_executor().spawn(async { discover::agents() });
        let first = self.mode == Mode::First;
        self.tasks.push(cx.spawn(async move |this, cx| {
            let agents = work.await;
            let _ = this.update(cx, |this, cx| {
                // A first launch starts new sessions with the first agent
                // that is ready, unless one was picked already.
                if first && this.draft.default_agent.is_none() {
                    this.draft.default_agent = (agents.iter())
                        .find(|a| a.ready)
                        .map(|a| a.kind.id().to_owned());
                }
                this.agents = Some(agents);
                cx.notify();
            });
        }));
    }

    /// Starts the scan of every ticked project that has none yet.
    fn scan_chosen(&mut self, cx: &mut Context<Self>) {
        let projects: Vec<String> = (self.draft.chosen().into_iter())
            .map(|c| c.path.clone())
            .filter(|path| !self.draft.setups.contains_key(path))
            .collect();
        for project in projects {
            self.draft.setups.insert(project.clone(), Setup::default());
            let home = self.home.clone();
            let sources = self.saved.sources.clone();
            let path = project.clone();
            let work = cx.background_executor().spawn(async move {
                socode_core::project_scan::scan(std::path::Path::new(&path), &home, &sources)
            });
            self.tasks.push(cx.spawn(async move |this, cx| {
                let scan = work.await;
                let _ = this.update(cx, |this, cx| {
                    if this.draft.setups.get(&project).is_some_and(|s| !s.scanned) {
                        this.set_scan(&project, scan, cx);
                    }
                });
            }));
        }
    }

    /// Takes a project's scan into its setup.
    pub(crate) fn set_scan(
        &mut self,
        project: &str,
        scan: socode_core::project_scan::Scan,
        cx: &mut Context<Self>,
    ) {
        let setup = Setup::from_scan(
            project,
            scan,
            self.saved.runs.get(project),
            &self.saved.sources,
            self.mode == Mode::First,
        );
        self.draft.setups.insert(project.to_owned(), setup);
        if self.fix.as_ref().is_some_and(|f| f.project == project) {
            self.fix = None;
        }
        cx.notify();
    }

    pub(crate) fn look_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(Event::Look(self.draft.appearance.clone()));
        cx.notify();
    }

    fn steps(&self) -> Vec<Step> {
        Step::of(&self.mode)
    }

    pub(crate) fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        let steps = self.steps();
        let Some(ix) = steps.iter().position(|s| *s == step) else {
            return;
        };
        self.reached = self.reached.max(ix);
        self.step = step;
        if step == Step::Setup {
            self.scan_chosen(cx);
            let count = self.draft.chosen().len();
            if self.tab >= count {
                self.tab = 0;
            }
        }
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        let steps = self.steps();
        if let Some(ix) = steps.iter().position(|s| *s == self.step)
            && let Some(next) = steps.get(ix + 1)
        {
            self.go(*next, cx);
        }
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        let steps = self.steps();
        if let Some(ix) = steps.iter().position(|s| *s == self.step)
            && ix > 0
        {
            self.go(steps[ix - 1], cx);
        }
    }

    pub(crate) fn finish(&mut self, cx: &mut Context<Self>) {
        cx.emit(Event::Finish(self.changes()));
    }

    pub(crate) fn discard(&mut self, cx: &mut Context<Self>) {
        cx.emit(Event::Discard(Appearance::of(&self.saved.prefs)));
    }

    fn rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let steps = self.steps();
        let current = steps.iter().position(|s| *s == self.step).unwrap_or(0);
        let note = if self.mode.again() {
            "Changes are saved at the end."
        } else {
            "Nothing is saved until Done."
        };
        div()
            .w(px(232.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .px(px(14.))
            .pt(px(20.))
            .pb(px(18.))
            .bg(content(0.025))
            .border_r_1()
            .border_color(content(0.07))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(6.))
                    .pb(px(22.))
                    .child(gpui::img("app-icon-dark.png").size(px(30.)).rounded(px(8.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("SOCode"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .line_height(px(15.))
                                    .text_color(content(0.45))
                                    .child(if self.mode.again() {
                                        "Review your setup"
                                    } else {
                                        "Set up"
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(steps.iter().enumerate().map(|(ix, step)| {
                        let step = *step;
                        let on = ix == current;
                        let done = ix < current || (ix <= self.reached && ix != current);
                        let marker = div()
                            .size(px(20.))
                            .flex_shrink_0()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .map(|d| {
                                if on {
                                    d.bg(content(0.92))
                                        .text_color(background_base())
                                        .child((ix + 1).to_string())
                                } else if done {
                                    d.bg(ok_color().opacity(0.14))
                                        .child(icon("check", 11.).text_color(ok_color()))
                                } else {
                                    d.border_1()
                                        .border_color(content(0.18))
                                        .text_color(content(0.45))
                                        .child((ix + 1).to_string())
                                }
                            });
                        div()
                            .id(SharedString::from(format!("onboard-step-{}", step.id())))
                            .debug_selector(move || format!("onboard-step-{}", step.id()))
                            .role(Role::Tab)
                            .aria_label(step.label())
                            .aria_selected(on)
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .h(px(34.))
                            .px(px(6.))
                            .rounded(px(9.))
                            .text_size(px(13.))
                            .cursor_pointer()
                            .map(|d| {
                                if on {
                                    d.bg(content(0.08)).text_color(content(1.))
                                } else if done {
                                    d.text_color(content(0.75))
                                } else {
                                    d.text_color(content(0.5))
                                }
                            })
                            .hover(|s| s.bg(content(0.05)).text_color(content(0.9)))
                            .child(marker)
                            .child(step.label())
                            .on_click(cx.listener(move |this, _, _, cx| this.go(step, cx)))
                    })),
            )
            .child(
                div()
                    .mt_auto()
                    .px(px(6.))
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(content(0.4))
                    .child(note),
            )
            .into_any_element()
    }

    fn nav(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if matches!(self.step, Step::Welcome | Step::Done) {
            return None;
        }
        let steps = self.steps();
        let ix = steps.iter().position(|s| *s == self.step).unwrap_or(0);
        Some(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(36.))
                .h(px(64.))
                .border_t_1()
                .border_color(content(0.07))
                .when(ix > 0, |d| {
                    d.child(
                        crate::modal::ghost_button("onboard-back", "Back")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(content(0.4))
                        .child(format!("Step {} of {}", ix + 1, steps.len())),
                )
                .child(
                    crate::modal::ghost_button("onboard-skip", "Skip")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.next(cx))),
                )
                .child(
                    crate::modal::primary_button("onboard-continue", "Continue")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.next(cx))),
                )
                .into_any_element(),
        )
    }
}

/// The card's largest size; a smaller window leaves a margin around it.
const CARD_WIDTH: f32 = 1080.;
const CARD_HEIGHT: f32 = 720.;
const CARD_MARGIN: f32 = 40.;
const CARD_RADIUS: f32 = 16.;

impl Render for OnboardingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 2. * CARD_MARGIN).clamp(640., CARD_WIDTH);
        let height = (f32::from(viewport.height) - 2. * CARD_MARGIN).clamp(480., CARD_HEIGHT);
        let card = div()
            .id("onboarding")
            .debug_selector(|| "onboarding".into())
            .key_context("Onboarding")
            .track_focus(&self.focus)
            .relative()
            .w(px(width))
            .h(px(height))
            .rounded(px(CARD_RADIUS))
            .border_1()
            .border_color(content(crate::modal::BORDER))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(30.), gpui::black().opacity(0.45))
                    .blur_radius(px(70.))
                    .spread_radius(px(-10.)),
            ])
            .overflow_hidden()
            .text_color(content(1.))
            .font_family(crate::fonts::UI)
            .child(crate::modal::surface(CARD_RADIUS - 1.));
        // Welcome is the card's own page: the backdrop and nothing beside it.
        if self.step == Step::Welcome {
            return card.child(self.welcome_step(cx));
        }
        let body = match self.step {
            Step::Welcome => unreachable!("drawn above"),
            Step::Appearance => self.appearance_step(cx),
            Step::Agents => self.agents_step(cx),
            Step::Performance => self.performance_step(cx),
            Step::Projects => self.projects_step(cx),
            Step::Setup => self.setup_step(window, cx),
            Step::Connections => self.connections_step(cx),
            Step::Layout => self.layout_step(cx),
            Step::Done => self.done_step(cx),
        };
        card.child(
            div()
                .relative()
                .size_full()
                .flex()
                .child(self.rail(cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("onboarding-content")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll)
                                .px(px(36.))
                                .pt(px(30.))
                                .pb(px(28.))
                                .child(body),
                        )
                        .children(self.nav(cx)),
                ),
        )
    }
}
