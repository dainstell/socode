//! The standard modal: a light scrim that fades in, a frosted 16px card that
//! rises into place, and the dialog buttons every modal shares. Light themes
//! paint the card opaque. `window.prompt` renders through [`prompt_builder`],
//! so confirmations use the same card as every other modal.
use crate::theme::*;
use gpui::{
    Animation, AnimationElement, AnimationExt, App, Context, Div, ElementId, EventEmitter,
    FocusHandle, Focusable, FontWeight, Hsla, KeyDownEvent, MouseButton, PromptButton,
    PromptHandle, PromptLevel, PromptResponse, RenderablePromptHandle, Role, SharedString,
    Stateful, TextRun, Window, canvas, div, prelude::*, px,
};
use std::time::Duration;

pub(crate) const RADIUS: f32 = 16.;
/// Backdrop blur behind the card, in points.
const BLUR: f32 = 24.;
const ENTER: Duration = Duration::from_millis(200);
const RISE: f32 = 6.;
/// The card's rule, the same 10% hairline as popovers.
pub(crate) const BORDER: f32 = 0.1;
const CARD_WIDTH: f32 = 360.;
const CARD_BORDER: f32 = 1.;
const CARD_PADDING: f32 = 20.;
const CARD_CONTENT_WIDTH: f32 = CARD_WIDTH - 2. * CARD_BORDER - 2. * CARD_PADDING;
const ACTIONS_MARGIN_TOP: f32 = 20.;
const ACTION_GAP: f32 = 8.;
const BUTTON_PADDING_X: f32 = 14.;
const BUTTON_TEXT_SIZE: f32 = 13.;

fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// Dims the window just enough to separate the card while the content
/// behind keeps its colour through the blur.
pub(crate) fn scrim_color() -> Hsla {
    black(if is_light() { 0.18 } else { 0.35 })
}

/// Fades a full-window scrim in. The caller sizes and positions `scrim`
/// (usually `absolute().inset_0()`), and wires dismissal.
pub(crate) fn backdrop<E: Styled + IntoElement + 'static>(
    id: impl Into<ElementId>,
    scrim: E,
) -> AnimationElement<E> {
    scrim.with_animation(id, Animation::new(ENTER).with_easing(ease_out), |el, t| {
        let mut color = scrim_color();
        color.a *= t;
        el.bg(color)
    })
}

/// A full-window scrim layer, for a modal parent that is already
/// `absolute().inset_0()`. Add it before the card so the card paints above.
pub(crate) fn scrim(id: impl Into<ElementId>) -> AnimationElement<Div> {
    // Browser pages hide under it: GPUI cannot draw over them.
    backdrop(
        id,
        div()
            .absolute()
            .inset_0()
            .child(crate::browser::cover_element()),
    )
}

/// Lifts a modal overlay out of the pane that renders it, so its scrim covers
/// the whole window and a flex-centred card centres on the window rather than
/// the pane. Popovers opened inside it (priority 40 and up) still draw above.
pub(crate) fn window_overlay(window: &Window, overlay: impl IntoElement) -> impl IntoElement {
    let size = window.viewport_size();
    gpui::deferred(
        gpui::anchored()
            .position(gpui::point(px(0.), px(0.)))
            .child(
                div()
                    .relative()
                    .w(size.width)
                    .h(size.height)
                    // Browser pages hide under it: GPUI cannot draw over them.
                    .child(crate::browser::cover_element())
                    .child(overlay),
            ),
    )
    .with_priority(30)
}

/// Fades a card in while it rises a few points into place.
pub(crate) fn enter<E: Styled + IntoElement + 'static>(
    id: impl Into<ElementId>,
    card: E,
) -> AnimationElement<E> {
    card.with_animation(id, Animation::new(ENTER).with_easing(ease_out), |el, t| {
        el.relative().opacity(t).top(px(RISE * (1. - t)))
    })
}

/// The frosted (or, in light themes, opaque) fill painted behind a card's
/// content. Place it first inside a `relative()` card with matching corners.
pub(crate) fn surface(radius: f32) -> impl IntoElement {
    let light = is_light();
    let mut tint = pane_fill();
    tint.a = 0.55;
    let opaque = floating_fill();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // Glass over a web page takes the page's colours (`popover`).
            let light = light || crate::popover::over_page();
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            let quad = if light {
                gpui::fill(bounds, opaque)
            } else {
                gpui::fill(bounds, tint)
                    .border_color(gpui::backdrop_blur_marker(BLUR * window.scale_factor()))
            };
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            let quad = {
                let _ = (light, tint);
                gpui::fill(bounds, opaque)
            };
            window.paint_quad(quad.corner_radii(px(radius)));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A dialog card: frosted surface, hairline rule, soft shadow and `p-5`.
pub(crate) fn card() -> Div {
    div()
        .relative()
        .w(px(CARD_WIDTH))
        .rounded(px(RADIUS))
        .border(px(CARD_BORDER))
        .border_color(content(BORDER))
        .shadow(vec![
            gpui::BoxShadow::new(px(0.), px(24.), black(if is_light() { 0.12 } else { 0.3 }))
                .blur_radius(px(48.))
                .spread_radius(px(-12.)),
        ])
        .child(surface(RADIUS - CARD_BORDER))
        .text_color(content(1.))
}
/// The padded column inside a [`card`].
pub(crate) fn card_body() -> Div {
    div().relative().p(px(CARD_PADDING)).flex().flex_col()
}
pub(crate) fn title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(15.))
        .line_height(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(content(1.))
        .child(text.into())
}
pub(crate) fn body(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(content(0.6))
        .child(text.into())
}
/// The right-aligned button row closing a dialog.
pub(crate) fn actions() -> Div {
    div()
        .mt(px(ACTIONS_MARGIN_TOP))
        .flex()
        .justify_end()
        .items_center()
        .gap(px(ACTION_GAP))
}
/// The full-width button column closing a prompt whose buttons do not fit in one row.
fn stacked_actions() -> Div {
    div()
        .mt(px(ACTIONS_MARGIN_TOP))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(ACTION_GAP))
}

fn button_shell(id: impl Into<ElementId>, label: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(BUTTON_PADDING_X))
        .rounded(px(9.))
        .text_size(px(BUTTON_TEXT_SIZE))
        .whitespace_nowrap()
}
fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = label.into();
    button_shell(id, label.clone()).child(label)
}
fn style_ghost(button: Stateful<Div>) -> Stateful<Div> {
    button
        .text_color(content(0.6))
        .hover(|s| s.bg(content(0.07)).text_color(content(1.)))
}
fn style_primary(button: Stateful<Div>) -> Stateful<Div> {
    let mut ink = floating_fill();
    ink.a = 1.;
    button
        .bg(content(0.92))
        .text_color(ink)
        .font_weight(FontWeight::MEDIUM)
        .hover(|s| s.bg(content(0.8)))
}
fn style_danger(button: Stateful<Div>) -> Stateful<Div> {
    button
        .bg(danger(1.))
        .text_color(gpui::white())
        .font_weight(FontWeight::MEDIUM)
        .hover(|s| s.bg(danger(0.85)))
}
/// Quiet text that gains a soft wash on hover, for Cancel and the like.
pub(crate) fn ghost_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    style_ghost(button(id, label))
}
/// A quiet destructive action, like Delete beside Cancel.
pub(crate) fn danger_ghost_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    button(id, label)
        .text_color(danger(1.))
        .hover(|s| s.bg(danger(0.1)))
}
/// The filled confirming action: content ink with the inverse text.
pub(crate) fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    style_primary(button(id, label))
}
/// A destructive confirmation.
pub(crate) fn danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    style_danger(button(id, label))
}
/// Disables a dialog button without changing its size.
pub(crate) fn disabled(button: Stateful<Div>, disabled: bool) -> Stateful<Div> {
    if disabled {
        button.opacity(0.4)
    } else {
        button.cursor_pointer()
    }
}
/// A labelled one-line text field of a dialog.
pub(crate) fn field(
    label: &'static str,
    selector: &'static str,
    input: &gpui::Entity<crate::input::Input>,
    disabled: bool,
) -> gpui::AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(12.))
                .text_color(content(0.6))
                .child(label),
        )
        .child(
            div()
                .debug_selector(move || selector.to_owned())
                .h(px(32.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .border_1()
                .border_color(content(0.12))
                .bg(content(0.04))
                .when(disabled, |d| d.opacity(0.5))
                .child(div().flex_1().min_w_0().child(input.clone())),
        )
        .into_any_element()
}
pub(crate) fn danger(alpha: f32) -> Hsla {
    gpui::hsla(0., 0.66, if is_light() { 0.5 } else { 0.47 }, alpha)
}

/// Lays `card` over the window behind a fading scrim. A press on the scrim
/// calls `on_dismiss`; the card itself swallows presses.
pub(crate) fn overlay(
    id: &'static str,
    card: impl IntoElement,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    backdrop(
        SharedString::from(format!("{id}-scrim")),
        div()
            .id(SharedString::from(format!("{id}-overlay")))
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                on_dismiss(window, cx)
            })
            // Browser pages hide under it: GPUI cannot draw over them.
            .child(crate::browser::cover_element())
            .child(enter(
                SharedString::from(format!("{id}-card")),
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(card),
            )),
    )
}

/// `cx.set_prompt_builder` target: renders `window.prompt` as a standard
/// modal rather than a native sheet.
pub(crate) fn prompt_builder(
    level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let view = cx.new(|cx| Prompt {
        level,
        message: message.to_owned().into(),
        detail: detail.map(|d| d.to_owned().into()),
        actions: actions.to_vec(),
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

pub(crate) struct Prompt {
    level: PromptLevel,
    message: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    focus: FocusHandle,
}
impl EventEmitter<PromptResponse> for Prompt {}
impl Focusable for Prompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Prompt {
    /// Escape and the scrim choose Cancel, or the last answer like a sheet.
    fn cancel(&self) -> usize {
        self.actions
            .iter()
            .position(PromptButton::is_cancel)
            .unwrap_or(self.actions.len().saturating_sub(1))
    }
    /// Return chooses the first non-cancel answer, as AppKit's default button.
    fn default(&self) -> Option<usize> {
        self.actions.iter().position(|a| !a.is_cancel())
    }
    fn destructive(&self, label: &str) -> bool {
        self.level != PromptLevel::Info
            && [
                "delete", "remove", "discard", "revoke", "reset", "stop", "quit", "close",
            ]
            .iter()
            .any(|word| label.to_lowercase().starts_with(word))
    }
    fn action_font_weight(
        &self,
        ix: usize,
        default: Option<usize>,
        base_weight: FontWeight,
    ) -> FontWeight {
        if self.actions[ix].is_cancel() || Some(ix) != default {
            base_weight
        } else {
            FontWeight::MEDIUM
        }
    }
    /// Whether every action button fits in one row inside the card's content area.
    fn actions_fit_in_row(&self, default: Option<usize>, window: &Window) -> bool {
        let style = window.text_style();
        let base_font = style.font();
        let gaps = self.actions.len().saturating_sub(1) as f32 * ACTION_GAP;
        let buttons_width = self
            .actions
            .iter()
            .enumerate()
            .fold(px(0.), |sum, (ix, action)| {
                let label = action.label().clone();
                let mut font = base_font.clone();
                font.weight = self.action_font_weight(ix, default, base_font.weight);
                let run = TextRun {
                    len: label.len(),
                    font,
                    color: style.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(
                    label,
                    px(BUTTON_TEXT_SIZE),
                    std::slice::from_ref(&run),
                    None,
                );
                sum + line.width().ceil() + px(2. * BUTTON_PADDING_X)
            });
        buttons_width + px(gaps) <= px(CARD_CONTENT_WIDTH)
    }
    fn prompt_button(&self, ix: usize, default: Option<usize>, stacked: bool) -> Stateful<Div> {
        let action = &self.actions[ix];
        let label = action.label().clone();
        let id = ("prompt-action", ix);
        if stacked {
            let base = button_shell(id, label.clone()).w_full().min_w_0().child(
                div()
                    .debug_selector(move || format!("prompt-action-{ix}-label"))
                    .min_w_0()
                    .truncate()
                    .child(label.clone()),
            );
            if action.is_cancel() || Some(ix) != default {
                style_ghost(base)
            } else if self.destructive(&label) {
                style_danger(base)
            } else {
                style_primary(base)
            }
        } else if action.is_cancel() || Some(ix) != default {
            ghost_button(id, label)
        } else if self.destructive(&label) {
            danger_button(id, label)
        } else {
            primary_button(id, label)
        }
    }
    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let choice = match event.keystroke.key.as_str() {
            "escape" => Some(self.cancel()),
            "enter" => self.default(),
            _ => None,
        };
        if let Some(ix) = choice {
            cx.emit(PromptResponse(ix));
            cx.stop_propagation();
        }
    }
}
impl Render for Prompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let default = self.default();
        let stacked = !self.actions_fit_in_row(default, window);
        let mut order: Vec<usize> = (0..self.actions.len()).collect();
        if stacked {
            // Default on top, other non-cancel answers in caller order, Cancel last.
            order.sort_by_key(|ix| (self.actions[*ix].is_cancel(), *ix));
        } else {
            // Cancel sits on the left; the default answer is the rightmost.
            order.sort_by_key(|ix| (!self.actions[*ix].is_cancel(), std::cmp::Reverse(*ix)));
        }
        let buttons = order.into_iter().map(|ix| {
            self.prompt_button(ix, default, stacked)
                .debug_selector(move || format!("prompt-action-{ix}"))
                .cursor_pointer()
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(ix))))
        });
        let action_group = if stacked {
            stacked_actions().children(buttons)
        } else {
            actions().children(buttons)
        };
        let cancel = self.cancel();
        let card = card().child(
            card_body().child(
                div()
                    .debug_selector(|| "prompt-body".into())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(title(self.message.clone()))
                    .when_some(self.detail.clone(), |d, detail| {
                        d.child(body(detail).mt(px(6.)))
                    })
                    .child(action_group),
            ),
        );
        div()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Prompt")
            .on_key_down(cx.listener(Self::key))
            .child(overlay("prompt", card, {
                let entity = cx.weak_entity();
                move |_, cx| {
                    let _ = entity.update(cx, |_, cx| cx.emit(PromptResponse(cancel)));
                }
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn prompts_answer_with_keys_and_buttons_in_sheet_order(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_prompt_builder(prompt_builder));
        let window = cx.add_window(|_, _| gpui::Empty);
        let mut answer = window
            .update(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    "Delete?",
                    None,
                    &["Delete", "Cancel"],
                    cx,
                )
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert_eq!(answer.try_recv(), Ok(Some(1)));
        let mut answer = window
            .update(visual, |_, window, cx| {
                window.prompt(
                    PromptLevel::Info,
                    "Continue?",
                    Some("Detail"),
                    &["OK", "Cancel"],
                    cx,
                )
            })
            .unwrap();
        visual.run_until_parked();
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert_eq!(answer.try_recv(), Ok(Some(0)));
    }

    const LONG_ACTIONS: [&str; 3] = ["Open in SOCode", "Use Default Browser", "Cancel"];

    fn assert_inside(button: gpui::Bounds<gpui::Pixels>, body: gpui::Bounds<gpui::Pixels>) {
        assert!(
            button.left() >= body.left() && button.right() <= body.right(),
            "button {button:?} overflows content area horizontally {body:?}"
        );
        assert!(
            button.top() >= body.top() && button.bottom() <= body.bottom(),
            "button {button:?} overflows content area vertically {body:?}"
        );
    }

    #[gpui::test]
    fn long_prompt_buttons_stack_inside_the_card_content_area(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_prompt_builder(prompt_builder));
        let window = cx.add_window(|_, _| gpui::Empty);
        let _answer = window
            .update(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Info,
                    "Open web links in SOCode?",
                    None,
                    &LONG_ACTIONS,
                    cx,
                )
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();

        let body = visual.debug_bounds("prompt-body").unwrap();
        let open = visual.debug_bounds("prompt-action-0").unwrap();
        let browser = visual.debug_bounds("prompt-action-1").unwrap();
        let cancel = visual.debug_bounds("prompt-action-2").unwrap();

        assert_eq!(body.size.width, px(CARD_CONTENT_WIDTH));
        for button in [open, browser, cancel] {
            assert_inside(button, body);
            assert_eq!(button.left(), body.left());
            assert_eq!(button.size.width, body.size.width);
        }
        assert!(open.top() < browser.top());
        assert!(browser.top() < cancel.top());
        assert_eq!(browser.top() - open.bottom(), px(ACTION_GAP));
        assert_eq!(cancel.top() - browser.bottom(), px(ACTION_GAP));
    }

    #[gpui::test]
    fn short_prompt_buttons_stay_in_one_row_inside_the_card(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_prompt_builder(prompt_builder));
        let window = cx.add_window(|_, _| gpui::Empty);
        let _answer = window
            .update(cx, |_, window, cx| {
                window.prompt(PromptLevel::Info, "Continue?", None, &["OK", "Cancel"], cx)
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();

        let body = visual.debug_bounds("prompt-body").unwrap();
        let ok = visual.debug_bounds("prompt-action-0").unwrap();
        let cancel = visual.debug_bounds("prompt-action-1").unwrap();

        assert_inside(ok, body);
        assert_inside(cancel, body);
        assert_eq!(ok.top(), cancel.top());
        assert!(cancel.right() < ok.left());
        assert_eq!(ok.left() - cancel.right(), px(ACTION_GAP));
    }

    #[gpui::test]
    fn stacked_prompt_answers_match_keys_and_button_clicks(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_prompt_builder(prompt_builder));
        let window = cx.add_window(|_, _| gpui::Empty);
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);

        let mut answer = window
            .update(visual, |_, window, cx| {
                window.prompt(
                    PromptLevel::Info,
                    "Open web links in SOCode?",
                    None,
                    &LONG_ACTIONS,
                    cx,
                )
            })
            .unwrap();
        visual.run_until_parked();
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert_eq!(answer.try_recv(), Ok(Some(0)));

        let mut answer = window
            .update(visual, |_, window, cx| {
                window.prompt(
                    PromptLevel::Info,
                    "Open web links in SOCode?",
                    None,
                    &LONG_ACTIONS,
                    cx,
                )
            })
            .unwrap();
        visual.run_until_parked();
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert_eq!(answer.try_recv(), Ok(Some(2)));

        for (ix, selector) in ["prompt-action-0", "prompt-action-1", "prompt-action-2"]
            .into_iter()
            .enumerate()
        {
            let mut answer = window
                .update(visual, |_, window, cx| {
                    window.prompt(
                        PromptLevel::Info,
                        "Open web links in SOCode?",
                        None,
                        &LONG_ACTIONS,
                        cx,
                    )
                })
                .unwrap();
            visual.run_until_parked();
            visual.refresh().unwrap();
            let bounds = visual.debug_bounds(selector).unwrap();
            visual.simulate_click(bounds.center(), Default::default());
            visual.run_until_parked();
            assert_eq!(answer.try_recv(), Ok(Some(ix)));
        }
    }

    #[gpui::test]
    fn oversized_prompt_label_stays_inside_the_card_content_area(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_prompt_builder(prompt_builder));
        let window = cx.add_window(|_, _| gpui::Empty);
        let long =
            "A button label that is far longer than the three hundred and sixty point modal card";
        let untruncated = window
            .update(cx, |_, window, _| {
                let style = window.text_style();
                let mut font = style.font();
                font.weight = FontWeight::MEDIUM;
                let run = TextRun {
                    len: long.len(),
                    font,
                    color: style.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window
                    .text_system()
                    .shape_line(
                        long.into(),
                        px(BUTTON_TEXT_SIZE),
                        std::slice::from_ref(&run),
                        None,
                    )
                    .width()
            })
            .unwrap();
        let _answer = window
            .update(cx, |_, window, cx| {
                window.prompt(PromptLevel::Info, "Confirm?", None, &[long], cx)
            })
            .unwrap();
        cx.run_until_parked();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.refresh().unwrap();

        let body = visual.debug_bounds("prompt-body").unwrap();
        let button = visual.debug_bounds("prompt-action-0").unwrap();
        let label = visual.debug_bounds("prompt-action-0-label").unwrap();
        assert!(untruncated > body.size.width);
        assert_eq!(body.size.width, px(CARD_CONTENT_WIDTH));
        assert_inside(button, body);
        assert_eq!(button.size.width, body.size.width);
        assert_inside(label, button);
        assert_eq!(
            label.size.width,
            button.size.width - px(2. * BUTTON_PADDING_X)
        );
        assert!(label.size.width < untruncated);
    }
}
