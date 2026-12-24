//! What the editor shows to make code easier to read, worked out from its
//! own state: the declarations around the top of the view that stay pinned
//! there (sticky lines), the other places the word under the caret appears,
//! and the bracket that pairs with the one the caret touches.
use super::*;
use crate::code_editor::{
    indent::{Family, Lang},
    links, motion,
    symbols::{self, Symbol},
};

/// The most declarations that stay pinned at the top of the view.
const MAX_STICKY: usize = 5;

/// One declaration line pinned at the top of the view.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sticky {
    /// Zero-based row of the declaration's first line.
    pub(super) row: usize,
    /// Top of the pinned line from the top of the view. Above its slot when
    /// the declaration ends and the code below pushes it out.
    pub(super) y: f32,
    /// Where a press on the line puts the caret: the declaration's name.
    pub(super) target: usize,
}

impl Code {
    /// The declarations whose first line has scrolled out above the view
    /// while their body is still in it, outermost first.
    pub(super) fn sticky_lines(&self, scroll_y: f32, line_height: f32) -> Vec<Sticky> {
        let rows = self.offsets.len();
        let mut pinned = Vec::new();
        while pinned.len() < MAX_STICKY {
            let depth = pinned.len();
            let slot = depth as f32 * line_height;
            // The row just under the lines pinned so far.
            let below = self.row_at_y(scroll_y + slot + 1.);
            let chain = symbols::chain_at(&self.outline, self.offsets[below]);
            let Some(symbol) = chain.get(depth) else {
                break;
            };
            if symbol.row >= below || symbol.row >= rows {
                break;
            }
            // Its last line pushes it up as it leaves the view.
            let last = self.row(symbol.range.end).min(rows - 1);
            let bottom = self.top(last + 1, line_height) - scroll_y;
            let y = slot.min(bottom - line_height);
            if y <= -line_height {
                break;
            }
            pinned.push(Sticky {
                row: symbol.row,
                y,
                target: symbol.name_range.start,
            });
            if y < slot {
                break;
            }
        }
        pinned
    }
}

/// Whether the token at `at` is a comment or a string.
fn in_prose(tokens: &[crate::editor_analysis::Token], at: usize) -> bool {
    let first = tokens.partition_point(|t| t.to <= at);
    tokens.get(first).is_some_and(|token| {
        token.from <= at && (token.kind.contains("comment") || token.kind.contains("string"))
    })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The whole-word places of `word` in `text[window]` outside comments and
/// strings.
pub(super) fn occurrences(
    text: &str,
    window: Range<usize>,
    word: &str,
    tokens: &[crate::editor_analysis::Token],
) -> Vec<Range<usize>> {
    if word.is_empty() || window.start > window.end || window.end > text.len() {
        return Vec::new();
    }
    text[window.clone()]
        .match_indices(word)
        .map(|(at, _)| window.start + at)
        .filter(|&from| {
            let to = from + word.len();
            !text[..from].chars().next_back().is_some_and(is_word)
                && !text[to..].chars().next().is_some_and(is_word)
                && !in_prose(tokens, from)
        })
        .map(|from| from..from + word.len())
        .collect()
}

impl Input {
    /// The identifier whose other places are marked: the one under a bare
    /// caret, or one selected whole. Not in comments, strings or prose
    /// files, and not with several carets.
    pub(in crate::input) fn occurrence_word(&self) -> Option<Range<usize>> {
        let code = self.code.as_ref()?;
        if !code.carets.is_empty()
            || code.block.is_some()
            || code.analysis.tokens.is_empty()
            || matches!(Lang::for_path(&code.path).family, Family::Plain)
        {
            return None;
        }
        let range = if self.selection.is_empty() {
            links::word_at(&self.content, self.cursor())?
        } else {
            let range = self.selection.clone();
            if links::word_at(&self.content, range.start) != Some(range.clone()) {
                return None;
            }
            range
        };
        let word = &self.content[range.clone()];
        if word.starts_with(|c: char| c.is_numeric()) {
            return None;
        }
        let tokens = &code.analysis.tokens;
        let first = tokens.partition_point(|t| t.to <= range.start);
        if tokens.get(first).is_some_and(|token| {
            token.from <= range.start
                && ["comment", "string", "keyword"]
                    .iter()
                    .any(|kind| token.kind.contains(kind))
        }) {
            return None;
        }
        Some(range)
    }

    /// The word under the caret's places among the rows `rows`.
    pub(in crate::input) fn visible_occurrences(&self, rows: Range<usize>) -> Vec<Range<usize>> {
        let (Some(code), Some(range)) = (self.code.as_ref(), self.occurrence_word()) else {
            return Vec::new();
        };
        let Some(last) = rows.end.checked_sub(1).filter(|last| *last >= rows.start) else {
            return Vec::new();
        };
        let window = code.offsets[rows.start]..code.source_end(last, self.content.len());
        occurrences(
            &self.content,
            window,
            &self.content[range],
            &code.analysis.tokens,
        )
    }

    /// The bracket the caret touches and its partner, when there is a bare
    /// caret.
    pub(in crate::input) fn bracket_marks(&self) -> Option<(usize, usize)> {
        let code = self.code.as_ref()?;
        if !self.selection.is_empty() || !code.carets.is_empty() || code.block.is_some() {
            return None;
        }
        let lang = Lang::for_path(&code.path);
        if matches!(lang.family, Family::Plain) {
            return None;
        }
        motion::bracket_pair(&self.content, self.cursor(), &lang)
    }

    /// The file's outline, for the sticky lines. It follows the text the
    /// way the analysis does: whoever analyses the text sets both.
    pub(crate) fn set_editor_outline(&mut self, outline: Arc<Vec<Symbol>>, cx: &mut Context<Self>) {
        if let Some(code) = &mut self.code
            && !Arc::ptr_eq(&code.outline, &outline)
        {
            code.outline = outline;
            cx.notify();
        }
    }

    /// A press on a sticky line goes to its declaration, which then shows
    /// right under the lines still pinned above it.
    pub(in crate::input) fn code_sticky_down(
        &mut self,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(code) = &self.code else {
            return false;
        };
        let Some((depth, (_, target))) = code
            .sticky
            .iter()
            .enumerate()
            .find(|(_, (bounds, _))| bounds.contains(&e.position))
        else {
            return false;
        };
        let target = *target;
        cx.stop_propagation();
        w.focus(&self.focus, cx);
        self.collapse_carets();
        self.move_to(target, cx);
        let line_height = self.line_height;
        let code = self.code.as_mut().unwrap();
        let row = code.row(self.selection.start);
        code.clear_reveal();
        self.scroll_y = px((code.top(row, line_height) - depth as f32 * line_height).max(0.));
        self.user_scroll = self.user_scroll.wrapping_add(1);
        cx.notify();
        true
    }

    /// Whether the pointer is over a sticky line, which is pressed rather
    /// than typed in.
    pub(in crate::input) fn code_sticky_hover(
        &mut self,
        e: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(code) = &mut self.code else {
            return;
        };
        let hovered = code
            .sticky
            .iter()
            .any(|(bounds, _)| bounds.contains(&e.position));
        if code.sticky_hovered != hovered {
            code.sticky_hovered = hovered;
            cx.notify();
        }
    }

    pub(in crate::input) fn code_sticky_hovered(&self) -> bool {
        self.code.as_ref().is_some_and(|code| code.sticky_hovered)
    }
}

/// How a line that git sees as changed is marked beside its number.
pub(super) fn change_color(kind: &str, cx: &App) -> Hsla {
    let (add, del) = crate::editor_scrollbar::diff_colors(cx);
    let default = cx
        .try_global::<crate::settings::Preferences>()
        .is_none_or(|p| !matches!(p.diff_palette.as_str(), "colorblind" | "high-contrast"));
    rgb(match kind {
        "add" => add,
        "del" => del,
        // The other palettes draw additions in blue already.
        _ if default => 0x60a5fa,
        _ => 0xa371f7,
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_analysis::Token;
    use gpui::{TestAppContext, VisualTestContext, WindowBounds, WindowOptions};

    fn editor(cx: &mut TestAppContext) -> gpui::WindowHandle<Input> {
        cx.update(|cx| {
            bind(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(500.), px(300.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| cx.new(Input::editor),
            )
            .unwrap()
        })
    }

    fn token(text: &str, part: &str, kind: &str) -> Token {
        let from = text.find(part).unwrap();
        Token {
            from,
            to: from + part.len(),
            kind: kind.to_owned().into(),
        }
    }

    #[test]
    fn occurrences_are_whole_words_outside_strings_and_comments() {
        let text = "x = foo(x)\nprint('x', x)  # x\nxs = x\n";
        let tokens = [token(text, "'x'", "string"), token(text, "# x", "comment")];
        let found = occurrences(text, 0..text.len(), "x", &tokens);
        let second = text.find("', x)").unwrap() + 3;
        let last = text.rfind('x').unwrap();
        assert_eq!(found, [0..1, 8..9, second..second + 1, last..last + 1]);
        // Only inside the window.
        let second_x = 8..9;
        assert_eq!(occurrences(text, 2..10, "x", &tokens), [second_x]);
        assert!(occurrences(text, 0..text.len(), "", &tokens).is_empty());
    }

    #[gpui::test]
    fn the_word_and_the_bracket_at_the_caret_are_marked(cx: &mut TestAppContext) {
        let window = editor(cx);
        let text = "x = foo(x)\nprint('x', x)  # x\nxs = x\n";
        window
            .update(cx, |i, _, cx| {
                i.set_editor_path("a.py".into());
                i.set_text(text.into(), cx);
                i.set_editor_analysis(
                    crate::editor_analysis::Analysis {
                        tokens: vec![token(text, "'x'", "string"), token(text, "# x", "comment")],
                        ..Default::default()
                    },
                    cx,
                );
                i.move_to(0, cx);
                assert_eq!(i.occurrence_word(), Some(0..1));
                assert_eq!(i.visible_occurrences(0..4).len(), 4);
                assert_eq!(i.bracket_marks(), None);
                // A word selected whole marks the same; part of one does not.
                i.select_range(0..1, cx);
                assert_eq!(i.occurrence_word(), Some(0..1));
                i.select_range(0..3, cx);
                assert_eq!(i.occurrence_word(), None);
                // In a string, nothing.
                i.move_to(text.find("'x'").unwrap() + 1, cx);
                assert_eq!(i.occurrence_word(), None);
                i.move_to(7, cx);
                assert_eq!(i.bracket_marks(), Some((7, 9)));
                i.move_to(10, cx);
                assert_eq!(i.bracket_marks(), Some((7, 9)));
            })
            .unwrap();
    }

    #[gpui::test]
    fn sticky_lines_pin_the_declarations_around_the_top_and_go_to_them(cx: &mut TestAppContext) {
        let window = editor(cx);
        let body: String = (0..60).map(|n| format!("        x{n} = {n}\n")).collect();
        // Enough after the class to scroll its end to the top of the view.
        let tail = "    pass\n".repeat(30);
        let text = format!("class Shape:\n    def area(self):\n{body}\ndef other():\n{tail}");
        window
            .update(cx, |i, _, cx| {
                i.set_editor_path("a.py".into());
                i.set_text(text.clone(), cx);
                let outline = crate::code_editor::symbols::outline("a.py", &text);
                assert_eq!(outline.len(), 3);
                i.set_editor_outline(Arc::new(outline), cx);
                // `set_text` leaves the caret, and so the view, at the end.
                i.move_to(0, cx);
            })
            .unwrap();
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        // Nothing is pinned while the declarations show themselves.
        window
            .update(visual, |i, _, cx| {
                assert!(i.code.as_ref().unwrap().sticky.is_empty());
                let line_height = i.line_height;
                let code = i.code.as_mut().unwrap();
                code.reveal = false;
                i.scroll_y = px(code.top(30, line_height));
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        let area = text.find("area").unwrap();
        let press = window
            .update(visual, |i, _, _| {
                let code = i.code.as_ref().unwrap();
                let targets: Vec<_> = code.sticky.iter().map(|(_, at)| *at).collect();
                assert_eq!(targets, [text.find("Shape").unwrap(), area]);
                let (first, second) = (code.sticky[0].0, code.sticky[1].0);
                assert_eq!(first.bottom(), second.top(), "stacked under each other");
                second.center()
            })
            .unwrap();
        visual.simulate_click(press, Default::default());
        visual.run_until_parked();
        window
            .update(visual, |i, _, _| {
                assert_eq!(i.cursor(), area);
                let code = i.code.as_ref().unwrap();
                // `def area` shows right under the pinned `class Shape`.
                assert_eq!(i.scroll_y, px(code.top(1, i.line_height) - i.line_height));
            })
            .unwrap();
        // At the end of the class it is pushed out by `def other`.
        window
            .update(visual, |i, _, cx| {
                let line_height = i.line_height;
                let code = i.code.as_mut().unwrap();
                code.reveal = false;
                let end = code.top(62, line_height);
                i.scroll_y = px(end - line_height * 0.5);
                cx.notify();
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |i, _, _| {
                let code = i.code.as_ref().unwrap();
                let sticky = code.sticky_lines(i.scroll_y.as_f32(), i.line_height);
                assert_eq!(sticky.len(), 1, "{sticky:?}");
                assert!(sticky[0].y < 0., "pushed up: {sticky:?}");
            })
            .unwrap();
    }
}
