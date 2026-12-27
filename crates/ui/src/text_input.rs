//! A text field with one or more lines.
//!
//! The field supports selection with the mouse and the keyboard, the
//! clipboard, undo, and input methods. An input method is a system service
//! that composes characters from several keys, for example for Chinese. The
//! text scrolls so that the cursor stays visible.
//!
//! A field with one line has no line breaks. If the user pastes several lines,
//! a space separates them. In a field with several lines, Return adds a line
//! break, and the up and down arrows move between the lines.
//! [`TextInput::set_rows`] changes the number of lines at any time.
//!
//! A masked field, for a password, shows a dot for each character. Its text
//! cannot be copied, cut or restored with undo.
//!
//! Call [`bind_keys`] once when the app starts. The code is based on the input
//! example of gpui.

mod history;
mod words;

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Div, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ScrollWheelEvent, ShapedLine, SharedString, Stateful,
    Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*,
    px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::components::{ComponentSize, ControlFrame, Sizable};
use super::theme::Theme;
use super::theme::controls::{
    CARET_WIDTH, COMPOSING_UNDERLINE, HEIGHT, LINE_BREAK_WIDTH, SELECTION, TEXT_SCROLL_MARGIN,
};
use history::{Held, History, Run, Step};
use words::{word_after, word_at, word_before};

actions!(
    text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        Home,
        End,
        SelectHome,
        SelectEnd,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToHome,
        Undo,
        Redo,
        Paste,
        Cut,
        Copy,
        Newline,
        Up,
        Down,
        SelectUp,
        SelectDown,
        TextStart,
        TextEnd,
        SelectTextStart,
        SelectTextEnd,
    ]
);

const CONTEXT: &str = "TextInput";
/// A field of several lines: a `TextInput` too, where the keys that move
/// between lines and break them work.
const MULTI_LINE: &str = "TextInput multiline";

/// Binds the keys for all text fields. Call it once when the app starts.
pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    let lines = Some("TextInput && multiline");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("shift-home", SelectHome, context),
        KeyBinding::new("shift-end", SelectEnd, context),
        KeyBinding::new("secondary-a", SelectAll, context),
        KeyBinding::new("secondary-v", Paste, context),
        KeyBinding::new("secondary-c", Copy, context),
        KeyBinding::new("secondary-x", Cut, context),
        KeyBinding::new("secondary-z", Undo, context),
        KeyBinding::new("secondary-shift-z", Redo, context),
        KeyBinding::new("enter", Newline, lines),
        KeyBinding::new("up", Up, lines),
        KeyBinding::new("down", Down, lines),
        KeyBinding::new("shift-up", SelectUp, lines),
        KeyBinding::new("shift-down", SelectDown, lines),
        KeyBinding::new("secondary-up", TextStart, lines),
        KeyBinding::new("secondary-down", TextEnd, lines),
        KeyBinding::new("secondary-shift-up", SelectTextStart, lines),
        KeyBinding::new("secondary-shift-down", SelectTextEnd, lines),
        KeyBinding::new("secondary-home", TextStart, lines),
        KeyBinding::new("secondary-end", TextEnd, lines),
        KeyBinding::new("secondary-shift-home", SelectTextStart, lines),
        KeyBinding::new("secondary-shift-end", SelectTextEnd, lines),
    ]);
    // By a word with ⌥ on macOS, where ⌘ goes to the line's ends, and with
    // Ctrl elsewhere.
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("alt-left", WordLeft, context),
            KeyBinding::new("alt-right", WordRight, context),
            KeyBinding::new("alt-shift-left", SelectWordLeft, context),
            KeyBinding::new("alt-shift-right", SelectWordRight, context),
            KeyBinding::new("alt-backspace", DeleteWordLeft, context),
            KeyBinding::new("alt-delete", DeleteWordRight, context),
            KeyBinding::new("cmd-left", Home, context),
            KeyBinding::new("cmd-right", End, context),
            KeyBinding::new("cmd-shift-left", SelectHome, context),
            KeyBinding::new("cmd-shift-right", SelectEnd, context),
            KeyBinding::new("cmd-backspace", DeleteToHome, context),
        ]);
    } else {
        cx.bind_keys([
            KeyBinding::new("ctrl-left", WordLeft, context),
            KeyBinding::new("ctrl-right", WordRight, context),
            KeyBinding::new("ctrl-shift-left", SelectWordLeft, context),
            KeyBinding::new("ctrl-shift-right", SelectWordRight, context),
            KeyBinding::new("ctrl-backspace", DeleteWordLeft, context),
            KeyBinding::new("ctrl-delete", DeleteWordRight, context),
            KeyBinding::new("ctrl-y", Redo, context),
        ]);
    }
}

/// The view of a text field.
///
/// It emits [`Edited`] after each change of its text. If the field does not
/// use a key, bind that key in the parent. An example is Return in a field
/// with one line.
pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    history: History,
    last_layout: Option<Layout>,
    last_bounds: Option<Bounds<Pixels>>,
    /// How far the text is scrolled to the left to keep the cursor in view.
    scroll_x: Pixels,
    /// How far its lines are scrolled up, by the wheel or to keep the
    /// cursor in view.
    scroll_y: Pixels,
    /// The cursor moved, or the text changed, since it was last drawn:
    /// its lines scroll to show the cursor.
    reveal: bool,
    /// How many lines it shows: one for a field of one line.
    rows: usize,
    /// The room kept at its right end, inside its frame, for what's drawn
    /// over it there.
    end_room: Pixels,
    is_selecting: bool,
    colors: Colors,
    size: ComponentSize,
    /// Drawn with no frame of its own, inside one that holds more.
    bare: bool,
    /// Its text hidden, a dot for each character, as a password's is,
    /// and never copied or cut.
    masked: bool,
}

/// What a hidden field shows for each character.
const DOT: char = '•';

/// Its lines as last drawn: what it showed, how high each line is, and
/// each line, by where it starts in what it showed.
struct Layout {
    shown: SharedString,
    line_height: Pixels,
    lines: Vec<(usize, ShapedLine)>,
}

impl Layout {
    /// The line `offset` in what it showed is on, by its place among them,
    /// with where it starts.
    fn line_at(&self, offset: usize) -> (usize, &(usize, ShapedLine)) {
        let at = (self.lines)
            .partition_point(|(start, _)| *start <= offset)
            .saturating_sub(1);
        (at, &self.lines[at])
    }

    /// Where `range` of what it showed is, its first line's top at `top`
    /// and its lines' starts at `left`: on each line it's on, and on the
    /// line break, `line_break` wide, after each but its last.
    fn selection(
        &self,
        range: &Range<usize>,
        line_break: Pixels,
        top: Pixels,
        left: Pixels,
    ) -> Vec<Bounds<Pixels>> {
        (self.lines.iter().enumerate())
            .filter(|(_, (start, line))| range.start <= start + line.len() && range.end > *start)
            .map(|(at, (start, line))| {
                let from = line.x_for_index(range.start.max(*start) - start);
                let to = if range.end > start + line.len() {
                    line.width + line_break
                } else {
                    line.x_for_index(range.end - start)
                };
                let top = top + self.line_height * at as f32;
                Bounds::from_corners(
                    point(left + from, top),
                    point(left + to, top + self.line_height),
                )
            })
            .collect()
    }

    /// The line at `y` from its top, scrolled up by `scroll_y`: the first
    /// above it, the last below it.
    fn line_at_y(&self, y: Pixels, scroll_y: Pixels) -> usize {
        let row = ((y + scroll_y) / self.line_height).floor();
        (row.max(0.) as usize).min(self.lines.len() - 1)
    }
}

/// The event that the text changed.
///
/// A change by the user and a change by a method both cause it. A move of the
/// cursor or the selection does not.
pub struct Edited;

impl EventEmitter<Edited> for TextInput {}

#[derive(Clone, Copy)]
struct Colors {
    placeholder: Hsla,
    selection: Hsla,
    cursor: Hsla,
}

impl TextInput {
    /// Creates an empty field with one line. The field shows `placeholder`
    /// while it is empty.
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            // Where Tab goes through the window's controls, one of them.
            focus_handle: cx.focus_handle().tab_stop(true),
            content: SharedString::default(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            history: History::default(),
            last_layout: None,
            last_bounds: None,
            scroll_x: px(0.),
            scroll_y: px(0.),
            reveal: false,
            rows: 1,
            end_room: px(0.),
            is_selecting: false,
            colors: Colors {
                placeholder: gpui::transparent_black(),
                selection: gpui::transparent_black(),
                cursor: gpui::transparent_black(),
            },
            size: ComponentSize::Medium,
            bare: false,
            masked: false,
        }
    }

    /// Hides the text, for a password. The field shows a dot for each
    /// character.
    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }

    /// Keeps space free at the right end of the field, for a button that you
    /// draw over it.
    pub fn end_room(mut self, room: Pixels) -> Self {
        self.end_room = room;
        self
    }

    /// Sets the number of visible lines. A value of 0 counts as 1.
    ///
    /// With one line, the field becomes a field without line breaks. A space
    /// then separates the existing lines, and earlier edits cannot be undone.
    pub fn set_rows(&mut self, rows: usize, cx: &mut Context<Self>) {
        self.rows = rows.max(1);
        self.reveal = true;
        if !self.is_multi_line() {
            self.history = History::default();
            let line = one_line(&self.content);
            if line != self.content.as_ref() {
                self.hold(line.len()..line.len(), line.into(), cx);
            }
        }
        cx.notify();
    }

    fn is_multi_line(&self) -> bool {
        self.rows > 1
    }

    /// What it shows of its text: the text, or a dot for each character.
    fn shown(&self) -> SharedString {
        if self.masked {
            DOT.to_string().repeat(self.content.chars().count()).into()
        } else {
            self.content.clone()
        }
    }

    /// Where `offset` in its text is in what it shows.
    fn shown_offset(&self, offset: usize) -> usize {
        if self.masked {
            masked_offset(&self.content, offset)
        } else {
            offset
        }
    }

    /// Where `offset` in what it shows is in its text.
    fn text_offset(&self, shown: usize) -> usize {
        if self.masked {
            unmasked_offset(&self.content, shown)
        } else {
            shown
        }
    }

    /// Removes the frame of the field, which then uses the text size of its
    /// parent.
    ///
    /// Use it for a field inside another frame, for example next to a search
    /// icon.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Returns the text, also if the field is masked.
    pub fn text(&self) -> &str {
        &self.content
    }

    /// Sets the text that the field shows while it is empty.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    /// Returns the text before the selection, from the start of its line.
    ///
    /// If nothing is selected, this is the text before the cursor.
    pub fn line_before(&self) -> &str {
        let before = &self.content[..within(&self.content, self.selected_range.clone()).start];
        before.rsplit('\n').next().unwrap_or_default()
    }

    /// Replaces the text and selects all of it, so that typing replaces it.
    /// Earlier edits cannot be undone.
    ///
    /// In a field with one line, a space separates the lines of the text, as
    /// in a paste.
    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let mut text = text.into();
        if text.contains(['\n', '\r']) {
            text = self.fit_lines(&text).into();
        }
        self.history = History::default();
        self.hold(0..text.len(), text, cx);
    }

    /// Replaces the text and moves the cursor to its end. The user can undo
    /// this.
    ///
    /// A field with one line removes line breaks.
    pub fn rewrite(&mut self, text: &str, cx: &mut Context<Self>) {
        self.edit(0..self.content.len(), text, None, cx);
    }

    /// Replaces the selection with a text, or inserts the text at the cursor.
    /// The user can undo this.
    ///
    /// A field with one line removes line breaks. This differs from a paste,
    /// which replaces them with spaces.
    pub fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        self.edit(self.range_to_replace(None), text, None, cx);
    }

    /// Hold `content`, `selected` of it selected.
    fn hold(&mut self, selected: Range<usize>, content: SharedString, cx: &mut Context<Self>) {
        self.content = content;
        self.selected_range = selected;
        self.selection_reversed = false;
        self.marked_range = None;
        self.reveal = true;
        cx.emit(Edited);
        cx.notify();
    }

    fn held(&self) -> Held {
        Held {
            content: self.content.clone(),
            selected: self.selected_range.clone(),
        }
    }

    /// Put `text` in place of `range`, the cursor after it: an edit that
    /// can be undone, together with the one before if it's a `run` that
    /// goes on from it.
    fn edit(&mut self, range: Range<usize>, text: &str, run: Option<Run>, cx: &mut Context<Self>) {
        let text = self.fitted(text);
        let end = range.start + text.len();
        // What's composed was noted as its composing began.
        let changes = !range.is_empty() || !text.is_empty();
        if changes && self.marked_range.is_none() && !self.masked {
            let from = self.cursor_offset();
            let step = run.map(|run| Step { run, from, to: end });
            self.history.edit(self.held(), step);
        }
        let content = [
            &self.content[..range.start],
            &text,
            &self.content[range.end..],
        ]
        .concat();
        self.hold(end..end, content.into(), cx);
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.history.undo(self.held()) {
            self.hold(before.selected, before.content, cx);
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(after) = self.history.redo(self.held()) {
            self.hold(after.selected, after.content, cx);
        }
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx)
    }

    /// Where the word before `offset` starts. Hidden text doesn't tell
    /// where its words are: all of it is one.
    fn word_before(&self, offset: usize) -> usize {
        if self.masked {
            0
        } else {
            word_before(&self.content, offset)
        }
    }

    /// Where the word after `offset` ends, as `word_before` has words.
    fn word_after(&self, offset: usize) -> usize {
        if self.masked {
            self.content.len()
        } else {
            word_after(&self.content, offset)
        }
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_before(self.cursor_offset()), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_after(self.cursor_offset()), cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_before(self.cursor_offset()), cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_after(self.cursor_offset()), cx);
    }

    /// Where the line `offset` is on starts and ends.
    fn line_around(&self, offset: usize) -> Range<usize> {
        let starts = line_starts(&self.content);
        line_range(&self.content, &starts, line_of(&starts, offset))
    }

    /// To the start of the cursor's line.
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_around(self.cursor_offset()).start, cx);
    }

    /// To the end of the cursor's line.
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_around(self.cursor_offset()).end, cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_around(self.cursor_offset()).start, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_around(self.cursor_offset()).end, cx);
    }

    fn text_start(&mut self, _: &TextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn text_end(&mut self, _: &TextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn select_text_start(&mut self, _: &SelectTextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_text_end(&mut self, _: &SelectTextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, "\n", window, cx);
    }

    /// To the line above, from the start of the selection, if any.
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        let from = if self.selected_range.is_empty() {
            self.cursor_offset()
        } else {
            self.selected_range.start
        };
        self.move_to(self.vertically(from, -1), cx);
    }

    /// To the line below, from the end of the selection, if any.
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        let from = if self.selected_range.is_empty() {
            self.cursor_offset()
        } else {
            self.selected_range.end
        };
        self.move_to(self.vertically(from, 1), cx);
    }

    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertically(self.cursor_offset(), -1), cx);
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.vertically(self.cursor_offset(), 1), cx);
    }

    /// Where `offset` goes `by` lines down, or up: as far across its line
    /// as it is across its own, as last drawn, else after as many
    /// characters. Past the first line, the start of the text; past the
    /// last, its end.
    fn vertically(&self, offset: usize, by: isize) -> usize {
        let offset = self.content.floor_char_boundary(offset);
        let starts = line_starts(&self.content);
        let line = line_of(&starts, offset);
        let Some(target) = (line.checked_add_signed(by)).filter(|to| *to < starts.len()) else {
            return if by < 0 { 0 } else { self.content.len() };
        };
        let from = line_range(&self.content, &starts, line);
        let to = line_range(&self.content, &starts, target);
        // Lines drawn of the text as it is: a field of several lines
        // hides nothing.
        let drawn = (self.last_layout.as_ref())
            .filter(|layout| layout.shown == self.content && layout.lines.len() == starts.len());
        let across = match drawn {
            Some(layout) => {
                let x = layout.lines[line].1.x_for_index(offset - from.start);
                layout.lines[target].1.closest_index_for_x(x)
            }
            None => {
                let column = self.content[from.start..offset].chars().count();
                (self.content[to.clone()].char_indices().nth(column)).map_or(to.len(), |(at, _)| at)
            }
        };
        self.content
            .floor_char_boundary(to.start + across.min(to.len()))
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        self.erase_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        self.erase_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.erase_to(self.word_before(self.cursor_offset()), cx);
    }

    fn delete_word_right(&mut self, _: &DeleteWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.erase_to(self.word_after(self.cursor_offset()), cx);
    }

    /// Erase what's on the cursor's line before it, or, at the line's
    /// start, the line break there.
    fn delete_to_home(&mut self, _: &DeleteToHome, _: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.cursor_offset();
        let start = self.line_around(cursor).start;
        let to = if start == cursor {
            self.previous_boundary(cursor)
        } else {
            start
        };
        self.erase_to(to, cx);
    }

    /// Erase what's selected or composed, or else from the cursor to
    /// `offset`, one after another undone together.
    fn erase_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.marked_range.is_some() || !self.selected_range.is_empty() {
            self.edit(self.range_to_replace(None), "", None, cx);
            return;
        }
        let cursor = self.cursor_offset();
        let range = within(&self.content, cursor.min(offset)..cursor.max(offset));
        self.edit(range, "", Some(Run::Erased), cx);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        let at = self.index_for_mouse_position(event.position);
        // A second click selects the word there, and a third the line.
        // Dragged on from, they keep that.
        self.is_selecting = event.click_count < 2;
        if event.modifiers.shift {
            self.select_to(at, cx);
        } else if self.is_selecting {
            self.move_to(at, cx)
        } else {
            let line = self.line_around(at);
            let selected = if event.click_count == 2 && !self.masked {
                let word = word_at(&self.content[line.clone()], at - line.start);
                line.start + word.start..line.start + word.end
            } else {
                line
            };
            self.move_to(selected.start, cx);
            self.select_to(selected.end, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            // One line only: a URL copied with a trailing newline should
            // still work, and URLs copied a line each stay apart.
            self.insert(&self.fit_lines(&text), cx);
        }
    }

    /// Scroll its lines by the wheel, the cursor left where it is.
    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(window.line_height());
        self.scroll_y -= delta.y;
        self.reveal = false;
        cx.stop_propagation();
        cx.notify();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.selected_text().to_owned()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.selected_text().to_owned()));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    /// `text` as it goes in: with no line breaks in a field of one line,
    /// and each as `\n` in a field of several.
    fn fitted(&self, text: &str) -> String {
        if self.is_multi_line() {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.replace(['\n', '\r'], "")
        }
    }

    /// `text`, of several lines, as it goes in whole: a space apart in a
    /// field of one line, and as they are in a field of several.
    fn fit_lines(&self, text: &str) -> String {
        if self.is_multi_line() {
            self.fitted(text)
        } else {
            one_line(text)
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.reveal = true;
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(layout)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        // Above or below a field of one line, its start or its end; a
        // field of several takes the line there, scrolled into view.
        if !self.is_multi_line() {
            if position.y < bounds.top() {
                return 0;
            }
            if position.y > bounds.bottom() {
                return self.content.len();
            }
        }
        let line = layout.line_at_y(position.y - bounds.top(), self.scroll_y);
        let (start, shaped) = &layout.lines[line];
        let x = position.x - bounds.left() + self.scroll_x;
        self.text_offset(start + shaped.closest_index_for_x(x))
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.reveal = true;
        cx.notify()
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        utf16_offset(&self.content, offset)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        utf8_range(&self.content, range_utf16)
    }

    /// The range IME or editing is to replace: the one given, else what's
    /// being composed, else the selection, made safe to slice the text with.
    fn range_to_replace(&self, range_utf16: Option<&Range<usize>>) -> Range<usize> {
        let range = range_utf16
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        within(&self.content, range)
    }

    fn selected_text(&self) -> &str {
        &self.content[within(&self.content, self.selected_range.clone())]
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_to_replace(range_utf16.as_ref());
        // A character typed, not a selection replaced nor a line broken.
        let typed = range.is_empty()
            && range.start == self.cursor_offset()
            && new_text != "\n"
            && new_text.graphemes(true).count() == 1;
        self.edit(range, new_text, typed.then_some(Run::Typed), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_to_replace(range_utf16.as_ref());
        // Undone as one, from before the first of it.
        if self.marked_range.is_none() && !new_text.is_empty() && !self.masked {
            self.history.edit(self.held(), None);
        }
        let composed = self.fitted(new_text);
        let end = range.start + composed.len();
        self.content =
            (self.content[0..range.start].to_owned() + &composed + &self.content[range.end..])
                .into();
        self.marked_range = (!composed.is_empty()).then_some(range.start..end);
        // IME counts the selection within what it's composing, its line
        // breaks too, which may not go in.
        let placed = |offset: usize| range.start + self.fitted(&new_text[..offset]).len();
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|selected| utf8_range(new_text, selected))
            .map(|selected| placed(selected.start)..placed(selected.end))
            .unwrap_or(end..end);
        self.reveal = true;
        cx.emit(Edited);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let start = self.shown_offset(range.start);
        // On the line it starts on, as far as that line goes.
        let (line, (line_start, shaped)) = layout.line_at(start);
        let x = |offset: usize| shaped.x_for_index(offset.saturating_sub(*line_start));
        let end = self.shown_offset(range.end).min(line_start + shaped.len());
        let left = bounds.left() - self.scroll_x;
        // A field of one line is as high as its line.
        let (top, bottom) = if self.is_multi_line() {
            let top = bounds.top() + layout.line_height * line as f32 - self.scroll_y;
            (top, top + layout.line_height)
        } else {
            (bounds.top(), bounds.bottom())
        };
        Some(Bounds::from_corners(
            point(left + x(start), top),
            point(left + x(end), bottom),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        let layout = self.last_layout.as_ref()?;
        let line = layout.line_at_y(point.y - bounds.top(), self.scroll_y);
        let (start, shaped) = &layout.lines[line];
        let shown = start + shaped.index_for_x(point.x - bounds.left() + self.scroll_x)?;
        Some(self.offset_to_utf16(self.text_offset(shown)))
    }
}

/// Where in `text` UTF-16 `offset` is, as a byte offset, and no further
/// than its end.
fn utf8_offset(text: &str, offset: usize) -> usize {
    let mut utf8_offset = 0;
    let mut utf16_count = 0;
    for ch in text.chars() {
        if utf16_count >= offset {
            break;
        }
        utf16_count += ch.len_utf16();
        utf8_offset += ch.len_utf8();
    }
    utf8_offset
}

fn utf16_offset(text: &str, offset: usize) -> usize {
    let mut utf16_offset = 0;
    let mut utf8_count = 0;
    for ch in text.chars() {
        if utf8_count >= offset {
            break;
        }
        utf8_count += ch.len_utf8();
        utf16_offset += ch.len_utf16();
    }
    utf16_offset
}

/// A UTF-16 range of `text` as bytes, in order and within it.
fn utf8_range(text: &str, range_utf16: &Range<usize>) -> Range<usize> {
    within(
        text,
        utf8_offset(text, range_utf16.start)..utf8_offset(text, range_utf16.end),
    )
}

/// Where byte `offset` of `text` is in its dots, a dot for each character
/// before it.
fn masked_offset(text: &str, offset: usize) -> usize {
    text[..text.floor_char_boundary(offset)].chars().count() * DOT.len_utf8()
}

/// Where byte `offset` of the dots `text` shows as is in `text`: at the
/// character of the dot it's at, or its end.
fn unmasked_offset(text: &str, offset: usize) -> usize {
    text.char_indices()
        .nth(offset / DOT.len_utf8())
        .map_or(text.len(), |(at, _)| at)
}

/// `range` made safe to slice `text` with: in order, no further than its
/// end, and on character boundaries.
fn within(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text.floor_char_boundary(range.start);
    let end = text.floor_char_boundary(range.end);
    start.min(end)..start.max(end)
}

/// `text` pasted in a field of one line: each of its lines trimmed, those
/// with nothing on them left out, and the rest a space apart.
fn one_line(text: &str) -> String {
    let lines: Vec<&str> = (text.split(['\n', '\r']))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines.join(" ")
}

/// Where each line of `text` starts: the first at 0, each other after a
/// line break.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect()
}

/// Which of the lines starting at `starts` (`line_starts`) `offset` is on.
fn line_of(starts: &[usize], offset: usize) -> usize {
    starts
        .partition_point(|start| *start <= offset)
        .saturating_sub(1)
}

/// Line `line` of `text`, whose lines start at `starts`, without the line
/// break after it.
fn line_range(text: &str, starts: &[usize], line: usize) -> Range<usize> {
    let end = starts.get(line + 1).map_or(text.len(), |next| next - 1);
    starts[line]..end
}

/// The runs of the line `line` of a text drawn as `run`, with what's
/// composed (`marked`) underlined.
fn line_runs(line: Range<usize>, marked: Option<&Range<usize>>, run: &TextRun) -> Vec<TextRun> {
    let len = line.len();
    let Some(marked) = marked.filter(|marked| marked.start < line.end && marked.end > line.start)
    else {
        return vec![TextRun { len, ..run.clone() }];
    };
    let start = marked.start.max(line.start) - line.start;
    let end = marked.end.min(line.end) - line.start;
    [
        TextRun {
            len: start,
            ..run.clone()
        },
        TextRun {
            len: end - start,
            underline: Some(UnderlineStyle {
                color: Some(run.color),
                thickness: COMPOSING_UNDERLINE,
                wavy: false,
            }),
            ..run.clone()
        },
        TextRun {
            len: len - end,
            ..run.clone()
        },
    ]
    .into_iter()
    .filter(|run| run.len > 0)
    .collect()
}

/// Each line of `text` shaped as `run` draws it, with what's composed
/// (`marked`) underlined, by where it starts.
fn shape_lines(
    text: &str,
    marked: Option<&Range<usize>>,
    run: &TextRun,
    font_size: Pixels,
    window: &Window,
) -> Vec<(usize, ShapedLine)> {
    let starts = line_starts(text);
    (0..starts.len())
        .map(|line| {
            let range = line_range(text, &starts, line);
            let runs = line_runs(range.clone(), marked, run);
            let line_text = SharedString::from(text[range].to_owned());
            let shaped = window
                .text_system()
                .shape_line(line_text, font_size, &runs, None);
            (starts[line], shaped)
        })
        .collect()
}

/// Lays out and paints the text, selection and cursor of a [`TextInput`].
struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    layout: Option<Layout>,
    scroll_x: Pixels,
    scroll_y: Pixels,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let rows = self.input.read(cx).rows;
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (window.line_height() * rows as f32).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.shown();
        // Where things are in what it shows, which hides its text if masked.
        let selected_range = input.shown_offset(input.selected_range.start)
            ..input.shown_offset(input.selected_range.end);
        let cursor = input.shown_offset(input.cursor_offset());
        let marked_range = input
            .marked_range
            .as_ref()
            .map(|marked| input.shown_offset(marked.start)..input.shown_offset(marked.end));
        let colors = input.colors;
        let style = window.text_style();
        let line_height = window.line_height();

        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), colors.placeholder)
        } else {
            (content.clone(), style.color)
        };
        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let marked = marked_range.as_ref().filter(|_| !content.is_empty());
        let font_size = style.font_size.to_pixels(window.rem_size());
        let lines = shape_lines(&display_text, marked, &run, font_size, window);
        let layout = Layout {
            shown: display_text,
            line_height,
            lines,
        };

        // Scroll just enough to keep the cursor inside the field: across
        // as it moves along its line, and down to its line as it moves or
        // what's typed changes, the wheel scrolling it out of sight else.
        let (cursor_line, (cursor_start, cursor_shaped)) = layout.line_at(cursor);
        let cursor_x = if content.is_empty() {
            px(0.)
        } else {
            cursor_shaped.x_for_index(cursor - cursor_start)
        };
        let width = bounds.size.width;
        let widest = (layout.lines.iter()).fold(px(0.), |widest, (_, line)| widest.max(line.width));
        let max_scroll = (widest - width + TEXT_SCROLL_MARGIN).max(px(0.));
        let mut scroll_x = input.scroll_x;
        if cursor_x < scroll_x {
            scroll_x = cursor_x;
        } else if cursor_x > scroll_x + width - TEXT_SCROLL_MARGIN {
            scroll_x = cursor_x - width + TEXT_SCROLL_MARGIN;
        }
        let scroll_x = scroll_x.clamp(px(0.), max_scroll);
        let height = bounds.size.height;
        let max_scroll_y = (line_height * layout.lines.len() as f32 - height).max(px(0.));
        let mut scroll_y = input.scroll_y;
        let cursor_top = line_height * cursor_line as f32;
        if input.reveal {
            if cursor_top < scroll_y {
                scroll_y = cursor_top;
            } else if cursor_top + line_height > scroll_y + height {
                scroll_y = cursor_top + line_height - height;
            }
        }
        let scroll_y = scroll_y.clamp(px(0.), max_scroll_y);
        let left = bounds.left() - scroll_x;
        let top = |line: usize| bounds.top() + line_height * line as f32 - scroll_y;

        let (selection, cursor) = if selected_range.is_empty() {
            let cursor = fill(
                Bounds::new(
                    point(left + cursor_x, top(cursor_line)),
                    size(CARET_WIDTH, line_height),
                ),
                colors.cursor,
            );
            (Vec::new(), Some(cursor))
        } else {
            let line_break = font_size * LINE_BREAK_WIDTH;
            let selection = layout.selection(&selected_range, line_break, top(0), left);
            let selection = selection
                .into_iter()
                .map(|bounds| fill(bounds, colors.selection));
            (selection.collect(), None)
        };
        PrepaintState {
            layout: Some(layout),
            scroll_x,
            scroll_y,
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let layout = prepaint.layout.take().expect("laid out in prepaint");
        let (scroll_x, scroll_y) = (prepaint.scroll_x, prepaint.scroll_y);
        let line_height = layout.line_height;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for selection in prepaint.selection.drain(..) {
                window.paint_quad(selection)
            }
            for (at, (_, line)) in layout.lines.iter().enumerate() {
                let top = bounds.top() + line_height * at as f32 - scroll_y;
                // Only the lines in sight.
                if top + line_height <= bounds.top() || top >= bounds.bottom() {
                    continue;
                }
                let origin = point(bounds.left() - scroll_x, top);
                if let Err(err) = line.paint(origin, line_height, window, cx) {
                    log::warn!("painting text failed: {err:#}");
                }
            }
            if focus_handle.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });
        self.input.update(cx, |input, _| {
            input.last_layout = Some(layout);
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll_x;
            input.scroll_y = scroll_y;
            input.reveal = false;
        });
    }
}

impl TextInput {
    /// `field` taking the keys that move by words and to a line's ends,
    /// and those that undo.
    fn by_word_and_line(field: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        field
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_home))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
    }

    /// `field`, of several lines, taking the keys that break and move
    /// between them, and the wheel.
    fn by_lines(field: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        field
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::text_start))
            .on_action(cx.listener(Self::text_end))
            .on_action(cx.listener(Self::select_text_start))
            .on_action(cx.listener(Self::select_text_end))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
    }
}

impl Sizable for TextInput {
    fn with_size(mut self, size: ComponentSize) -> Self {
        self.size = size;
        self
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let focused = self.focus_handle.is_focused(window);
        self.colors = Colors {
            placeholder: theme.text_muted,
            selection: theme.accent.opacity(SELECTION),
            cursor: theme.accent,
        };
        div()
            .id("text-input")
            .debug_selector(|| "text-input".into())
            .key_context(if self.is_multi_line() {
                MULTI_LINE
            } else {
                CONTEXT
            })
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .map(|input| Self::by_word_and_line(input, cx))
            .when(self.is_multi_line(), |input| Self::by_lines(input, cx))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .map(|input| {
                if self.bare {
                    input.flex().items_center().h_full()
                } else {
                    input
                        .control_frame(self.size)
                        .border_color(if focused { theme.accent } else { theme.border })
                        .bg(theme.background)
                        // As high as its lines, with as much room above and
                        // below them as a field of one line has. Where what
                        // it's in has less room, two of its lines show at
                        // least.
                        .when(self.is_multi_line(), |input| {
                            let line = window.line_height();
                            let room = ((self.size.pick(HEIGHT) - line) / 2.).max(px(0.));
                            input
                                .h_auto()
                                .min_h((line + room) * 2.)
                                .flex_col()
                                .items_start()
                                .py(room)
                        })
                }
            })
            .when(self.end_room > px(0.), |input| input.pr(self.end_room))
            .w_full()
            .text_color(theme.text)
            .overflow_hidden()
            .child(TextElement { input: cx.entity() })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/text_input_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/text_input_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/text_input.rs"]
mod tests;
