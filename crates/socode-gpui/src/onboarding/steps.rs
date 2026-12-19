//! Each step's page. They read the draft and change it; nothing is saved
//! until Done.
use super::controls::{self, State, check, heading, help, label, list, radio, row, section, tile};
use super::model::{BrowserPick, Change, Mode, Step};
use super::{Event, Fix, OnboardingView, Probe};
use crate::settings::widgets::{secondary_button, segmented_control, switch_control};
use crate::settings::{SIDEBAR_APPS, SidebarPlace};
use crate::theme::*;
use gpui::{
    AnyElement, Context, Div, Focusable, FontWeight, ObjectFit, PathPromptOptions, Role,
    SharedString, Window, div, prelude::*, px, rgb,
};
use socode_core::project_scan::Missing;
use socode_core::provider::Kind;

/// The interface sizes offered; 90% is the default.
const SCALES: [u32; 4] = [80, 90, 100, 110];

/// The Performance step's agent counts; Settings offers more.
const ONBOARD_IDLE_AGENTS: [u32; 4] = [0, 3, 5, 10];
/// The Performance step's idle timeouts in minutes, 0 last as Never.
const ONBOARD_IDLE_MINUTES: [u32; 5] = [15, 30, 60, 240, 0];

/// The `choices` the step offers: `picks`, and the saved `current` when it
/// is another of Settings' choices, in the table's order.
fn shown_choices(
    choices: &'static [(u32, &'static str, &'static str)],
    picks: &[u32],
    current: u32,
) -> Vec<(u32, &'static str, &'static str)> {
    choices
        .iter()
        .copied()
        .filter(|(value, ..)| picks.contains(value) || *value == current)
        .collect()
}

/// "15 min", "1 hour", "4 hours", "Never": short enough for a segment.
fn short_duration(minutes: u32) -> String {
    match minutes {
        0 => "Never".into(),
        60 => "1 hour".into(),
        m if m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} min"),
    }
}

/// The segmented control's id of an interface size.
fn scale_id(scale: u32) -> Option<&'static str> {
    const IDS: [(u32, &str); 17] = [
        (50, "50"),
        (60, "60"),
        (70, "70"),
        (80, "80"),
        (85, "85"),
        (90, "90"),
        (100, "100"),
        (110, "110"),
        (120, "120"),
        (130, "130"),
        (140, "140"),
        (150, "150"),
        (160, "160"),
        (170, "170"),
        (180, "180"),
        (190, "190"),
        (200, "200"),
    ];
    IDS.iter().find(|(s, _)| *s == scale).map(|(_, id)| *id)
}

/// A small button, as Settings' rows use them.
fn small_button(id: impl Into<SharedString>, text: &'static str) -> gpui::Stateful<Div> {
    let id: SharedString = id.into();
    let selector = id.to_string();
    secondary_button(id, text, false, false)
        .debug_selector(move || selector.clone())
        .child(text)
}

fn two_columns(left: impl IntoElement, right: impl IntoElement, width: f32) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(32.))
        .child(div().flex_1().min_w_0().child(left))
        .child(div().w(px(width)).flex_shrink_0().child(right))
}

/// A miniature app window holding a preview: a title strip with the
/// window's three lights, then `body` filling the rest.
fn preview_frame(height: f32, body: impl IntoElement) -> AnyElement {
    let light = || div().size(px(7.)).rounded_full().bg(content(0.16));
    div()
        .w_full()
        .h(px(height))
        .rounded(px(12.))
        .overflow_hidden()
        .border_1()
        .border_color(content(0.12))
        .bg(shell_fill())
        .shadow(vec![
            gpui::BoxShadow::new(px(0.), px(12.), gpui::black().opacity(0.25))
                .blur_radius(px(28.))
                .spread_radius(px(-8.)),
        ])
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(22.))
                .flex_shrink_0()
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(5.))
                .border_b_1()
                .border_color(content(0.06))
                .child(light())
                .child(light())
                .child(light()),
        )
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

impl OnboardingView {
    // ---- Welcome ---------------------------------------------------------

    /// The whole card: the generated backdrop (`assets/onboarding-welcome.jpg`,
    /// made with Recraft like socode.dev's backgrounds), the app icon, what
    /// SOCode is, and the way in.
    pub(super) fn welcome_step(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let again = self.mode.again();
        let (title, lead) = if again {
            (
                "Set up SOCode again",
                "Everything you have is already filled in: your projects, actions, databases and layout. Change what you like; only your changes are saved, and nothing is removed unless you untick it.",
            )
        } else {
            (
                "Welcome to SOCode",
                "Your coding agents with an editor, terminals, a browser and your databases, in one native app. A few steps set it up around your projects.",
            )
        };
        let feature = |glyph: &'static str, name: &'static str, text: &'static str| {
            div()
                .flex_1()
                .min_w_0()
                .p(px(14.))
                .rounded(px(12.))
                .border_1()
                .border_color(gpui::white().opacity(0.1))
                .bg(gpui::black().opacity(0.28))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(gpui::white().opacity(0.95))
                        .child(icon(glyph, 15.).text_color(gpui::white().opacity(0.8)))
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .text_color(gpui::white().opacity(0.6))
                        .child(text),
                )
        };
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(gpui::rgb(0x05070b))
            .child(
                gpui::img("onboarding-welcome.jpg")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .px(px(48.))
                    // The backdrop is dark in every theme, so the page is
                    // written in white whatever the app's look.
                    .text_color(gpui::white())
                    .child(
                        div()
                            .rounded(px(20.))
                            .shadow(vec![
                                gpui::BoxShadow::new(px(0.), px(18.), gpui::black().opacity(0.5))
                                    .blur_radius(px(44.))
                                    .spread_radius(px(-6.)),
                            ])
                            .child(gpui::img("app-icon-dark.png").size(px(84.)).rounded(px(20.))),
                    )
                    .child(
                        div()
                            .mt(px(26.))
                            .text_size(px(32.))
                            .line_height(px(38.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(10.))
                            .max_w(px(540.))
                            .text_center()
                            .text_size(px(14.5))
                            .line_height(px(22.))
                            .text_color(gpui::white().opacity(0.68))
                            .child(lead),
                    )
                    .when(!again, |d| {
                        d.child(
                            div()
                                .mt(px(30.))
                                .w(px(640.))
                                .flex()
                                .gap(px(10.))
                                .child(feature(
                                    "bot",
                                    "Agents",
                                    "Claude Code, Codex and more, side by side in sessions.",
                                ))
                                .child(feature(
                                    "play",
                                    "Actions",
                                    "Servers, tests and builds one click away, found for you.",
                                ))
                                .child(feature(
                                    "database",
                                    "Databases",
                                    "Postgres, MongoDB and Redis, for you and your agents.",
                                )),
                        )
                    })
                    .child(
                        div()
                            .mt(px(30.))
                            .flex()
                            .gap(px(8.))
                            .justify_center()
                            .child(
                                div()
                                    .id("onboard-start")
                                    .debug_selector(|| "onboard-start".into())
                                    .role(Role::Button)
                                    .aria_label(if again { "Review my setup" } else { "Get started" })
                                    .h(px(38.))
                                    .px(px(22.))
                                    .rounded(px(10.))
                                    .flex()
                                    .items_center()
                                    .bg(gpui::white().opacity(0.94))
                                    .hover(|s| s.bg(gpui::white().opacity(0.82)))
                                    .text_color(gpui::rgb(0x0b1018))
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .child(if again { "Review my setup" } else { "Get started" })
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.go(Step::Appearance, cx)),
                                    ),
                            )
                            .when(again, |d| {
                                d.child(
                                    div()
                                        .id("onboard-add-project")
                                        .role(Role::Button)
                                        .aria_label("Add a project")
                                        .h(px(38.))
                                        .px(px(18.))
                                        .rounded(px(10.))
                                        .flex()
                                        .items_center()
                                        .border_1()
                                        .border_color(gpui::white().opacity(0.2))
                                        .hover(|s| s.bg(gpui::white().opacity(0.08)))
                                        .text_size(px(13.5))
                                        .cursor_pointer()
                                        .child("Add a project")
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.go(Step::Projects, cx)),
                                        ),
                                )
                            }),
                    )
                    .when(!again, |d| {
                        d.child(
                            div()
                                .mt(px(14.))
                                .text_size(px(12.))
                                .text_color(gpui::white().opacity(0.42))
                                .child("About two minutes · run Onboard from the command palette any time"),
                        )
                    }),
            )
            .into_any_element()
    }

    // ---- Appearance ------------------------------------------------------

    pub(super) fn appearance_step(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let look = self.draft.appearance.clone();
        let this = cx.entity().downgrade();
        let mode = segmented_control(
            "onboard-mode",
            "onboard-mode",
            "Mode",
            &look.mode,
            &[("system", "System"), ("dark", "Dark"), ("light", "Light")],
            {
                let this = this.clone();
                move |mode, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.draft.appearance.mode = mode.into();
                        this.look_changed(cx);
                    });
                }
            },
        );
        let light = look.mode == "light"
            || (look.mode == "system"
                && matches!(
                    cx.window_appearance(),
                    gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
                ));
        let swatches = div().flex().flex_wrap().gap(px(8.)).children(
            crate::settings::theme_options()
                .into_iter()
                .map(|(id, name, dark, pale)| {
                    let palette = if light { pale } else { dark };
                    let on = look.theme == id;
                    let selector = format!("onboard-theme-{id}");
                    div()
                        .id(SharedString::from(format!("onboard-theme-{id}")))
                        .debug_selector(move || selector.clone())
                        .role(Role::RadioButton)
                        .aria_label(SharedString::from(name.clone()))
                        .aria_selected(on)
                        .w(px(116.))
                        .h(px(34.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .text_size(px(12.5))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .cursor_pointer()
                        .map(|d| {
                            if on {
                                d.border_color(accent_color())
                            } else {
                                d.border_color(content(0.1))
                                    .hover(|s| s.border_color(content(0.2)))
                            }
                        })
                        .child(crate::settings::swatch(
                            palette.surface,
                            palette.panel,
                            palette.solid,
                            palette.accent,
                        ))
                        .child(div().truncate().child(name))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.draft.appearance.theme = id.clone();
                            this.look_changed(cx);
                        }))
                }),
        );
        let mut scales: Vec<u32> = SCALES.to_vec();
        if !scales.contains(&look.scale) {
            scales.push(look.scale);
            scales.sort_unstable();
        }
        let labels: Vec<(&'static str, String)> = scales
            .iter()
            .filter_map(|s| {
                let id = scale_id(*s)?;
                Some((
                    id,
                    if *s == 90 {
                        format!("{s}% · default")
                    } else {
                        format!("{s}%")
                    },
                ))
            })
            .collect();
        let options: Vec<(&'static str, &str)> = labels
            .iter()
            .map(|(id, text)| (*id, text.as_str()))
            .collect();
        let scale = segmented_control(
            "onboard-scale",
            "onboard-scale",
            "Interface size",
            &look.scale.to_string(),
            &options,
            {
                let this = this.clone();
                move |value, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Ok(scale) = value.parse() {
                            this.draft.appearance.scale = scale;
                            this.look_changed(cx);
                        }
                    });
                }
            },
        );
        let left = div()
            .child(section("Mode", None).mt_0())
            .child(div().w(px(260.)).child(mode))
            .child(section("Theme", Some("Harbor is the default".into())))
            .child(swatches)
            .child(section("Interface size", None))
            .child(div().w_full().child(scale));
        let right = div()
            .child(section("Preview", None).mt_0())
            .child(self.mini_preview());
        div()
            .child(heading(
                "Appearance",
                "Click around: the app changes as you choose.",
            ))
            .child(two_columns(left, right, 360.))
            .into_any_element()
    }

    /// A small picture of the app in the chosen look: a window with its
    /// sidebar, a chat and its composer, over the photo when there is one.
    fn mini_preview(&self) -> AnyElement {
        let names: Vec<String> = (self.draft.chosen().iter())
            .take(2)
            .map(|c| c.name.clone())
            .collect();
        let first = names
            .first()
            .cloned()
            .unwrap_or_else(|| "my-project".into());
        let photo = self.draft.appearance.photo.clone();
        let side_row = |text: String, on: bool| {
            div()
                .min_w_0()
                .truncate()
                .h(px(22.))
                .px(px(8.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .text_size(px(11.))
                .whitespace_nowrap()
                .overflow_hidden()
                .map(|d| {
                    if on {
                        d.bg(content(0.08)).text_color(content(1.))
                    } else {
                        d.text_color(content(0.6))
                    }
                })
                .child(text)
        };
        let project = |name: String, sessions: &[(&'static str, bool)]| {
            div()
                .mt(px(8.))
                .p(px(3.))
                .rounded(px(8.))
                .border_1()
                .border_color(content(0.08))
                .child(
                    div()
                        .h(px(22.))
                        .px(px(5.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(icon("chevron-down-2", 10.).text_color(content(0.5)))
                        .child(div().flex_1().min_w_0().truncate().child(name)),
                )
                .children(
                    sessions
                        .iter()
                        .map(|(text, on)| side_row((*text).to_owned(), *on).pl(px(20.))),
                )
        };
        preview_frame(
            300.,
            div()
                .size_full()
                .flex()
                .child(
                    div()
                        .w(px(132.))
                        .h_full()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .px(px(6.))
                        .py(px(8.))
                        .bg(rail_color())
                        .border_r_1()
                        .border_color(content(0.06))
                        .child(side_row("Search".into(), false))
                        .child(side_row("Inbox".into(), false))
                        .child(project(
                            first,
                            &[("Fix table shift", true), ("New session", false)],
                        ))
                        .children(
                            names
                                .get(1)
                                .map(|name| project(name.clone(), &[("New session", false)])),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .h_full()
                        .overflow_hidden()
                        .bg(pane_fill())
                        .children(photo.map(|path| {
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .child(
                                    gpui::img(std::path::PathBuf::from(path))
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full()
                                        .bg(pane_fill().opacity(0.55)),
                                )
                        }))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .p(px(12.))
                                .flex()
                                .flex_col()
                                .justify_end()
                                .gap(px(8.))
                                .text_size(px(11.))
                                .line_height(px(15.))
                                .child(
                                    div()
                                        .self_end()
                                        .max_w(relative_width())
                                        .px(px(9.))
                                        .py(px(6.))
                                        .rounded(px(9.))
                                        .bg(user_bubble_fill())
                                        .child("Why does the table shift when the note appears?"),
                                )
                                .child(div().max_w(relative_width()).text_color(content(0.85)).child(
                                    "The note is inserted above the table without a reserved height.",
                                ))
                                .child(
                                    div()
                                        .h(px(34.))
                                        .px(px(10.))
                                        .rounded(px(10.))
                                        .border_1()
                                        .border_color(content(0.14))
                                        .bg(composer_fill())
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_color(content(0.4))
                                        .child("Ask an agent…")
                                        .child(
                                            div()
                                                .size(px(20.))
                                                .rounded(px(6.))
                                                .bg(accent_color())
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(icon("arrow-up", 11.).text_color(gpui::white())),
                                        ),
                                ),
                        ),
                ),
        )
    }

    // ---- Agents ----------------------------------------------------------

    pub(super) fn agents_step(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = match &self.agents {
            None => list()
                .child(row("onboard-agents-loading", true).child(label(
                    "Looking for agents…",
                    None,
                    false,
                )))
                .into_any_element(),
            Some(agents) if agents.is_empty() => list()
                .child(row("onboard-agents-none", true).child(label(
                    "No agent CLI found on this Mac.",
                    Some("Install Claude Code or Codex, then come back.".into()),
                    false,
                )))
                .into_any_element(),
            Some(agents) => {
                let default = self.draft.default_agent.clone();
                list()
                    .children(agents.iter().enumerate().map(|(ix, agent)| {
                        let kind = agent.kind;
                        let id = kind.id();
                        let control = if agent.ready {
                            let selector = format!("onboard-agent-{id}");
                            if default.as_deref() == Some(id) {
                                // Every ready agent can be used; this one only
                                // starts new sessions unless another is picked.
                                div()
                                    .id(SharedString::from(selector.clone()))
                                    .debug_selector(move || selector.clone())
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(5.))
                                    .h(px(24.))
                                    .px(px(9.))
                                    .rounded(px(7.))
                                    .bg(content(0.1))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(icon("check", 11.))
                                    .child("Default")
                                    .into_any_element()
                            } else {
                                small_button(selector, "Make default")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.draft.default_agent = Some(id.to_owned());
                                        cx.notify();
                                    }))
                                    .into_any_element()
                            }
                        } else if agent.installed {
                            small_button(format!("onboard-setup-{id}"), "Set up")
                                .on_click(
                                    cx.listener(move |_, _, _, cx| cx.emit(Event::SignIn(kind))),
                                )
                                .into_any_element()
                        } else {
                            small_button(format!("onboard-install-{id}"), "Install")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.install_hints.contains(&kind) {
                                        this.install_hints.push(kind);
                                    }
                                    cx.notify();
                                }))
                                .into_any_element()
                        };
                        let detail = if !agent.installed && self.install_hints.contains(&kind) {
                            kind.unavailable_hint()
                        } else if agent.ready {
                            format!("Ready to use · {}", agent.detail)
                        } else {
                            agent.detail.clone()
                        };
                        row(
                            SharedString::from(format!("onboard-agent-row-{id}")),
                            ix == 0,
                        )
                        .child(tile(provider_icon(id, 15.)))
                        .child(label(kind.label(), Some(detail.into()), false))
                        .child(control)
                    }))
                    .into_any_element()
            }
        };
        div()
            .child(heading(
                "Agents",
                "Every agent installed on this Mac works in SOCode, with its browser, databases and code tools. Pick the one new sessions start with; any session can use another.",
            ))
            .child(section("Found on this Mac", Some("Default: where new sessions start".into())).mt_0())
            .child(body)
            .child(help(
                "Install says how to get an agent; Set up opens its own sign-in. Check again once it is done.",
            ))
            .child(
                div().mt(px(8.)).child(
                    small_button("onboard-agents-refresh", "Check again")
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_agents(cx))),
                ),
            )
            .into_any_element()
    }

    // ---- Performance -----------------------------------------------------

    pub(super) fn performance_step(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let agents = shown_choices(
            &crate::settings::IDLE_AGENT_CHOICES,
            &ONBOARD_IDLE_AGENTS,
            self.draft.idle_agents,
        );
        let agent_options: Vec<(&'static str, &str)> = agents
            .iter()
            .map(|&(_, value, label)| (value, label))
            .collect();
        let minutes = shown_choices(
            &crate::settings::IDLE_TIMEOUT_CHOICES,
            &ONBOARD_IDLE_MINUTES,
            self.draft.idle_agent_minutes,
        );
        let minute_labels: Vec<String> = minutes
            .iter()
            .map(|&(minutes, ..)| short_duration(minutes))
            .collect();
        let minute_options: Vec<(&'static str, &str)> = minutes
            .iter()
            .zip(&minute_labels)
            .map(|(&(_, value, _), label)| (value, label.as_str()))
            .collect();
        let timeout = cx.entity().downgrade();
        div()
            .child(heading(
                "Performance",
                "An agent that just answered keeps running, so your next message starts at once. One that stopped starts again first: the agent itself, its MCP servers and the conversation, which takes a few seconds.",
            ))
            .child(section("Agents between turns", None).mt_0())
            .child(
                list()
                    .child(
                        row("onboard-idle-agents", true)
                            .child(tile(icon("gauge", 14.)))
                            .child(label(
                                "Kept ready",
                                Some("Across conversations, those on screen first. Each one uses memory.".into()),
                                false,
                            ))
                            .child(segmented_control(
                                "onboard-idle-agents-choice",
                                "onboard-idle-agents-choice",
                                "Agents kept ready",
                                &self.draft.idle_agents.to_string(),
                                &agent_options,
                                move |value, _, cx| {
                                    let _ = this.update(cx, |this, cx| {
                                        if let Ok(agents) = value.parse() {
                                            this.draft.idle_agents = agents;
                                        }
                                        cx.notify();
                                    });
                                },
                            )),
                    )
                    .child(
                        row("onboard-idle-timeout", false)
                            .child(tile(icon("clock", 14.)))
                            .child(label(
                                "Stop an idle agent after",
                                Some("Longer keeps the first reply after a break fast.".into()),
                                false,
                            ))
                            .child(segmented_control(
                                "onboard-idle-timeout-choice",
                                "onboard-idle-timeout-choice",
                                "Stop an idle agent after",
                                &self.draft.idle_agent_minutes.to_string(),
                                &minute_options,
                                move |value, _, cx| {
                                    let _ = timeout.update(cx, |this, cx| {
                                        if let Ok(minutes) = value.parse() {
                                            this.draft.idle_agent_minutes = minutes;
                                        }
                                        cx.notify();
                                    });
                                },
                            )),
                    ),
            )
            .child(help(
                "Changing a Claude Code session's model, effort or plan mode keeps its agent ready. Settings → Performance has more choices.",
            ))
            .into_any_element()
    }

    // ---- Projects --------------------------------------------------------

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add project".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await {
                let _ = this.update(cx, |this, cx| {
                    for path in paths {
                        let mut candidate = super::discover::candidate(&path, "Chosen".into());
                        candidate.ticked = true;
                        let key = socode_core::files::path_key(&candidate.path);
                        match (this.draft.candidates.iter_mut())
                            .find(|c| socode_core::files::path_key(&c.path) == key)
                        {
                            Some(known) => known.ticked = true,
                            None => this.draft.candidates.push(candidate),
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn projects_step(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let again = self.mode.again();
        let filter = self.filter.read(cx).content.to_lowercase();
        let shown: Vec<usize> = (0..self.draft.candidates.len())
            .filter(|ix| {
                let c = &self.draft.candidates[*ix];
                filter.is_empty()
                    || c.name.to_lowercase().contains(&filter)
                    || c.path.to_lowercase().contains(&filter)
            })
            .collect();
        let home = self.home.to_string_lossy().into_owned();
        let rows = shown.iter().enumerate().map(|(n, &ix)| {
            let c = &self.draft.candidates[ix];
            let path = match c.path.strip_prefix(&home) {
                Some(rest) if !home.is_empty() => format!("~{rest}"),
                _ => c.path.clone(),
            };
            let toggle = move |this: &mut Self, cx: &mut Context<Self>| {
                if let Some(c) = this.draft.candidates.get_mut(ix) {
                    c.ticked = !c.ticked;
                }
                cx.notify();
            };
            let weak = cx.entity().downgrade();
            row(SharedString::from(format!("onboard-project-{ix}")), n == 0)
                .debug_selector(move || format!("onboard-project-{ix}"))
                .cursor_pointer()
                .hover(|s| s.bg(content(0.03)))
                .child(check(
                    SharedString::from(format!("onboard-project-check-{ix}")),
                    format!("Add {} to the sidebar", c.name),
                    c.ticked,
                    false,
                    move |_, cx| {
                        let _ = weak.update(cx, |this, cx| toggle(this, cx));
                    },
                ))
                .child(tile(match c.techs.first() {
                    Some(tech) => controls::tech_icon(tech, 14.),
                    None => icon("folder", 14.).into_any_element(),
                }))
                .child(label(c.name.clone(), Some(path.into()), true))
                .child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .children(c.techs.iter().map(|t| controls::tech_icon(t, 12.))),
                )
                .child(
                    div()
                        .w(px(96.))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(px(11.5))
                        .text_color(content(0.4))
                        .child(c.note.clone()),
                )
                .on_click(cx.listener(move |this, _, _, cx| toggle(this, cx)))
        });
        let empty = self.draft.candidates.is_empty();
        div()
            .child(heading(
                "Projects",
                if again {
                    "Ticked ones are in your sidebar. Untick to take a project out of the sidebar; its sessions are kept."
                } else {
                    "Only the ones you tick go into the sidebar. These are the Git repositories found in your usual folders."
                },
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mb(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .h(px(30.))
                            .px(px(8.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(content(0.12))
                            .bg(content(0.04))
                            .child(icon("search", 13.))
                            .child(div().flex_1().child(self.filter.clone())),
                    )
                    .child(
                        small_button("onboard-choose-folder", "Choose folder…")
                            .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                    ),
            )
            .child(
                list()
                    .children(rows)
                    .when(empty, |d| {
                        d.child(row("onboard-projects-empty", true).child(label(
                            "No Git repositories found yet.",
                            Some("Choose a folder to add one.".into()),
                            false,
                        )))
                    }),
            )
            .child(help(
                "Looked in ~/Dev, ~/Projects and ~/code, and in folders SOCode already knows.",
            ))
            .into_any_element()
    }

    // ---- Project setup ---------------------------------------------------

    /// Opens the missing fields of a found database, or closes them.
    pub(crate) fn toggle_fix(
        &mut self,
        project: &str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .fix
            .as_ref()
            .is_some_and(|f| f.project == project && f.index == index)
        {
            self.fix = None;
            cx.notify();
            return;
        }
        let Some(pick) = (self.draft.setups.get(project)).and_then(|s| s.databases.get(index))
        else {
            return;
        };
        let fields = (pick.found.missing.iter())
            .map(|missing| {
                let missing = *missing;
                let input = cx.new(|cx| {
                    let placeholder = match missing {
                        Missing::Database => "app",
                        Missing::User => "readonly",
                        Missing::Password => "",
                    };
                    let mut input =
                        crate::input::Input::field(missing.label(), placeholder, content(0.35), cx);
                    input.set_secret(missing == Missing::Password);
                    input
                });
                (missing, input)
            })
            .collect::<Vec<_>>();
        if let Some((_, first)) = fields.first() {
            window.focus(&first.focus_handle(cx), cx);
        }
        self.fix = Some(Fix {
            project: project.to_owned(),
            index,
            fields,
            probe: Probe::Idle,
        });
        cx.notify();
    }

    /// The source being fixed, with what was typed.
    fn fixed_source(
        &self,
        cx: &Context<Self>,
    ) -> Option<(socode_core::db::source::DataSource, Option<String>)> {
        let fix = self.fix.as_ref()?;
        let pick = self
            .draft
            .setups
            .get(&fix.project)?
            .databases
            .get(fix.index)?;
        let mut source = pick.found.source.clone();
        let mut password = pick.found.password.clone();
        for (missing, input) in &fix.fields {
            let text = input.read(cx).content.trim().to_owned();
            if text.is_empty() {
                continue;
            }
            match missing {
                Missing::Database => source.database = text,
                Missing::User => source.user = text,
                Missing::Password => password = Some(text),
            }
        }
        Some((source, password))
    }

    fn test_fix(&mut self, cx: &mut Context<Self>) {
        let Some((source, password)) = self.fixed_source(cx) else {
            return;
        };
        if let Some(fix) = &mut self.fix {
            fix.probe = Probe::Running;
        }
        let work = socode_core::db::runtime::runtime().spawn(async move {
            let conn = socode_core::db::Connection::connect(&source, password.as_deref())
                .await
                .map_err(|e| e.message)?;
            conn.version().await.map_err(|e| e.message)
        });
        self.tasks.push(cx.spawn(async move |this, cx| {
            let outcome = work.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if let Some(fix) = &mut this.fix {
                    fix.probe = match outcome {
                        Ok(_) => Probe::Passed,
                        Err(message) => Probe::Failed(message),
                    };
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Done in the fix area: what was typed fills the source, and those
    /// fields are no longer missing.
    pub(crate) fn apply_fix(&mut self, cx: &mut Context<Self>) {
        let Some((source, password)) = self.fixed_source(cx) else {
            return;
        };
        let Some(fix) = self.fix.take() else {
            return;
        };
        let filled: Vec<Missing> = (fix.fields.iter())
            .filter(|(_, input)| !input.read(cx).content.trim().is_empty())
            .map(|(missing, _)| *missing)
            .collect();
        if let Some(pick) =
            (self.draft.setups.get_mut(&fix.project)).and_then(|s| s.databases.get_mut(fix.index))
        {
            pick.found.source = source;
            pick.found.password = password;
            pick.found.missing.retain(|m| !filled.contains(m));
            pick.ticked = true;
        }
        cx.notify();
    }

    pub(super) fn setup_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let _ = window;
        let again = self.mode.again();
        let chosen: Vec<(String, String, Option<String>)> = (self.draft.chosen().into_iter())
            .map(|c| (c.path.clone(), c.name.clone(), c.techs.first().cloned()))
            .collect();
        let page = div().child(heading(
            "Project setup",
            "What each project runs and which databases it uses, read from its files and your shell setup.",
        ));
        if chosen.is_empty() {
            return page
                .child(list().child(row("onboard-setup-none", true).child(label(
                    "No projects chosen.",
                    Some("Tick some in Projects to set them up here.".into()),
                    false,
                ))))
                .into_any_element();
        }
        let tab = self.tab.min(chosen.len() - 1);
        let (project, name, _) = chosen[tab].clone();
        let tabs = div().flex().flex_wrap().gap(px(6.)).mb(px(4.)).children(
            chosen.iter().enumerate().map(|(ix, (_, name, tech))| {
                controls::tab(SharedString::from(format!("onboard-tab-{ix}")), ix == tab)
                    .aria_label(SharedString::from(name.clone()))
                    .children(tech.as_ref().map(|t| controls::tech_icon(t, 14.)))
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = ix;
                        this.fix = None;
                        cx.notify();
                    }))
            }),
        );
        let Some(setup) = self.draft.setups.get(&project).cloned() else {
            return page.child(tabs).into_any_element();
        };
        if !setup.scanned {
            return page
                .child(tabs)
                .child(help(format!("Reading {name}…")))
                .into_any_element();
        }
        // Actions, by technology.
        let mut actions = div().child(section(
            "Actions",
            Some(
                if again {
                    "saved ones stay as they are"
                } else {
                    "add more later from the Actions menu"
                }
                .into(),
            ),
        ));
        if setup.techs.is_empty() {
            actions = actions.child(list().child(row("onboard-actions-none", true).child(label(
                format!("No actions found in {name}."),
                None,
                false,
            ))));
        }
        for (t, tech) in setup.techs.iter().enumerate() {
            actions = actions
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .mt(px(10.))
                        .mb(px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(13.))
                        .child(controls::tech_icon(&tech.icon, 14.))
                        .child(tech.name.clone())
                        .when(!tech.folder.is_empty(), |d| {
                            d.child(
                                div()
                                    .px(px(6.))
                                    .rounded(px(4.))
                                    .bg(content(0.06))
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(content(0.6))
                                    .child(format!("{}/", tech.folder)),
                            )
                        }),
                )
                .child(
                    list().children(tech.actions.iter().enumerate().map(|(a, pick)| {
                        let project = project.clone();
                        let weak = cx.entity().downgrade();
                        let s = &pick.suggestion;
                        let glyph: &'static str = crate::workspace::ACTION_ICONS
                            .iter()
                            .chain(["globe", "database", "wand", "terminal"].iter())
                            .find(|i| **i == s.icon)
                            .copied()
                            .unwrap_or("play");
                        row(
                            SharedString::from(format!("onboard-action-{t}-{a}")),
                            a == 0,
                        )
                        .child(check(
                            SharedString::from(format!("onboard-action-check-{t}-{a}")),
                            format!("Save {} as an action", s.name),
                            pick.ticked || pick.saved,
                            pick.saved,
                            move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    if let Some(pick) = (this.draft.setups.get_mut(&project))
                                        .and_then(|s| s.techs.get_mut(t))
                                        .and_then(|t| t.actions.get_mut(a))
                                    {
                                        pick.ticked = !pick.ticked;
                                    }
                                    cx.notify();
                                });
                            },
                        ))
                        .child(icon(glyph, 14.))
                        .child(label(s.name.clone(), Some(s.command.clone().into()), true))
                        .when(pick.saved, |d| d.child(controls::state(State::Saved)))
                        .when(!pick.saved && !s.why.is_empty(), |d| {
                            d.tooltip(tip(s.why.clone()))
                        })
                    })),
                );
        }
        if !setup.groups.is_empty() {
            actions = actions.child(div().mt(px(8.)).child(list().children(
                setup.groups.iter().enumerate().map(|(g, pick)| {
                    let project = project.clone();
                    let weak = cx.entity().downgrade();
                    row(SharedString::from(format!("onboard-group-{g}")), g == 0)
                        .child(check(
                            SharedString::from(format!("onboard-group-check-{g}")),
                            format!("Save the group {}", pick.group.name),
                            pick.ticked || pick.saved,
                            pick.saved,
                            move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    if let Some(pick) = (this.draft.setups.get_mut(&project))
                                        .and_then(|s| s.groups.get_mut(g))
                                    {
                                        pick.ticked = !pick.ticked;
                                    }
                                    cx.notify();
                                });
                            },
                        ))
                        .child(icon("queue-list", 14.))
                        .child(label(
                            format!("Group: {}", pick.group.name),
                            Some(pick.group.members.join(", then ").into()),
                            false,
                        ))
                        .when(pick.saved, |d| d.child(controls::state(State::Saved)))
                }),
            )));
        }
        // Databases.
        let mut databases = div().child(section(
            "Databases",
            Some("from .env files, docker-compose and your shell's rc files".into()),
        ));
        if setup.databases.is_empty() {
            databases = databases.child(list().child(
                row("onboard-databases-none", true).child(label(
                    format!("Nothing found in {name}."),
                    None,
                    false,
                )),
            ));
        } else {
            let mut card = list();
            for (ix, pick) in setup.databases.iter().enumerate() {
                card = card.child(self.database_row(&project, ix, pick, cx));
                let open = self
                    .fix
                    .as_ref()
                    .is_some_and(|f| f.project == project && f.index == ix);
                if open {
                    card = card.child(self.fix_area(cx));
                }
            }
            databases = databases.child(card).child(help(
                "Passwords go to your Keychain. A source marked with an orange sign cannot connect yet: click the sign to fill in what is missing.",
            ));
        }
        page.child(tabs)
            .child(actions)
            .child(databases)
            .into_any_element()
    }

    fn database_row(
        &self,
        project: &str,
        ix: usize,
        pick: &super::model::DbPick,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let source = &pick.found.source;
        let state =
            if pick.saved {
                controls::state(State::Saved)
            } else if pick.found.missing.is_empty() {
                controls::state(State::Ready)
            } else {
                let missing: Vec<&str> = pick.found.missing.iter().map(|m| m.label()).collect();
                let text = format!("{} missing", missing.join(", "));
                let target = project.to_owned();
                controls::state(State::Missing(text.clone()))
                    .debug_selector(move || format!("onboard-db-missing-{ix}"))
                    .role(Role::Button)
                    .aria_label(SharedString::from(format!("Fill in: {text}")))
                    .tooltip(tip("Fill in what is missing"))
                    .cursor_pointer()
                    .hover(|s| s.bg(content(0.07)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_fix(&target, ix, window, cx)
                    }))
            };
        let weak = cx.entity().downgrade();
        let target = project.to_owned();
        row(SharedString::from(format!("onboard-db-{ix}")), ix == 0)
            .child(check(
                SharedString::from(format!("onboard-db-check-{ix}")),
                format!("Save the data source {}", source.name),
                pick.ticked || pick.saved,
                pick.saved,
                move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(pick) = (this.draft.setups.get_mut(&target))
                            .and_then(|s| s.databases.get_mut(ix))
                        {
                            pick.ticked = !pick.ticked;
                        }
                        cx.notify();
                    });
                },
            ))
            .child(icon(
                if source.is_redis() {
                    "redis"
                } else {
                    "database"
                },
                14.,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(6.))
                            .child(div().truncate().child(source.name.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(content(0.4))
                                    .child(format!("{} · {}", source.kind.label(), pick.place())),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(10.5))
                            .font_family(crate::fonts::mono())
                            .text_color(content(0.4))
                            .child(pick.found.origin.clone()),
                    ),
            )
            .children((!pick.saved).then(|| self.database_agents(project, ix, source, cx)))
            .child(state)
            .into_any_element()
    }

    /// What agents may do with a database about to be saved; a click moves
    /// to the next choice. Writes ask first unless "never ask" is picked.
    fn database_agents(
        &self,
        project: &str,
        ix: usize,
        source: &socode_core::db::DataSource,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use socode_core::db::AgentAccess;
        let access = AgentAccess::of(source);
        let next = AgentAccess::ALL[(AgentAccess::ALL
            .iter()
            .position(|a| *a == access)
            .unwrap_or(0)
            + 1)
            % AgentAccess::ALL.len()];
        let target = project.to_owned();
        let label = format!("Agents: {}", access.label());
        div()
            .id(SharedString::from(format!("onboard-db-agents-{ix}")))
            .debug_selector(move || format!("onboard-db-agents-{ix}"))
            .role(Role::Button)
            .aria_label(SharedString::from(label.clone()))
            .tooltip(tip("What agents may do with it: click for the next choice"))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(22.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(content(0.12))
            .text_size(px(11.))
            .text_color(content(if access == AgentAccess::WriteUnasked {
                0.95
            } else {
                0.6
            }))
            .cursor_pointer()
            .hover(|s| s.bg(content(0.07)))
            .child(icon("bot", 12.))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(pick) =
                    (this.draft.setups.get_mut(&target)).and_then(|s| s.databases.get_mut(ix))
                {
                    next.apply(&mut pick.found.source);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn fix_area(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(fix) = &self.fix else {
            return div().into_any_element();
        };
        let (status, color): (SharedString, gpui::Hsla) = match &fix.probe {
            Probe::Idle => ("".into(), content(0.5)),
            Probe::Running => ("Connecting…".into(), content(0.5)),
            Probe::Passed => ("Connected".into(), controls::ok_color()),
            Probe::Failed(message) => (message.clone().into(), rgb(0xf87171).into()),
        };
        div()
            .debug_selector(|| "onboard-fix".into())
            .pl(px(35.))
            .pr(px(10.))
            .pt(px(10.))
            .pb(px(12.))
            .border_t_1()
            .border_color(content(0.08))
            .bg(content(0.02))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(fix.fields.iter().map(|(missing, input)| {
                        let id = missing.label().to_lowercase();
                        div()
                            .debug_selector(move || format!("onboard-fix-{id}"))
                            .w(px(220.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(missing.label()),
                            )
                            .child(
                                div()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(content(0.12))
                                    .bg(content(0.04))
                                    .px_2()
                                    .py(px(6.))
                                    .child(input.clone()),
                            )
                    })),
            )
            .child(
                div()
                    .mt(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(color)
                            .child(status),
                    )
                    .child(
                        small_button("onboard-fix-cancel", "Cancel").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.fix = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        small_button("onboard-fix-test", "Test connection")
                            .on_click(cx.listener(|this, _, _, cx| this.test_fix(cx))),
                    )
                    .child(
                        crate::settings::widgets::primary_button("onboard-fix-done", "Done", false)
                            .child("Done")
                            .on_click(cx.listener(|this, _, _, cx| this.apply_fix(cx))),
                    ),
            )
            .into_any_element()
    }

    // ---- Connections -----------------------------------------------------

    pub(super) fn connections_step(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let github = match &self.github {
            None => ("Checking the gh CLI…".to_owned(), None),
            Some(None) => (
                "Install the GitHub CLI and run gh auth login to see pull requests and checks next to your sessions.".to_owned(),
                None,
            ),
            Some(Some(None)) => (
                "The gh CLI is not signed in: run gh auth login in a terminal.".to_owned(),
                None,
            ),
            Some(Some(Some(login))) => (
                if login.is_empty() {
                    "Signed in with the gh CLI · pull requests and checks next to your sessions"
                        .to_owned()
                } else {
                    format!(
                        "Signed in with the gh CLI as {login} · pull requests and checks next to your sessions"
                    )
                },
                Some(()),
            ),
        };
        let connected = |id: &'static str| {
            controls::state(State::Ready)
                .debug_selector(move || id.to_owned())
                .child("")
        };
        let monday_connected = self.monday == Some(true);
        let monday_control = if monday_connected {
            connected("onboard-monday-connected").into_any_element()
        } else if self.draft.connect_monday {
            small_button("onboard-monday", "Connects after Done")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.draft.connect_monday = false;
                    cx.notify();
                }))
                .into_any_element()
        } else {
            small_button("onboard-monday", "Connect")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.draft.connect_monday = true;
                    cx.notify();
                }))
                .into_any_element()
        };
        // The first browser found with a profile, and its profiles.
        let profiles: Vec<(String, socode_core::browser::import::SourceBrowser, String)> = self
            .browsers
            .iter()
            .flatten()
            .flat_map(|b| {
                b.profiles
                    .iter()
                    .map(move |p| (p.name.clone(), b.browser, p.folder.clone()))
            })
            .collect();
        let picked = self.draft.import_browser.clone();
        let browser_row = match profiles.first() {
            None => row("onboard-browser", false)
                .child(tile(icon("globe", 14.)))
                .child(label(
                    "Bring over Chrome",
                    Some(
                        if self.browsers.is_none() {
                            "Looking for Chrome, Arc and Brave…"
                        } else {
                            "No Chrome, Arc or Brave profile found on this Mac."
                        }
                        .into(),
                    ),
                    false,
                ))
                .into_any_element(),
            Some((name, browser, folder)) => {
                let first = BrowserPick {
                    label: format!("{} · {name}", browser.label()),
                    browser: *browser,
                    folder: folder.clone(),
                };
                let on = picked.is_some();
                let this = cx.entity().downgrade();
                let shown = picked.clone().unwrap_or(first.clone());
                row("onboard-browser", false)
                    .child(tile(icon("globe", 14.)))
                    .child(label(
                        format!("Bring over {}", shown.browser.label()),
                        Some(
                            format!(
                                "Cookies and saved passwords from the {} profile",
                                shown.label
                            )
                            .into(),
                        ),
                        false,
                    ))
                    .child(switch_control(
                        "onboard-browser-switch",
                        "onboard-browser-switch".into(),
                        "Bring over a browser profile",
                        on,
                        false,
                        move |on, _, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.draft.import_browser = on.then(|| first.clone());
                                cx.notify();
                            });
                        },
                    ))
                    .into_any_element()
            }
        };
        let profile_rows = (picked.is_some() && profiles.len() > 1).then(|| {
            div().children(
                profiles
                    .iter()
                    .enumerate()
                    .map(|(ix, (name, browser, folder))| {
                        let pick = BrowserPick {
                            label: format!("{} · {name}", browser.label()),
                            browser: *browser,
                            folder: folder.clone(),
                        };
                        let on = picked.as_ref() == Some(&pick);
                        let this = cx.entity().downgrade();
                        row(SharedString::from(format!("onboard-profile-{ix}")), false)
                            .pl(px(44.))
                            .min_h(px(32.))
                            .child(radio(
                                SharedString::from(format!("onboard-profile-radio-{ix}")),
                                format!("Bring over {}", pick.label),
                                on,
                                move |_, cx| {
                                    let _ = this.update(cx, |this, cx| {
                                        this.draft.import_browser = Some(pick.clone());
                                        cx.notify();
                                    });
                                },
                            ))
                            .child(label(format!("{} · {name}", browser.label()), None, false))
                    }),
            )
        });
        let this = cx.entity().downgrade();
        div()
            .child(heading("Connections", "All optional; Settings has them later too."))
            .child(
                list()
                    .child(
                        row("onboard-github", true)
                            .child(tile(icon("git-branch", 14.)))
                            .child(label("GitHub", Some(github.0.into()), false))
                            .children(github.1.map(|_| connected("onboard-github-connected"))),
                    )
                    .child(
                        row("onboard-monday-row", false)
                            .child(tile(icon("kanban", 14.)))
                            .child(label(
                                "monday.com",
                                Some(
                                    "Start a session from an item and write its status back".into(),
                                ),
                                false,
                            ))
                            .child(monday_control),
                    )
                    .child(browser_row)
                    .children(profile_rows)
                    .child(
                        row("onboard-notifications", false)
                            .child(tile(icon("inbox", 14.)))
                            .child(label(
                                "Notifications",
                                Some("When an agent finishes or needs you".into()),
                                false,
                            ))
                            .child(switch_control(
                                "onboard-notifications-switch",
                                "onboard-notifications-switch".into(),
                                "Notifications",
                                self.draft.notifications,
                                false,
                                move |on, _, cx| {
                                    let _ = this.update(cx, |this, cx| {
                                        this.draft.notifications = on;
                                        cx.notify();
                                    });
                                },
                            )),
                    ),
            )
            .child(help(
                "monday.com connects with your personal API token after Done. The browser profile is brought over after Done; macOS may ask for Keychain access.",
            ))
            .into_any_element()
    }

    // ---- Layout ----------------------------------------------------------

    pub(super) fn layout_step(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let rows = SIDEBAR_APPS
            .iter()
            .enumerate()
            .map(|(ix, &(app, name, glyph, project))| {
                let place = self.draft.place(app).id();
                let options: &[(&'static str, &str)] = if project {
                    &[
                        ("top", "Sidebar"),
                        ("projects", "Each project"),
                        ("menu", "More menu"),
                    ]
                } else {
                    &[("top", "Sidebar"), ("menu", "More menu")]
                };
                let this = cx.entity().downgrade();
                let glyph = if app == "notes" { "note" } else { glyph };
                row(SharedString::from(format!("onboard-app-{app}")), ix == 0)
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.hovered_app = hovered.then_some(app);
                        cx.notify();
                    }))
                    .child(icon(glyph, 14.))
                    .child(div().flex_1().child(name))
                    .child(segmented_control(
                        &format!("onboard-place-{app}"),
                        &format!("onboard-place-{app}"),
                        name,
                        place,
                        options,
                        move |value, _, cx| {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(place) = SidebarPlace::from_id(value) {
                                    this.draft.set_place(app, place);
                                    this.hovered_app = Some(app);
                                }
                                cx.notify();
                            });
                        },
                    ))
            })
            .collect::<Vec<_>>();
        let this = cx.entity().downgrade();
        let browser = row("onboard-app-browser", false)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hovered_app = hovered.then_some("browser");
                cx.notify();
            }))
            .child(icon("globe", 14.))
            .child(div().flex_1().child("Browser"))
            .child(segmented_control(
                "onboard-place-browser",
                "onboard-place-browser",
                "Browser",
                if self.draft.browser { "on" } else { "off" },
                &[("on", "Mode bar"), ("off", "Hidden")],
                move |value, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.draft.browser = value == "on";
                        cx.notify();
                    });
                },
            ));
        let left = div()
            .child(section("Where each one goes", None).mt_0())
            .child(list().children(rows).child(browser))
            .child(help(
                "Sidebar: a row at the top. Each project: an icon on every project's row that opens it for that project. More menu: tucked in the ⋯ beside Projects. The browser has its own button on the mode bar at the sidebar's foot; Hidden takes it away.",
            ));
        let right = div()
            .child(section("Preview", None).mt_0())
            .child(self.layout_preview());
        div()
            .child(heading(
                "Layout",
                "Choose where each part of SOCode lives. The preview on the right is your sidebar.",
            ))
            .child(two_columns(left, right, 300.))
            .into_any_element()
    }

    /// The sidebar as the choices would draw it, in a miniature window.
    fn layout_preview(&self) -> AnyElement {
        let glow = self.hovered_app;
        let spot = move |d: Div, app: &str| {
            if glow == Some(app) {
                d.bg(accent_color().opacity(0.16))
                    .border_1()
                    .border_color(accent_color())
                    .text_color(content(1.))
            } else {
                d.border_1().border_color(gpui::transparent_black())
            }
        };
        let mini = |glyph: &'static str, text: &str| {
            div()
                .h(px(24.))
                .px(px(7.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(11.5))
                .text_color(content(0.75))
                .child(icon(glyph, 13.))
                .child(text.to_owned())
        };
        let apps = |place: SidebarPlace| -> Vec<(&'static str, &'static str, &'static str)> {
            SIDEBAR_APPS
                .iter()
                .filter(|(app, ..)| self.draft.place(app) == place)
                .map(|&(app, name, glyph, _)| {
                    (app, name, if app == "notes" { "note" } else { glyph })
                })
                .collect()
        };
        let (top, each, menu) = (
            apps(SidebarPlace::Top),
            apps(SidebarPlace::Projects),
            apps(SidebarPlace::Menu),
        );
        let mut names: Vec<String> = (self.draft.chosen().iter())
            .take(2)
            .map(|c| c.name.clone())
            .collect();
        if names.is_empty() {
            names.push("my-project".into());
        }
        let project = |name: &str| {
            div()
                .mt(px(8.))
                .p(px(4.))
                .rounded(px(9.))
                .border_1()
                .border_color(content(0.08))
                .child(
                    div()
                        .h(px(24.))
                        .px(px(5.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(icon("chevron-down-2", 11.).text_color(content(0.5)))
                        .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                        .child(div().flex().gap(px(2.)).children(each.iter().map(
                            |(app, _, glyph)| {
                                spot(
                                    div()
                                        .size(px(18.))
                                        .rounded(px(4.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(content(0.55)),
                                    app,
                                )
                                .child(icon(glyph, 11.))
                            },
                        ))),
                )
                .child(
                    mini("add-01", "New session")
                        .pl(px(20.))
                        .text_color(content(0.5)),
                )
        };
        preview_frame(
            440.,
            div()
                .size_full()
                .flex()
                .child(
                    div()
                        .w(px(196.))
                        .h_full()
                        .flex_shrink_0()
                        .px(px(7.))
                        .py(px(9.))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .bg(rail_color())
                        .border_r_1()
                        .border_color(content(0.06))
                        .child(mini("search", "Search"))
                        .children(
                            top.iter()
                                .map(|(app, name, glyph)| spot(mini(glyph, name), app)),
                        )
                        .child(
                            div()
                                .mt(px(10.))
                                .h(px(20.))
                                .px(px(7.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(10.5))
                                .text_color(content(0.45))
                                .child("Projects")
                                .child(icon("more-horizontal", 12.)),
                        )
                        .when(!menu.is_empty(), |d| {
                            d.child(
                                div()
                                    .ml(px(12.))
                                    .mb(px(2.))
                                    .pl(px(6.))
                                    .border_l_1()
                                    .border_color(content(0.12))
                                    .children(menu.iter().map(|(app, name, glyph)| {
                                        spot(mini(glyph, name).text_color(content(0.5)), app)
                                    })),
                            )
                        })
                        .children(names.iter().map(|n| project(n)))
                        // The mode bar sits at the sidebar's foot, as in the app.
                        .child(
                            div()
                                .mt_auto()
                                .pt(px(6.))
                                .border_t_1()
                                .border_color(content(0.07))
                                .flex()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .h(px(22.))
                                        .px(px(8.))
                                        .rounded(px(6.))
                                        .flex()
                                        .items_center()
                                        .bg(content(0.08))
                                        .text_size(px(10.5))
                                        .child("Dev"),
                                )
                                .when(self.draft.browser, |d| {
                                    d.child(
                                        spot(
                                            div()
                                                .h(px(22.))
                                                .px(px(8.))
                                                .rounded(px(6.))
                                                .flex()
                                                .items_center()
                                                .text_size(px(10.5))
                                                .text_color(content(0.6)),
                                            "browser",
                                        )
                                        .child("Browser"),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .flex_col()
                        .bg(pane_fill())
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .w(px(90.))
                                        .h(px(28.))
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(content(0.12))
                                        .bg(composer_fill()),
                                ),
                        ),
                ),
        )
    }

    // ---- Done ------------------------------------------------------------

    /// A first launch's summary: what SOCode will set up.
    fn summary(&self, changes: &[Change]) -> Vec<(&'static str, String)> {
        let mut lines = Vec::new();
        let projects: Vec<String> = (self.draft.chosen().iter())
            .map(|c| c.name.clone())
            .collect();
        lines.push((
            "folder",
            match projects.len() {
                0 => "No projects yet: add one from the sidebar any time".to_owned(),
                1 => format!("1 project in the sidebar: {}", projects[0]),
                n => format!("{n} projects in the sidebar: {}", projects.join(", ")),
            },
        ));
        let actions = (changes.iter())
            .filter(|c| matches!(c, Change::AddAction { .. }))
            .count();
        let groups: Vec<&str> = (changes.iter())
            .filter_map(|c| match c {
                Change::AddGroup { group, .. } => Some(group.name.as_str()),
                _ => None,
            })
            .collect();
        if actions > 0 || !groups.is_empty() {
            let mut line = format!(
                "{actions} {}",
                if actions == 1 { "action" } else { "actions" }
            );
            match groups.len() {
                0 => {}
                1 => line.push_str(&format!(" and the {} group", groups[0])),
                n => line.push_str(&format!(" and {n} groups")),
            }
            lines.push(("play", line));
        }
        let databases = (changes.iter())
            .filter(|c| matches!(c, Change::AddDatabase { .. }))
            .count();
        if databases > 0 {
            lines.push((
                "database",
                format!(
                    "{databases} {}; passwords in your Keychain",
                    if databases == 1 {
                        "database"
                    } else {
                        "databases"
                    }
                ),
            ));
        }
        if let Some(agent) = &self.draft.default_agent {
            lines.push((
                "bot",
                format!("New sessions use {}", Kind::from_id(agent).label()),
            ));
        }
        let look = &self.draft.appearance;
        let theme = crate::settings::theme_options()
            .into_iter()
            .find(|(id, ..)| *id == look.theme)
            .map_or_else(|| look.theme.clone(), |(_, name, ..)| name);
        lines.push((
            "palette",
            format!(
                "{theme}, {}, {}%{}",
                look.mode,
                look.scale,
                if look.photo.is_some() {
                    ", your photo behind chats"
                } else {
                    ""
                }
            ),
        ));
        for change in changes {
            if matches!(change, Change::ConnectMonday | Change::ImportBrowser(_)) {
                lines.push(change.line());
            }
        }
        lines
    }

    pub(super) fn done_step(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let changes = self.changes();
        let line_row = |ix: usize, (glyph, text): (&'static str, String)| {
            row(SharedString::from(format!("onboard-change-{ix}")), ix == 0)
                .debug_selector(move || format!("onboard-change-{ix}"))
                .child(icon(glyph, 14.))
                .child(div().flex_1().min_w_0().child(text))
        };
        if self.mode == Mode::First {
            let lines = self.summary(&changes);
            return div()
                .child(heading("All set", "Here is what SOCode will set up."))
                .child(
                    list().children(lines.into_iter().enumerate().map(|(ix, l)| line_row(ix, l))),
                )
                .child(
                    div()
                        .mt(px(20.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            crate::modal::primary_button("onboard-finish", "Open SOCode")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                        )
                        .child(
                            crate::modal::ghost_button("onboard-done-back", "Back")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                        ),
                )
                .child(help(
                    "Run Onboard from the command palette to come back here.",
                ))
                .into_any_element();
        }
        let count = changes.len();
        let mut card = list().children(
            changes
                .iter()
                .enumerate()
                .map(|(ix, change)| line_row(ix, change.line())),
        );
        if count == 0 {
            card = card.child(line_row(0, ("check", "Nothing changed".to_owned())));
        }
        if !matches!(self.mode, Mode::Project(_)) {
            card = card.child(
                line_row(
                    count.max(1),
                    ("check", super::model::unchanged(&self.saved, &self.draft)),
                )
                .text_color(content(0.5)),
            );
        }
        div()
            .child(heading(
                "Your changes",
                "Only these are saved. Everything else stays exactly as it was.",
            ))
            .child(card)
            .child(
                div()
                    .mt(px(20.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        crate::modal::primary_button("onboard-save", "Save changes")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                    )
                    .child(
                        crate::modal::ghost_button("onboard-discard", "Discard")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.discard(cx))),
                    ),
            )
            .into_any_element()
    }
}

/// Chat bubbles in the preview take at most 70% of its width.
fn relative_width() -> gpui::DefiniteLength {
    gpui::relative(0.7)
}
