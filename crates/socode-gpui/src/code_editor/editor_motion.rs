//! Caret movement in the editor beyond a character at a time: the column
//! Up and Down hold on to, pages, the bracket that matches. The rules are
//! in `code_editor::motion`.
use super::*;
use crate::code_editor::{indent::Lang, motion};

/// Lines kept between the caret and the edge of the view when a key
/// moves it up or down.
const SCROLL_MARGIN: f32 = 3.;

/// The columns that carets moving up and down are heading for. A caret is
/// known by the offset its last vertical move left it at.
#[derive(Default)]
pub(super) struct Goals {
    /// Set by a vertical move, for the caret move that carries it out.
    fresh: bool,
    held: Vec<(usize, f32)>,
}

impl Code {
    fn tab_width(&self) -> usize {
        self.indent.map_or(4, |style| style.width)
    }
    fn take_goal(&self, at: usize) -> Option<f32> {
        let mut goals = self.goals.borrow_mut();
        let found = goals.held.iter().position(|(offset, _)| *offset == at)?;
        Some(goals.held.swap_remove(found).1)
    }
    fn hold_goal(&self, at: usize, goal: f32) {
        let mut goals = self.goals.borrow_mut();
        goals.fresh = true;
        goals.held.push((at, goal));
        self.margin.set(true);
    }
    /// The margin a vertical move asked the view to keep, once.
    pub(super) fn scroll_margin(&self, line_height: f32, height: f32) -> f32 {
        if self.margin.take() && height >= line_height * (SCROLL_MARGIN * 2. + 4.) {
            line_height * SCROLL_MARGIN
        } else {
            0.
        }
    }
    pub(super) fn forget_goals(&self) {
        let mut goals = self.goals.borrow_mut();
        goals.fresh = false;
        goals.held.clear();
    }
}

impl Input {
    /// The caret moved: a move that was not up or down ends the columns
    /// being held.
    pub(in crate::input) fn settle_goals(&self) {
        if let Some(code) = &self.code {
            let mut goals = code.goals.borrow_mut();
            if goals.fresh {
                goals.fresh = false;
            } else {
                goals.held.clear();
            }
        }
    }
    /// A line up or down, holding the column the caret started from across
    /// lines too short to reach it.
    pub(in crate::input) fn code_vertical(&self, down: bool) -> usize {
        let code = self.code.as_ref().unwrap();
        let cursor = self.cursor();
        if code.wrap {
            let p = self.code_position(cursor);
            let x = code.take_goal(cursor).unwrap_or(p.x.as_f32());
            let y = p.y + self.line_height() * if down { 1. } else { -1. };
            let target = if y < px(0.) {
                cursor
            } else {
                self.code_index(point(px(x), y))
            };
            code.hold_goal(target, x);
            return target;
        }
        let tab = code.tab_width();
        let row = code.row(cursor);
        let col = code.take_goal(cursor).unwrap_or_else(|| {
            motion::column(&self.content[code.offsets[row]..cursor], tab) as f32
        });
        let mut row = if down {
            (row + 1).min(code.offsets.len() - 1)
        } else {
            row.saturating_sub(1)
        };
        while code.hidden(row) && row > 0 && row + 1 < code.offsets.len() {
            if down {
                row += 1;
            } else {
                row -= 1;
            }
        }
        let start = code.offsets[row];
        let end = code
            .offsets
            .get(row + 1)
            .map_or(self.content.len(), |s| s - 1);
        let target = start + motion::at_column(&self.content[start..end], col as usize, tab);
        code.hold_goal(target, col);
        target
    }
    /// Home in the editor: the start of the line's text, then of the line.
    pub(in crate::input) fn code_home(&self, start: usize) -> usize {
        let end = self.content[start..]
            .find('\n')
            .map_or(self.content.len(), |n| start + n);
        start
            + motion::home(
                &self.content[start..end],
                self.cursor().saturating_sub(start),
            )
    }
    pub(in crate::input) fn code_word(&self, right: bool) -> usize {
        if right {
            motion::word_right(&self.content, self.cursor())
        } else {
            motion::word_left(&self.content, self.cursor())
        }
    }
    pub(in crate::input) fn code_word_at(&self, at: usize) -> Range<usize> {
        motion::word_at(&self.content, at)
    }
    /// A view's height up or down, the view moving with the caret.
    fn page(&mut self, down: bool, select: bool, cx: &mut Context<Self>) {
        let Some(code) = &self.code else {
            return;
        };
        let line_height = self.line_height;
        let height = self.bounds.map_or(0., |b| b.size.height.as_f32());
        let step = ((height / line_height).floor() - 1.).max(1.) * line_height;
        let step = if down { step } else { -step };
        let cursor = self.cursor();
        let from = code.row(cursor);
        let y = code.top(code.display_row(cursor), line_height) + step;
        let row = code.display_row(code.offsets[code.row_at_y(y.max(0.))]);
        let last = code.offsets.len() - 1;
        let target = if down && code.display_row(cursor) == code.display_row(code.offsets[last]) {
            self.content.len()
        } else if !down && from == 0 {
            0
        } else {
            let tab = code.tab_width();
            let col = motion::column(&self.content[code.offsets[from]..cursor], tab);
            let start = code.offsets[row];
            let end = code
                .offsets
                .get(row + 1)
                .map_or(self.content.len(), |s| s - 1);
            start + motion::at_column(&self.content[start..end], col, tab)
        };
        let limit = (code.total() - height).max(0.);
        let scroll = (self.scroll_y.as_f32() + step).clamp(0., limit);
        self.collapse_carets();
        if select {
            self.select_to(target, cx);
        } else {
            self.move_to(target, cx);
        }
        self.scroll_y = px(scroll);
        self.user_scroll = self.user_scroll.wrapping_add(1);
    }
    pub(in crate::input) fn page_up(&mut self, _: &PageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.page(false, false, cx);
    }
    pub(in crate::input) fn page_down(
        &mut self,
        _: &PageDown,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page(true, false, cx);
    }
    pub(in crate::input) fn select_page_up(
        &mut self,
        _: &SelectPageUp,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page(false, true, cx);
    }
    pub(in crate::input) fn select_page_down(
        &mut self,
        _: &SelectPageDown,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page(true, true, cx);
    }
    pub(in crate::input) fn match_bracket(
        &mut self,
        _: &MatchBracket,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(code) = &self.code else {
            return;
        };
        let lang = Lang::for_path(&code.path);
        if let Some(to) = motion::matching(&self.content, self.cursor(), &lang) {
            self.collapse_carets();
            self.move_to(to, cx);
        }
    }
}
