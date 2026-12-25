//! Select the rendered text, retaining byte anchors instead of shaped history.
use super::*;
use gpui::{
    AnyElement, App, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    MouseButton, Point, TextLayout, WeakEntity,
};
use std::{cell::RefCell, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Position {
    row: (usize, usize),
    byte: usize,
}
#[derive(Clone, Copy)]
enum Granularity {
    Character,
    Word,
    Paragraph,
}
struct Drag {
    origin: Point<Pixels>,
    anchor: Range<Position>,
    granularity: Granularity,
    moved: bool,
}
#[derive(Default)]
struct State {
    anchor: Option<Position>,
    head: Option<Position>,
    response: usize,
    quote: bool,
    drag: Option<Drag>,
    menu: Option<Point<Pixels>>,
    layouts: HashMap<((usize, usize), usize, usize), Fragment>,
}
struct Fragment {
    row: (usize, usize),
    response: usize,
    offset: usize,
    text: SharedString,
    row_text: SharedString,
    layout: TextLayout,
}
#[derive(Clone, Default)]
pub(super) struct Selection(Rc<RefCell<State>>);
#[derive(Clone)]
pub(crate) struct TextSelection {
    state: Selection,
    view: WeakEntity<TranscriptView>,
    row: (usize, usize),
    response: usize,
    offset: usize,
    quote: bool,
    row_text: Option<SharedString>,
    cursor: gpui::CursorStyle,
}
impl Selection {
    pub(super) fn hide_menu(&self) {
        let mut state = self.0.borrow_mut();
        state.menu = None;
        state.drag = None;
    }
    pub(super) fn clear_if_not_dragging(&self) {
        let dragging = self.0.borrow().drag.is_some();
        if !dragging {
            self.clear();
        }
    }
    pub(super) fn active(&self) -> bool {
        let state = self.0.borrow();
        state.drag.is_some() || state.menu.is_some() || state.anchor != state.head
    }
    pub(super) fn clear(&self) {
        let mut state = self.0.borrow_mut();
        state.anchor = None;
        state.head = None;
        state.drag = None;
        state.menu = None;
        state.layouts.clear();
    }
    pub(super) fn begin_frame(&self) {
        self.0.borrow_mut().layouts.clear();
    }
    fn range(
        &self,
        row: (usize, usize),
        response: usize,
        offset: usize,
        len: usize,
    ) -> Range<usize> {
        let s = self.0.borrow();
        let (Some(a), Some(b)) = (s.anchor, s.head) else {
            return 0..0;
        };
        if response != s.response {
            return 0..0;
        }
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if row < a.row || row > b.row {
            return 0..0;
        }
        let start = if row == a.row {
            a.byte.saturating_sub(offset).min(len)
        } else {
            0
        };
        let end = if row == b.row {
            b.byte.saturating_sub(offset).min(len)
        } else {
            len
        };
        start.min(end)..end
    }
}
const MENU_DELAY: std::time::Duration = std::time::Duration::from_millis(300);
/// The top centre of the selection's first line, as React anchors to the
/// range's first client rect rather than the pointer.
fn menu_anchor(state: &State) -> Option<Point<Pixels>> {
    let (a, b) = (state.anchor?, state.head?);
    let (start, end) = if a < b { (a, b) } else { (b, a) };
    let fragment = state.layouts.values().find(|f| {
        f.response == state.response
            && f.row == start.row
            && f.offset <= start.byte
            && start.byte < f.offset + f.text.len()
    })?;
    let top = fragment
        .layout
        .position_for_index(start.byte - fragment.offset)?;
    let right = (end.row == start.row && end.byte <= fragment.offset + fragment.text.len())
        .then(|| {
            fragment
                .layout
                .position_for_index(end.byte - fragment.offset)
        })
        .flatten()
        .filter(|p| p.y == top.y)
        .map_or(fragment.layout.bounds().right(), |p| p.x);
    Some(gpui::point((top.x + right) / 2., top.y))
}
fn snap(text: &str, byte: usize) -> usize {
    if byte >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .map(|(ix, _)| ix)
        .take_while(|ix| *ix <= byte)
        .last()
        .unwrap_or(0)
}
fn word(text: &str, byte: usize) -> Range<usize> {
    let at = if byte >= text.len() {
        text.grapheme_indices(true)
            .next_back()
            .map_or(0, |(ix, _)| ix)
    } else {
        snap(text, byte)
    };
    text.split_word_bound_indices()
        .find(|(ix, s)| *ix <= at && at < *ix + s.len())
        .map(|(ix, s)| ix..ix + s.len())
        .unwrap_or(at..at)
}
fn unit(text: &str, byte: usize, granularity: Granularity) -> Range<usize> {
    let byte = snap(text, byte);
    match granularity {
        Granularity::Character => byte..byte,
        Granularity::Word => word(text, byte),
        Granularity::Paragraph => {
            let start = text[..byte].rfind(['\n', '\t']).map_or(0, |ix| ix + 1);
            let end = text[byte..]
                .find(['\n', '\t'])
                .map_or(text.len(), |ix| byte + ix);
            start..end
        }
    }
}
impl TextSelection {
    pub(crate) fn with_text(mut self, text: SharedString) -> Self {
        self.row_text = Some(text);
        self
    }
    pub(crate) fn with_cursor(mut self, cursor: gpui::CursorStyle) -> Self {
        self.cursor = cursor;
        self
    }
    pub(crate) fn offset(&self, offset: usize) -> Self {
        let mut next = self.clone();
        next.offset += offset;
        next
    }
    pub(crate) fn has_selection(&self) -> bool {
        let state = self.state.0.borrow();
        state.anchor != state.head || state.drag.as_ref().is_some_and(|drag| drag.moved)
    }
    /// Drops an empty selection's anchor, so that the next ⇧-press starts a
    /// selection where it lands instead of extending one from the last click.
    pub(crate) fn forget_anchor(&self) {
        if !self.has_selection() {
            let mut state = self.state.0.borrow_mut();
            state.anchor = None;
            state.head = None;
        }
    }
    pub(crate) fn wrap(
        &self,
        text: SharedString,
        layout: TextLayout,
        child: AnyElement,
    ) -> AnyElement {
        let selection = self.clone();
        let click_layout = layout.clone();
        let click_text = text.clone();
        let row_text = self.row_text.clone().unwrap_or_else(|| text.clone());
        div()
            .relative()
            .cursor(self.cursor)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let byte = click_layout
                    .index_for_position(event.position)
                    .unwrap_or_else(|ix| ix);
                let byte = snap(&click_text, byte);
                let granularity = if event.click_count >= 3 {
                    Granularity::Paragraph
                } else if event.click_count == 2 {
                    Granularity::Word
                } else {
                    Granularity::Character
                };
                let range = unit(&row_text, selection.offset + byte, granularity);
                let _ = selection.view.update(cx, |view, cx| {
                    let mut state = selection.state.0.borrow_mut();
                    let start = Position {
                        row: selection.row,
                        byte: range.start,
                    };
                    let end = Position {
                        row: selection.row,
                        byte: range.end,
                    };
                    let extend = event.modifiers.shift
                        && state.anchor.is_some()
                        && state.response == selection.response;
                    let anchor = if extend {
                        let anchor = state.anchor.unwrap();
                        anchor..anchor
                    } else {
                        start..end
                    };
                    state.anchor = Some(anchor.start);
                    state.head = Some(if start < anchor.start { start } else { end });
                    state.response = selection.response;
                    state.quote = selection.quote;
                    state.drag = Some(Drag {
                        origin: event.position,
                        anchor,
                        granularity,
                        moved: false,
                    });
                    state.menu = None;
                    drop(state);
                    if let Some(focus) = &view.selection_focus {
                        window.focus(focus, cx)
                    }
                    cx.notify();
                });
            })
            .child(SelectedText {
                context: self.clone(),
                text,
                layout,
                child,
            })
            .into_any_element()
    }
}
struct SelectedText {
    context: TextSelection,
    text: SharedString,
    layout: TextLayout,
    child: AnyElement,
}
impl IntoElement for SelectedText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for SelectedText {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
        self.context.state.0.borrow_mut().layouts.insert(
            (self.context.row, self.context.response, self.context.offset),
            Fragment {
                row: self.context.row,
                response: self.context.response,
                offset: self.context.offset,
                text: self.text.clone(),
                row_text: self
                    .context
                    .row_text
                    .clone()
                    .unwrap_or_else(|| self.text.clone()),
                layout: self.layout.clone(),
            },
        );
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let selected = self.context.state.range(
            self.context.row,
            self.context.response,
            self.context.offset,
            self.text.len(),
        );
        if !selected.is_empty() {
            let bounds = self.layout.bounds();
            let height = self.layout.line_height();
            if let (Some(a), Some(b)) = (
                self.layout.position_for_index(selected.start),
                self.layout.position_for_index(selected.end),
            ) {
                let mut y = a.y;
                while y <= b.y {
                    let left = if y == a.y { a.x } else { bounds.left() };
                    let right = if y == b.y { b.x } else { bounds.right() };
                    if right > left {
                        window.paint_quad(gpui::fill(
                            Bounds::new(gpui::point(left, y), size(right - left, height)),
                            crate::theme::text_selection(),
                        ))
                    }
                    y += height;
                }
            }
        }
        self.child.paint(window, cx);
    }
}
impl TranscriptView {
    pub(super) fn selection_turn(&self) -> Option<usize> {
        let state = self.selection.0.borrow();
        state.menu?;
        self.messages
            .iter()
            .find(|m| m.start == state.response)
            .map(|m| m.turn)
    }
    pub(super) fn text_selection(
        &self,
        row: (usize, usize),
        response: usize,
        quote: bool,
        cx: &Context<Self>,
    ) -> Option<TextSelection> {
        (!self.document).then(|| TextSelection {
            state: self.selection.clone(),
            view: cx.weak_entity(),
            row,
            response,
            offset: 0,
            quote,
            row_text: None,
            cursor: gpui::CursorStyle::IBeam,
        })
    }
    pub(super) fn move_selection(
        &mut self,
        event: &gpui::MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = &self.code_drag {
            if event.pressed_button != Some(MouseButton::Left) {
                self.code_drag = None;
            } else {
                let moved = event.position.x - drag.start;
                let max = drag.handle.max_offset().x;
                let x = (drag.offset - moved * drag.ratio).clamp(-max, px(0.));
                drag.handle
                    .set_offset(gpui::point(x, drag.handle.offset().y));
                cx.notify();
            }
            return;
        }
        let mut state = self.selection.0.borrow_mut();
        let Some(drag) = state.drag.as_mut() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            state.drag = None;
            return;
        }
        if !drag.moved {
            let delta = event.position - drag.origin;
            if delta.x.abs().max(delta.y.abs()) < px(3.) {
                return;
            }
            drag.moved = true;
        }
        let anchor = drag.anchor.clone();
        let granularity = drag.granularity;
        let response = state.response;
        let hit = state
            .layouts
            .values()
            .filter(|f| f.response == response)
            .min_by(|a, b| {
                let distance = |f: &Fragment| {
                    let bounds = f.layout.bounds();
                    let dx = (bounds.left() - event.position.x)
                        .max(px(0.))
                        .max(event.position.x - bounds.right());
                    let dy = (bounds.top() - event.position.y)
                        .max(px(0.))
                        .max(event.position.y - bounds.bottom());
                    f32::from(dy) * 10000. + f32::from(dx)
                };
                distance(a).total_cmp(&distance(b))
            });
        if let Some(fragment) = hit {
            let byte = fragment
                .layout
                .index_for_position(event.position)
                .unwrap_or_else(|ix| ix);
            let range = unit(&fragment.row_text, fragment.offset + byte, granularity);
            let start = Position {
                row: fragment.row,
                byte: range.start,
            };
            let end = Position {
                row: fragment.row,
                byte: range.end,
            };
            let (anchor, head) = if start < anchor.start {
                (anchor.end, start)
            } else {
                (anchor.start, end)
            };
            if state.anchor != Some(anchor) || state.head != Some(head) {
                state.anchor = Some(anchor);
                state.head = Some(head);
                drop(state);
                cx.notify()
            }
        }
    }
    pub(super) fn finish_selection(
        &mut self,
        event: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.code_drag = None;
        let mut state = self.selection.0.borrow_mut();
        if state.drag.take().is_none() {
            return;
        }
        state.menu = None;
        let (anchor, head) = (state.anchor, state.head);
        drop(state);
        cx.notify();
        if anchor == head {
            return;
        }
        // Wait out a quick select-and-go before offering the menu, and drop
        // it if the selection moved on in the meantime.
        let fallback = event.position;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MENU_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                let mut state = this.selection.0.borrow_mut();
                if state.drag.is_some() || state.anchor != anchor || state.head != head {
                    return;
                }
                state.menu = Some(menu_anchor(&state).unwrap_or(fallback));
                drop(state);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn selected_text(&self) -> Option<String> {
        let state = self.selection.0.borrow();
        let (a, b) = (state.anchor?, state.head?);
        if a == b {
            return None;
        }
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        let mut parts = Vec::new();
        for row in self.rows.iter().filter(|row| {
            row.key >= a.row
                && row.key <= b.row
                && self.messages[row.message].start == state.response
        }) {
            let text = match &row.body {
                Body::Markdown(md) => crate::markdown::selection_text(md),
                Body::Plain(text) => text.to_string(),
                Body::Interjection(note) => note.text.clone(),
                _ => continue,
            };
            let start = if row.key == a.row {
                snap(&text, a.byte)
            } else {
                0
            };
            let end = if row.key == b.row {
                snap(&text, b.byte)
            } else {
                text.len()
            };
            if start <= end {
                parts.push(text[start..end].to_owned())
            }
        }
        let text = parts.join("\n").trim().to_owned();
        (!text.is_empty()).then_some(text)
    }
    pub(super) fn copy_selection(
        &mut self,
        _: &crate::input::Copy,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.stop_propagation()
        }
    }
    pub(super) fn selection_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.selection.0.borrow();
        let position = state.menu?;
        let quote = state.quote;
        let response = state.response;
        drop(state);
        let text = self.selected_text()?;
        let copy = text.clone();
        let note = text.clone();
        let turn = self
            .messages
            .iter()
            .find(|m| m.start == response)
            .map_or(response, |m| m.turn);
        let button = |id: &'static str, label: &'static str, glyph: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .items_center()
                .gap_2()
                .h(px(32.))
                .px_2p5()
                .rounded(px(8.))
                .text_size(px(13.))
                .hover(|s| s.bg(content(0.05)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(glyph, 14.))
                .child(label)
        };
        let panel = div()
            .id("transcript-selection-actions")
            .role(Role::Toolbar)
            .aria_label("Selected text actions")
            .p_1()
            .min_w(px(144.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                button("selection-copy", "Copy", "copy").on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        // Done: close the menu and drop the highlight.
                        this.selection.clear();
                        cx.notify();
                    },
                )),
            )
            .when(quote, |d| {
                d.child(
                    button("selection-chat", "Add to chat", "comment-add").on_click(cx.listener(
                        move |this, _, window, cx| {
                            if this.mono {
                                cx.emit(MonoResponseAction::Quote {
                                    text: text.clone(),
                                    window: window.window_handle(),
                                })
                            } else {
                                cx.emit(ResponseRequest::QuoteSelection { text: text.clone() })
                            }
                            this.selection.clear();
                            cx.notify();
                        },
                    )),
                )
            })
            .when(quote, |d| {
                d.child(
                    button("selection-note", "Add to notes", "response-note").on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.note_pending.insert(turn) {
                                cx.emit(ResponseRequest::SaveNote {
                                    turn,
                                    text: note.clone(),
                                    selection: true,
                                });
                                cx.notify()
                            }
                        }),
                    ),
                )
            })
            .when_some(
                self.note_feedback
                    .get(&turn)
                    .and_then(|result| result.as_ref().err()),
                |d, error| {
                    d.child(
                        div()
                            .id("selection-note-error")
                            .role(Role::Alert)
                            .max_w(px(280.))
                            .px_2p5()
                            .py_1()
                            .text_size(px(11.))
                            .text_color(rgb(0xf87171))
                            .child(format!("Could not save note: {error}")),
                    )
                },
            );
        let weak = cx.weak_entity();
        Some(
            popover("transcript-selection", Anchor::Point(position))
                .allow_outside_press()
                .side(Side::Top)
                .align(crate::popover::Align::Center)
                .child(panel)
                .on_dismiss(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.selection.0.borrow_mut().menu = None;
                        cx.notify()
                    });
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    #[gpui::test]
    fn rendered_selection_crosses_markdown_and_code_without_chrome_or_other_responses(
        cx: &mut TestAppContext,
    ) {
        let view = cx.new(|_| TranscriptView::new());
        view.update(cx,|view,cx|{
            view.patch(0,vec![Row{role:"assistant".into(),text:"Hello **café**.\n\n```rs\nlet x = 1;\n```\n\nTail".into(),first:true,sent_at:None},Row{role:"user".into(),text:"Next".into(),first:true,sent_at:None},Row{role:"assistant".into(),text:"Other response".into(),first:true,sent_at:None}],cx);
            let first=view.rows.iter().find(|row|matches!(&row.body,Body::Markdown(md) if crate::markdown::selection_text(md)=="Hello café.")).unwrap().key;
            let code=view.rows.iter().find(|row|matches!(&row.body,Body::Markdown(md) if matches!(md.part,Part::Code{..}))).unwrap().key;
            {let mut selection=view.selection.0.borrow_mut();selection.response=0;selection.quote=true;selection.anchor=Some(Position{row:first,byte:6});selection.head=Some(Position{row:code,byte:10});}
            assert_eq!(view.selected_text().as_deref(),Some("café.\nlet x = 1;"));
            {let mut selection=view.selection.0.borrow_mut();let anchor=selection.anchor;selection.anchor=selection.head;selection.head=anchor;}
            assert_eq!(view.selected_text().as_deref(),Some("café.\nlet x = 1;"));
            view.selection.clear();assert!(view.selected_text().is_none());
        });
    }
    #[test]
    fn selection_ranges_are_direction_independent_and_response_scoped() {
        let selection = Selection::default();
        {
            let mut state = selection.0.borrow_mut();
            state.response = 5;
            state.anchor = Some(Position {
                row: (5, 2),
                byte: 8,
            });
            state.head = Some(Position {
                row: (5, 0),
                byte: 3,
            });
        }
        assert_eq!(selection.range((5, 0), 5, 0, 10), 3..10);
        assert_eq!(selection.range((5, 1), 5, 0, 20), 0..20);
        assert_eq!(selection.range((5, 2), 5, 4, 20), 0..4);
        assert_eq!(selection.range((5, 1), 6, 0, 20), 0..0);
    }
    #[test]
    fn unicode_anchors_do_not_split_composed_graphemes() {
        assert_eq!(snap("e\u{301}🙂", 2), 0);
        assert_eq!(snap("e\u{301}🙂", 4), 3);
        assert_eq!(word("hello café", 7), 6..11);
    }

    #[gpui::test]
    fn clicking_copy_in_the_selection_menu_copies_the_selected_text(cx: &mut TestAppContext) {
        use gpui::{Bounds, VisualTestContext, WindowBounds, WindowOptions, point, size};
        let window = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(900.), px(600.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TranscriptView::new()),
            )
            .unwrap()
        });
        window
            .update(cx, |view, _, cx| {
                view.patch(
                    0,
                    vec![Row {
                        role: "assistant".into(),
                        text: "Alpha beta gamma.\n\nSecond paragraph here.".into(),
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                );
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                let first = view
                    .rows
                    .iter()
                    .find(|row| matches!(&row.body, Body::Markdown(md) if crate::markdown::selection_text(md) == "Alpha beta gamma."))
                    .unwrap()
                    .key;
                {
                    let mut state = view.selection.0.borrow_mut();
                    state.response = 0;
                    state.quote = true;
                    state.anchor = Some(Position { row: first, byte: 6 });
                    state.head = Some(Position { row: first, byte: 10 });
                    state.menu = Some(point(px(300.), px(200.)));
                }
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let copy = visual
            .debug_bounds("selection-copy")
            .expect("the menu is open");
        visual.simulate_click(copy.center(), Default::default());
        visual.run_until_parked();
        assert_eq!(
            visual
                .read_from_clipboard()
                .and_then(|c| c.text())
                .as_deref(),
            Some("beta"),
            "the click reaches the Copy button"
        );
        window
            .update(visual, |view, _, _| {
                assert!(
                    view.selection.0.borrow().menu.is_none(),
                    "copying closes the menu"
                );
                assert!(view.selected_text().is_none(), "and clears the selection");
            })
            .unwrap();
        assert!(visual.debug_bounds("selection-copy").is_none());
    }

    #[gpui::test]
    fn a_reply_link_opens_by_its_address_and_shift_click_opens_it_in_the_other_browser(
        cx: &mut TestAppContext,
    ) {
        use gpui::{
            Bounds, Modifiers, VisualTestContext, WindowBounds, WindowOptions, point, size,
        };
        // Where web links open has been answered with the default, so
        // the clicks below open rather than ask.
        cx.update(|cx| {
            cx.set_global(crate::settings::Preferences {
                browser_links_asked: true,
                ..Default::default()
            })
        });
        let window = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(900.), px(600.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TranscriptView::new()),
            )
            .unwrap()
        });
        window
            .update(cx, |view, _, cx| {
                // Mono's look names each prose row, so the test can find it.
                view.mono_mode("", 0, "Mono");
                view.patch(
                    0,
                    vec![Row {
                        role: "assistant".into(),
                        text:
                            "[localhost](http://localhost:3000/)\n\n[example](https://example.com/)"
                                .into(),
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                );
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        let keys: Vec<(usize, usize)> = window
            .update(cx, |view, _, _| {
                (view.rows.iter())
                    .filter(|row| matches!(&row.body, Body::Markdown(_)))
                    .map(|row| row.key)
                    .collect()
            })
            .unwrap();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let link = |visual: &mut VisualTestContext, ix: usize| {
            let (a, b) = keys[ix];
            let name: &'static str = format!("mono-prose-{a}-{b}").leak();
            let row = (visual.debug_bounds(name)).expect("the link's row is drawn");
            // The middle of its one line, below whatever space is above it.
            row.bottom_left() + point(px(6.), px(-12.))
        };
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        let queued = |visual: &mut VisualTestContext| {
            visual.update(|_, cx| crate::shell::browser_links::queued(cx))
        };
        let pane = cfg!(target_os = "macos");

        let local = link(visual, 0);
        visual.simulate_click(local, Default::default());
        visual.run_until_parked();
        let page = vec!["http://localhost:3000/".to_owned()];
        assert_eq!(queued(visual), if pane { page.clone() } else { Vec::new() });
        let web = link(visual, 1);
        visual.simulate_click(web, Default::default());
        visual.run_until_parked();
        assert_eq!(visual.opened_url().as_deref(), Some("https://example.com/"));

        // ⇧ right after a click opens the link rather than selecting up to it.
        visual.simulate_click(local, shift);
        visual.run_until_parked();
        assert_eq!(
            visual.opened_url().as_deref(),
            Some("http://localhost:3000/")
        );
        visual.simulate_click(web, shift);
        visual.run_until_parked();
        assert_eq!(queued(visual).len(), 2 * usize::from(pane));
        window
            .update(visual, |view, _, _| {
                assert!(view.selected_text().is_none(), "nothing got selected");
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_code_block_scrolls_back_left_after_scrolling_right(cx: &mut TestAppContext) {
        use gpui::{
            Bounds, ScrollDelta, ScrollWheelEvent, TouchPhase, VisualTestContext, WindowBounds,
            WindowOptions, point, size,
        };
        let window = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(700.), px(500.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TranscriptView::new()),
            )
            .unwrap()
        });
        let long = "x".repeat(300);
        window
            .update(cx, |view, _, cx| {
                view.patch(
                    0,
                    vec![Row {
                        role: "assistant".into(),
                        text: format!("Intro\n\n```bash\n{long}\nshort\n```\n\nOutro"),
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                );
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let start = visual.debug_bounds("code-lines").expect("a code block");
        let at = point(start.left() + px(100.), start.center().y);
        let wheel = |visual: &mut VisualTestContext, dx: f32| {
            visual.simulate_event(ScrollWheelEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
                ..Default::default()
            });
            visual.run_until_parked();
            visual.debug_bounds("code-lines").unwrap().left()
        };
        let right = wheel(visual, -150.);
        assert!(
            right < start.left(),
            "scrolls right: {right:?} vs {:?}",
            start.left()
        );
        let back = wheel(visual, 100.);
        assert!(
            back > right,
            "scrolls back left: {back:?} should be right of {right:?}"
        );
        let more = wheel(visual, 100.);
        assert!(more > back || more == start.left(), "{more:?} {back:?}");
        // A vertical wheel belongs to the chat: the block stays where it is.
        let resting = wheel(visual, -80.);
        for delta in [
            ScrollDelta::Lines(point(0., -3.)),
            ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ] {
            visual.simulate_event(ScrollWheelEvent {
                position: at,
                delta,
                ..Default::default()
            });
            visual.run_until_parked();
            assert_eq!(visual.debug_bounds("code-lines").unwrap().left(), resting);
        }
        // A real trackpad drifts a little vertically and reports gesture phases.
        let lines = |visual: &mut VisualTestContext, dx: f32| {
            visual.simulate_event(ScrollWheelEvent {
                position: at,
                delta: ScrollDelta::Lines(point(dx, 0.)),
                ..Default::default()
            });
            visual.run_until_parked();
            visual.debug_bounds("code-lines").unwrap().left()
        };
        let l_before = visual.debug_bounds("code-lines").unwrap().left();
        let l_right = lines(visual, -5.);
        assert!(
            l_right < l_before,
            "line wheel right {l_right:?} {l_before:?}"
        );
        let l_back = lines(visual, 3.);
        assert!(l_back > l_right, "line wheel back {l_back:?} {l_right:?}");
        let swipe = |visual: &mut VisualTestContext, dx: f32, dy: f32| {
            for phase in [
                TouchPhase::Started,
                TouchPhase::Moved,
                TouchPhase::Moved,
                TouchPhase::Ended,
            ] {
                visual.simulate_event(ScrollWheelEvent {
                    position: at,
                    delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                    touch_phase: phase,
                    ..Default::default()
                });
                visual.run_until_parked();
            }
            visual.debug_bounds("code-lines").unwrap().left()
        };
        let before = visual.debug_bounds("code-lines").unwrap().left();
        let swiped_right = swipe(visual, -60., 4.);
        assert!(
            swiped_right < before,
            "swipe right {swiped_right:?} < {before:?}"
        );
        let swiped_back = swipe(visual, 60., -4.);
        assert!(
            swiped_back > swiped_right,
            "swipe back {swiped_back:?} > {swiped_right:?}"
        );
        let swiped_back_again = swipe(visual, 60., 7.);
        assert!(
            swiped_back_again >= swiped_back,
            "{swiped_back_again:?} >= {swiped_back:?}"
        );
    }

    fn code_window(cx: &mut TestAppContext, code: &str) -> gpui::WindowHandle<TranscriptView> {
        use gpui::{Bounds, WindowBounds, WindowOptions, point, size};
        let window = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(700.), px(500.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TranscriptView::new()),
            )
            .unwrap()
        });
        let text = format!("Intro\n\n```bash\n{code}\n```\n\nOutro");
        window
            .update(cx, |view, _, cx| {
                view.patch(
                    0,
                    vec![Row {
                        role: "assistant".into(),
                        text,
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                );
            })
            .unwrap();
        for _ in 0..3 {
            window.update(cx, |_, _, cx| cx.notify()).unwrap();
            cx.refresh().unwrap();
            cx.run_until_parked();
        }
        window
    }

    #[gpui::test]
    fn a_code_block_shows_a_horizontal_bar_only_when_it_overflows_and_the_bar_drags(
        cx: &mut TestAppContext,
    ) {
        use gpui::{MouseButton, VisualTestContext, point};
        let fits = code_window(cx, "echo hi\nls -la");
        let visual = &mut VisualTestContext::from_window(fits.into(), cx);
        assert!(
            visual.debug_bounds("code-scrollbar").is_none(),
            "a block that fits has no bar"
        );
        let wide = code_window(cx, &format!("echo {}\nshort", "x".repeat(300)));
        let visual = &mut VisualTestContext::from_window(wide.into(), cx);
        let thumb = visual
            .debug_bounds("code-scrollbar")
            .expect("a wide block shows its bar");
        let before = visual.debug_bounds("code-lines").unwrap().left();
        let from = thumb.center();
        visual.simulate_mouse_down(from, MouseButton::Left, Default::default());
        visual.simulate_mouse_move(
            from + point(px(80.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.run_until_parked();
        let during = visual.debug_bounds("code-lines").unwrap().left();
        assert!(
            during < before,
            "dragging the bar scrolls the code: {during:?} < {before:?}"
        );
        let moved = visual.debug_bounds("code-scrollbar").unwrap();
        assert!(moved.left() > thumb.left(), "and the thumb follows");
        visual.simulate_mouse_up(
            from + point(px(80.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.run_until_parked();
    }

    fn numbered_lines(count: usize, wide_line: Option<usize>) -> String {
        (1..=count)
            .map(|n| {
                if wide_line == Some(n) {
                    format!("line {n:04} {}", "x".repeat(200))
                } else {
                    format!("line {n:04}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn tall_code_window(
        cx: &mut TestAppContext,
        lang: &str,
        code: &str,
        height: f32,
    ) -> gpui::WindowHandle<TranscriptView> {
        use gpui::{Bounds, WindowBounds, WindowOptions, point, size};
        let window = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(700.), px(height)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TranscriptView::new()),
            )
            .unwrap()
        });
        let text = format!("Intro\n\n```{lang}\n{code}\n```\n\nOutro");
        window
            .update(cx, |view, _, cx| {
                view.patch(
                    0,
                    vec![Row {
                        role: "assistant".into(),
                        text,
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                );
            })
            .unwrap();
        for _ in 0..3 {
            window.update(cx, |_, _, cx| cx.notify()).unwrap();
            cx.refresh().unwrap();
            cx.run_until_parked();
        }
        window
    }

    #[gpui::test]
    fn a_long_code_block_joins_its_parts_shares_horizontal_scroll_and_shows_one_bar(
        cx: &mut TestAppContext,
    ) {
        use gpui::{MouseButton, ScrollDelta, ScrollWheelEvent, VisualTestContext, point};
        let wide = tall_code_window(cx, "text", &numbered_lines(32, Some(5)), 1200.);
        wide.update(cx, |view, _, _| {
            assert_eq!(
                view.code_scrolls.len(),
                1,
                "both parts share one scroll handle"
            );
        })
        .unwrap();
        let visual = &mut VisualTestContext::from_window(wide.into(), cx);
        let part_0 = visual.debug_bounds("code-part-0").expect("first part");
        let part_1 = visual.debug_bounds("code-part-24").expect("second part");
        assert_eq!(part_1.top(), part_0.bottom(), "no gap between parts");

        let line_0 = visual.debug_bounds("code-line-0").expect("line 1");
        let line_24 = visual.debug_bounds("code-line-23").expect("line 24");
        let line_25 = visual.debug_bounds("code-line-24").expect("line 25");
        let line_32 = visual.debug_bounds("code-line-31").expect("line 32");
        assert_eq!(
            line_25.top() - line_24.top(),
            px(20.),
            "line 25 is one line height below line 24"
        );
        assert_eq!(line_25.top(), line_24.bottom());

        assert!(
            visual.debug_bounds("code-scrollbar-part-0").is_none(),
            "first part has no scrollbar"
        );
        let track = visual
            .debug_bounds("code-scrollbar-part-24")
            .expect("last part has the scrollbar");
        let thumb = visual
            .debug_bounds("code-scrollbar")
            .expect("scrollbar thumb");
        assert!(
            track.top() >= line_32.bottom(),
            "scrollbar sits below the last line: {track:?} vs {line_32:?}"
        );
        assert!(
            thumb.top() >= line_32.bottom(),
            "scrollbar thumb sits below the last line: {thumb:?} vs {line_32:?}"
        );

        let initial_0 = line_0.left();
        let initial_24 = line_25.left();
        assert_eq!(initial_0, initial_24);

        let at_first = point(part_0.left() + px(100.), line_0.center().y);
        visual.simulate_event(ScrollWheelEvent {
            position: at_first,
            delta: ScrollDelta::Pixels(point(px(-120.), px(0.))),
            ..Default::default()
        });
        visual.run_until_parked();
        let after_first_0 = visual.debug_bounds("code-line-0").unwrap().left();
        let after_first_24 = visual.debug_bounds("code-line-24").unwrap().left();
        assert!(
            after_first_0 < initial_0,
            "wheel over first part scrolls right: {after_first_0:?} < {initial_0:?}"
        );
        assert_eq!(
            after_first_0, after_first_24,
            "wheel over first part moves both parts equally"
        );

        let at_second = point(part_1.left() + px(100.), line_25.center().y);
        visual.simulate_event(ScrollWheelEvent {
            position: at_second,
            delta: ScrollDelta::Pixels(point(px(60.), px(0.))),
            ..Default::default()
        });
        visual.run_until_parked();
        let after_second_0 = visual.debug_bounds("code-line-0").unwrap().left();
        let after_second_24 = visual.debug_bounds("code-line-24").unwrap().left();
        assert!(
            after_second_0 > after_first_0,
            "wheel over second part scrolls back left: {after_second_0:?} > {after_first_0:?}"
        );
        assert_eq!(
            after_second_0, after_second_24,
            "wheel over second part moves both parts equally"
        );

        let thumb = visual.debug_bounds("code-scrollbar").unwrap();
        let from = thumb.center();
        visual.simulate_mouse_down(from, MouseButton::Left, Default::default());
        visual.simulate_mouse_move(
            from + point(px(80.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.run_until_parked();
        let after_drag_0 = visual.debug_bounds("code-line-0").unwrap().left();
        let after_drag_24 = visual.debug_bounds("code-line-24").unwrap().left();
        assert!(
            after_drag_0 < after_second_0,
            "dragging the bar scrolls the code: {after_drag_0:?} < {after_second_0:?}"
        );
        assert_eq!(
            after_drag_0, after_drag_24,
            "dragging the bar moves both parts equally"
        );
        visual.simulate_mouse_up(
            from + point(px(80.), px(0.)),
            MouseButton::Left,
            Default::default(),
        );
        visual.run_until_parked();

        let fits = tall_code_window(cx, "text", &numbered_lines(32, None), 1200.);
        let visual = &mut VisualTestContext::from_window(fits.into(), cx);
        assert!(
            visual.debug_bounds("code-scrollbar").is_none(),
            "a 32-line block that fits has no scrollbar"
        );
        assert!(visual.debug_bounds("code-scrollbar-part-0").is_none());
        assert!(visual.debug_bounds("code-scrollbar-part-24").is_none());
    }

    #[gpui::test]
    fn code_block_part_heights_add_up_to_one_header_lines_and_one_pair_of_paddings(
        cx: &mut TestAppContext,
    ) {
        use gpui::VisualTestContext;
        // One header (36px), header border (1px), top/bottom borders (2px), and
        // one pair of 10px paddings (20px) = 59px of chrome around N * 20px lines.
        const CHROME: f32 = 36. + 1. + 1. + 1. + 20.;
        for (count, parts) in [
            (24usize, vec!["code-part-0"]),
            (25, vec!["code-part-0", "code-part-24"]),
            (49, vec!["code-part-0", "code-part-24", "code-part-48"]),
        ] {
            let window = tall_code_window(cx, "text", &numbered_lines(count, None), 1400.);
            let visual = &mut VisualTestContext::from_window(window.into(), cx);
            let mut total = px(0.);
            let mut previous_bottom = None;
            for selector in &parts {
                let bounds = visual.debug_bounds(selector).expect(selector);
                if let Some(prev) = previous_bottom {
                    assert_eq!(bounds.top(), prev, "{count}-line parts touch without gap");
                }
                previous_bottom = Some(bounds.bottom());
                total += bounds.size.height;
            }
            assert_eq!(
                total,
                px(CHROME + count as f32 * 20.),
                "{count}-line fence height equals one header, lines, and one pair of paddings"
            );
            if count == 49 {
                let middle = visual.debug_bounds("code-part-24").unwrap();
                assert_eq!(
                    middle.size.height,
                    px(24. * 20.),
                    "a middle part has no header, border, or padding"
                );
            }
        }
    }

    #[gpui::test]
    fn selecting_across_code_block_parts_copies_without_a_blank_line(cx: &mut TestAppContext) {
        let view = cx.new(|_| TranscriptView::new());
        let code = numbered_lines(32, None);
        view.update(cx, |view, cx| {
            view.patch(
                0,
                vec![Row {
                    role: "assistant".into(),
                    text: format!("```text\n{code}\n```"),
                    first: true,
                    sent_at: None,
                }],
                cx,
            );
            let code_rows: Vec<_> = view
                .rows
                .iter()
                .filter(|row| {
                    matches!(
                        &row.body,
                        Body::Markdown(md) if matches!(md.part, Part::Code { .. })
                    )
                })
                .collect();
            assert_eq!(code_rows.len(), 2);
            let first_text = match &code_rows[0].body {
                Body::Markdown(md) => crate::markdown::selection_text(md),
                _ => unreachable!(),
            };
            let first_key = code_rows[0].key;
            let second_key = code_rows[1].key;
            let line_24_start = first_text.rfind("line 0024").unwrap();
            {
                let mut selection = view.selection.0.borrow_mut();
                selection.response = 0;
                selection.quote = true;
                selection.anchor = Some(Position {
                    row: first_key,
                    byte: line_24_start,
                });
                selection.head = Some(Position {
                    row: second_key,
                    byte: "line 0025".len(),
                });
            }
            assert_eq!(
                view.selected_text().as_deref(),
                Some("line 0024\nline 0025")
            );
        });
    }

    #[gpui::test]
    fn a_subagent_report_with_a_long_code_block_draws_without_panicking(cx: &mut TestAppContext) {
        use gpui::{
            Bounds, ScrollDelta, ScrollWheelEvent, VisualTestContext, WindowBounds, WindowOptions,
            point, size,
        };
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(700.), px(1200.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TranscriptView::new()),
            )
            .unwrap()
        });
        let code = numbered_lines(32, Some(5));
        let mut call = ToolCall::new("sub-1", "Agent");
        call.input = serde_json::json!({ "description": "Inspect code" }).to_string();
        call.output = format!("Report:\n\n```text\n{code}\n```");
        call.state = ToolState::Completed;
        window
            .update(cx, |view, _, cx| {
                view.fold_work = false;
                view.patch(
                    0,
                    vec![Row {
                        role: "tool".into(),
                        text: serde_json::to_string(&call).unwrap(),
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                );
                view.phases.insert(0, true);
                view.rebuild(0, cx);
                view.toggle_agent_part("agent:0:sub-1".into(), true, 0, cx);
            })
            .unwrap();
        for _ in 0..3 {
            window.update(cx, |_, _, cx| cx.notify()).unwrap();
            cx.refresh().unwrap();
            cx.run_until_parked();
        }
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let part_0 = visual.debug_bounds("code-part-0").expect("part 0");
        let line_0 = visual.debug_bounds("code-line-0").expect("line 1");
        let line_24 = visual
            .debug_bounds("code-line-23")
            .expect("part 0 last line drawn in subagent report");
        let line_25 = visual
            .debug_bounds("code-line-24")
            .expect("part 1 first line drawn in subagent report");
        assert_eq!(line_25.top() - line_24.top(), px(20.));
        assert!(visual.debug_bounds("code-scrollbar-part-0").is_none());
        assert!(visual.debug_bounds("code-scrollbar-part-24").is_some());

        // Horizontal scroll works across both parts inside the subagent report.
        let before_0 = line_0.left();
        visual.simulate_event(ScrollWheelEvent {
            position: point(part_0.left() + px(100.), line_0.center().y),
            delta: ScrollDelta::Pixels(point(px(-100.), px(0.))),
            ..Default::default()
        });
        visual.run_until_parked();
        let after_0 = visual.debug_bounds("code-line-0").unwrap().left();
        let after_24 = visual.debug_bounds("code-line-24").unwrap().left();
        assert!(after_0 < before_0);
        assert_eq!(after_0, after_24);

        // Focused subagent view draws the same code block without panicking.
        window
            .update(visual, |view, _, cx| {
                view.set_subagent_focus(Some("sub-1".into()), cx);
            })
            .unwrap();
        visual.run_until_parked();
        assert!(visual.debug_bounds("code-line-23").is_some());
        assert!(visual.debug_bounds("code-line-24").is_some());
    }

    #[gpui::test]
    fn a_very_long_code_block_stays_virtualized_and_new_parts_inherit_scroll_offset(
        cx: &mut TestAppContext,
    ) {
        use gpui::{
            Bounds, ScrollDelta, ScrollWheelEvent, VisualTestContext, WindowBounds, WindowOptions,
            point, size,
        };
        let window = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(700.), px(600.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TranscriptView::new()),
            )
            .unwrap()
        });
        let code = numbered_lines(3000, Some(1));
        window
            .update(cx, |view, _, cx| {
                view.patch(
                    0,
                    vec![Row {
                        role: "assistant".into(),
                        text: format!("```text\n{code}\n```"),
                        first: true,
                        sent_at: None,
                    }],
                    cx,
                );
                view.list.pause_following_tail();
                view.list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.),
                });
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();

        // Measure a single render pass: only the rows near the viewport are drawn.
        let (code_parts, target_ix) = window
            .update(cx, |view, _, cx| {
                let code_parts = view
                    .rows
                    .iter()
                    .filter(|row| {
                        matches!(
                            &row.body,
                            Body::Markdown(md) if matches!(md.part, Part::Code { .. })
                        )
                    })
                    .count();
                let target_ix = view
                    .rows
                    .iter()
                    .position(|row| {
                        matches!(
                            &row.body,
                            Body::Markdown(md)
                                if matches!(&md.part, Part::Code { lines, .. } if lines.start == 2400)
                        )
                    })
                    .expect("part starting at line 2400");
                view.rendered = 0;
                cx.notify();
                (code_parts, target_ix)
            })
            .unwrap();
        cx.refresh().unwrap();
        cx.run_until_parked();
        assert_eq!(code_parts, 125, "3000 lines split into 125 24-line parts");
        window
            .update(cx, |view, _, _| {
                assert!(
                    view.rendered > 0 && view.rendered < 20,
                    "only rows near the viewport were rendered, got {}",
                    view.rendered
                );
            })
            .unwrap();

        // Scroll horizontally at the top, then jump to a far-down part: it draws
        // with the same horizontal offset.
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let part_0 = visual.debug_bounds("code-part-0").expect("part 0");
        let line_0 = visual.debug_bounds("code-line-0").expect("line 1");
        let initial_left = line_0.left();
        visual.simulate_event(ScrollWheelEvent {
            position: point(part_0.left() + px(100.), line_0.center().y),
            delta: ScrollDelta::Pixels(point(px(-140.), px(0.))),
            ..Default::default()
        });
        visual.run_until_parked();
        let scrolled_left = visual.debug_bounds("code-line-0").unwrap().left();
        assert!(scrolled_left < initial_left);

        window
            .update(visual, |view, _, cx| {
                view.list.scroll_to(ListOffset {
                    item_ix: target_ix,
                    offset_in_item: px(0.),
                });
                cx.notify();
            })
            .unwrap();
        visual.refresh().unwrap();
        visual.run_until_parked();
        let far_line = visual
            .debug_bounds("code-line-2400")
            .expect("line 2401 scrolled into view");
        assert_eq!(
            far_line.left(),
            scrolled_left,
            "a part scrolled into view later shares the horizontal offset"
        );
    }
}
