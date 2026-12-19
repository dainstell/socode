//! The questions agents' `socode_db` calls ask the user: connecting to a
//! data source nothing is connected to yet, and running a writing statement.
//! The call waits in the bridge ([`db_bridge::asks`]) until the dialog is
//! answered; one dialog shows at a time and the rest wait their turn.
//!
//! Neither has a keyboard shortcut to allow: a keystroke meant for the
//! composer must never run a statement. Escape refuses.
use super::*;
use socode_core::db::{DbKind, format};
use socode_core::db_bridge::{self, Ask, AskEvent, AskKind};

/// The longest statement shown whole; a longer one is cut, and says so.
const MAX_SHOWN_CHARS: usize = 20_000;

/// A question waiting for the user, with its statement made readable.
pub(super) struct PendingAsk {
    pub ask: Ask,
    /// The statement, formatted, one entry per line with its colours.
    lines: Vec<(String, Vec<crate::syntax::HighlightSpan>)>,
    cut: bool,
}

impl PendingAsk {
    pub(super) fn new(ask: Ask) -> Self {
        let mut cut = false;
        let text = ask.statement.as_deref().map(|statement| {
            let statement = statement.trim();
            let mut text = match ask.source_kind {
                DbKind::Postgres => format::formatted(statement),
                DbKind::MongoDb | DbKind::Redis => statement.to_owned(),
            };
            if text.len() > MAX_SHOWN_CHARS {
                let mut end = MAX_SHOWN_CHARS;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
                cut = true;
            }
            text
        });
        let lines = text
            .map(|text| {
                let tag = match ask.source_kind {
                    DbKind::Postgres => "sql",
                    DbKind::MongoDb | DbKind::Redis => "js",
                };
                let mut highlighter = crate::syntax::LineHighlighter::new(None, Some(tag));
                text.lines()
                    .map(|line| {
                        let line = line.replace('\t', "    ");
                        let spans = highlighter.line(&line).unwrap_or_default();
                        (line, spans)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { ask, lines, cut }
    }
}

impl Shell {
    /// Listens for the bridge's questions for as long as the shell lives.
    pub(super) fn listen_for_database_asks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(asks) = db_bridge::asks() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = asks.recv().await {
                let alive = this.update(cx, |this, cx| {
                    match event {
                        AskEvent::Open(ask) => this.db_asks.push(PendingAsk::new(ask)),
                        // Answered, or the call stopped waiting.
                        AskEvent::Closed(id) => this.db_asks.retain(|p| p.ask.id != id),
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn answer_database_ask(&mut self, allow: bool, cx: &mut Context<Self>) {
        if self.db_asks.is_empty() {
            return;
        }
        let pending = self.db_asks.remove(0);
        pending.ask.answer(allow);
        self.db_ask_focus = None;
        cx.notify();
    }

    fn database_ask_session(&self, session: i64) -> Option<String> {
        self.session_summaries
            .get(&session)
            .map(|s| s.title.trim().to_owned())
            .filter(|title| !title.is_empty())
    }

    pub(super) fn database_ask_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pending = self.db_asks.first()?;
        let ask = pending.ask.clone();
        let waiting = self.db_asks.len() - 1;
        let focus = self
            .db_ask_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        if !focus.contains_focused(window, cx) {
            window.focus(&focus, cx);
        }
        let who = match self.database_ask_session(ask.session) {
            Some(title) => format!("An agent in “{title}”"),
            None => "An agent".to_owned(),
        };
        let write = ask.kind == AskKind::Write;
        let title = if write {
            format!("Run this statement on “{}”?", ask.source_name)
        } else {
            format!("Connect to “{}”?", ask.source_name)
        };
        let intro = if write {
            format!("{who} wants to change data. It commits at once and cannot be undone.")
        } else {
            format!("{who} wants to use this data source, and nothing is connected to it yet.")
        };
        let mut facts: Vec<(&'static str, String)> = vec![(
            "database",
            format!("{} · {}", ask.source_kind.label(), ask.endpoint),
        )];
        if let Some(tunnel) = &ask.tunnel
            && (!write || ask.connects)
        {
            facts.push(("git-branch-dot", format!("Opens its tunnel ({tunnel})")));
        }
        if write && ask.connects {
            facts.push(("database", "Also connects to it".to_owned()));
        }
        let fact = |(glyph, text): (&'static str, String)| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(content(0.65))
                .child(icon(glyph, 13.).text_color(content(0.45)))
                .child(div().min_w_0().truncate().child(text))
        };
        let production = ask.production.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(crate::modal::danger(0.12))
                .text_size(px(12.))
                .text_color(crate::modal::danger(1.))
                .child(icon("alert-circle", 13.).text_color(crate::modal::danger(1.)))
                .child("A production server.")
        });
        let statement = write.then(|| self.database_ask_statement(pending));
        let note = if write {
            "Change what agents may do in the footer's Database menu."
        } else {
            "Allowed until you disconnect it or quit SOCode."
        };
        let (allow_id, allow_label) = if write {
            ("database-ask-run", "Run statement")
        } else {
            ("database-ask-connect", "Connect")
        };
        let allow = if write && ask.production {
            crate::modal::danger_button(allow_id, allow_label)
        } else {
            crate::modal::primary_button(allow_id, allow_label)
        }
        .debug_selector(move || allow_id.into())
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| this.answer_database_ask(true, cx)));
        let refuse = crate::modal::ghost_button(
            "database-ask-refuse",
            if write {
                "Don’t run"
            } else {
                "Don’t allow"
            },
        )
        .debug_selector(|| "database-ask-refuse".into())
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| this.answer_database_ask(false, cx)));
        let card = crate::modal::card()
            .w(px(if write { 600. } else { 420. }))
            .debug_selector(|| "database-ask".into())
            .child(
                crate::modal::card_body()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(icon(if write { "pencil-edit" } else { "database" }, 18.))
                            .child(div().flex_1().min_w_0().child(crate::modal::title(title))),
                    )
                    .child(crate::modal::body(intro))
                    .children(production)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .children(facts.into_iter().map(fact)),
                    )
                    .children(statement)
                    .child(
                        crate::modal::actions()
                            .mt(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.))
                                    .text_color(content(0.4))
                                    .child(if waiting > 0 {
                                        format!(
                                            "{waiting} more question{} waiting. {note}",
                                            if waiting == 1 { "" } else { "s" }
                                        )
                                    } else {
                                        note.to_owned()
                                    }),
                            )
                            .child(refuse)
                            .child(allow),
                    ),
            );
        let entity = cx.weak_entity();
        Some(
            div()
                .absolute()
                .inset_0()
                .track_focus(&focus)
                .key_context("DatabaseAsk")
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.answer_database_ask(false, cx);
                    }
                }))
                // A press beside the card does not answer: the question
                // stays until a button or Escape answers it.
                .child(crate::modal::overlay("database-ask", card, move |_, cx| {
                    let _ = entity.update(cx, |_, cx| cx.notify());
                }))
                .into_any_element(),
        )
    }

    /// The statement, formatted and coloured, in a scrolling code box.
    fn database_ask_statement(&self, pending: &PendingAsk) -> AnyElement {
        let light = crate::theme::is_light();
        let rows = pending.lines.iter().map(|(line, spans)| {
            let styles: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> = if light {
                // The highlighter's palette is a dark theme's.
                Vec::new()
            } else {
                spans
                    .iter()
                    .map(|span| {
                        (
                            span.range.clone(),
                            gpui::HighlightStyle {
                                color: Some(gpui::rgb(span.color).into()),
                                ..Default::default()
                            },
                        )
                    })
                    .collect()
            };
            div().min_h(px(18.)).whitespace_nowrap().child(
                gpui::StyledText::new(SharedString::from(line.clone())).with_highlights(styles),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .id("database-ask-statement")
                    .debug_selector(|| "database-ask-statement".into())
                    .max_h(px(320.))
                    .overflow_scroll()
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(content(0.1))
                    .bg(content(0.04))
                    .font_family(crate::fonts::mono())
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(content(0.92))
                    .children(rows),
            )
            .when(pending.cut, |d| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(content(0.45))
                        .child("The statement is longer; only its start is shown."),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::window;
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    fn click(visual: &mut VisualTestContext, selector: &'static str) {
        let bounds = visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"));
        visual.simulate_click(bounds.center(), Modifiers::none());
        visual.run_until_parked();
    }

    #[gpui::test]
    fn a_write_shows_its_statement_formatted_and_runs_only_once_allowed(cx: &mut TestAppContext) {
        let (window, _, _) = window(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (write, written) = Ask::sample(
            AskKind::Write,
            "db_prod",
            Some("update users set active = false where id = 7"),
        );
        let (connect, connected) = Ask::sample(AskKind::Connect, "db_test", None);
        window
            .update(cx, |shell, _, cx| {
                shell.db_asks.push(PendingAsk::new(write));
                shell.db_asks.push(PendingAsk::new(connect));
                // Formatted: one clause a line.
                let lines: Vec<&str> = shell.db_asks[0]
                    .lines
                    .iter()
                    .map(|(l, _)| l.as_str())
                    .collect();
                assert!(lines.len() >= 3, "{lines:?}");
                assert!(
                    lines.iter().any(|l| l.trim_start().starts_with("where")
                        || l.trim_start().starts_with("WHERE"))
                );
                cx.notify();
            })
            .unwrap();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        assert!(visual.debug_bounds("database-ask-statement").is_some());
        // A press beside the card answers nothing.
        assert!(written.try_recv().is_err());
        click(visual, "database-ask-run");
        assert_eq!(written.try_recv(), Ok(true));
        // The next question takes its place, and is refused.
        assert!(visual.debug_bounds("database-ask-statement").is_none());
        click(visual, "database-ask-refuse");
        assert_eq!(connected.try_recv(), Ok(false));
        assert!(visual.debug_bounds("database-ask").is_none());
    }

    #[gpui::test]
    fn a_question_the_call_stopped_waiting_on_goes_away_and_dropping_one_refuses(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = window(cx);
        let (ask, answer) = Ask::sample(AskKind::Connect, "db_test", None);
        window
            .update(cx, |shell, _, cx| {
                shell.db_asks.push(PendingAsk::new(ask));
                // As `AskEvent::Closed` leaves it.
                shell.db_asks.retain(|p| p.ask.id != 1);
                cx.notify();
            })
            .unwrap();
        // Every copy dropped unanswered: the waiting call sees a refusal.
        assert!(matches!(
            answer.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }
}
