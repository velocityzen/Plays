//! A text field, adapted from gpui's input example: selection with mouse
//! and keyboard, clipboard, IME composition, and scrolling so the cursor
//! stays visible in long URLs. A field of one line takes no line breaks. A
//! field of several (`multi_line`) breaks its text into lines at each one,
//! which Return types, and Up and Down move between them. A field for a
//! password hides it, a dot for each character, and keeps it off the
//! clipboard.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ScrollWheelEvent, ShapedLine, SharedString, Style,
    TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px,
    relative, size,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::components::{ComponentSize, ControlFrame, Sizable};
use super::theme::Theme;
use super::theme::controls::{
    CARET_WIDTH, COMPOSING_UNDERLINE, HEIGHT, LINE_BREAK_WIDTH, SELECTION, TEXT_SCROLL_MARGIN,
};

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
        Home,
        End,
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
    ]
);

const CONTEXT: &str = "TextInput";
/// A field of several lines: a `TextInput` too, where the keys that move
/// between lines and break them work.
const MULTI_LINE: &str = "TextInput multiline";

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
        KeyBinding::new("secondary-left", Home, context),
        KeyBinding::new("secondary-right", End, context),
        KeyBinding::new("secondary-a", SelectAll, context),
        KeyBinding::new("secondary-v", Paste, context),
        KeyBinding::new("secondary-c", Copy, context),
        KeyBinding::new("secondary-x", Cut, context),
        KeyBinding::new("enter", Newline, lines),
        KeyBinding::new("up", Up, lines),
        KeyBinding::new("down", Down, lines),
        KeyBinding::new("shift-up", SelectUp, lines),
        KeyBinding::new("shift-down", SelectDown, lines),
        KeyBinding::new("secondary-up", TextStart, lines),
        KeyBinding::new("secondary-down", TextEnd, lines),
    ]);
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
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

/// Its text changed: typed, deleted, pasted, composed or set; not the
/// cursor or the selection alone moving, which only redraws it.
pub struct Edited;

impl EventEmitter<Edited> for TextInput {}

#[derive(Clone, Copy)]
struct Colors {
    placeholder: Hsla,
    selection: Hsla,
    cursor: Hsla,
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            // Where Tab goes through the window's controls, one of them.
            focus_handle: cx.focus_handle().tab_stop(true),
            content: SharedString::default(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            scroll_x: px(0.),
            scroll_y: px(0.),
            reveal: false,
            rows: 1,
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

    /// Its text hidden, as a password's is.
    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }

    /// Whether it hides its text.
    #[cfg(test)]
    pub fn is_masked(&self) -> bool {
        self.masked
    }

    /// Of several lines, `rows` of them showing at once, its text broken
    /// into lines at each line break.
    pub fn multi_line(mut self, rows: usize) -> Self {
        self.rows = rows.max(2);
        self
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

    /// With no frame of its own, and the text size of what it's in: for a
    /// field that holds more than what's typed, as the palette's search
    /// does its icon.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Where its line's baseline was last drawn, as its line puts it, for
    /// tests to line things up with it.
    #[cfg(test)]
    pub(crate) fn baseline(&self) -> Option<Pixels> {
        let (bounds, layout) = self.last_bounds.zip(self.last_layout.as_ref())?;
        let (_, line) = layout.lines.first()?;
        let padding_top = (layout.line_height - line.ascent - line.descent) / 2.;
        Some(bounds.top() + padding_top + line.ascent)
    }

    /// How far its lines are scrolled up, as last drawn.
    #[cfg(test)]
    pub(crate) fn scrolled(&self) -> Pixels {
        self.scroll_y
    }

    /// What it says while empty.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    /// Replace the text and select all of it, so typing replaces it.
    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.content = text.into();
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.reveal = true;
        cx.emit(Edited);
        cx.notify();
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

    /// To the start of the cursor's line.
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        let starts = line_starts(&self.content);
        let line = line_of(&starts, self.cursor_offset());
        self.move_to(starts[line], cx);
    }

    /// To the end of the cursor's line.
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        let starts = line_starts(&self.content);
        let line = line_of(&starts, self.cursor_offset());
        self.move_to(line_range(&self.content, &starts, line).end, cx);
    }

    fn text_start(&mut self, _: &TextStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn text_end(&mut self, _: &TextEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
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

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx)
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

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            // One line only: a URL copied with a trailing newline should
            // still work.
            let text = if self.is_multi_line() {
                &text
            } else {
                text.trim()
            };
            self.replace_text_in_range(None, text, window, cx);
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
        let new_text = &self.fitted(new_text);
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.marked_range.take();
        self.reveal = true;
        cx.emit(Edited);
        cx.notify();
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
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        // IME counts the selection within what it's composing.
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|selected| utf8_range(new_text, selected))
            .map(|selected| range.start + selected.start..range.start + selected.end)
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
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
            .when(self.is_multi_line(), |input| {
                input
                    .on_action(cx.listener(Self::newline))
                    .on_action(cx.listener(Self::up))
                    .on_action(cx.listener(Self::down))
                    .on_action(cx.listener(Self::select_up))
                    .on_action(cx.listener(Self::select_down))
                    .on_action(cx.listener(Self::text_start))
                    .on_action(cx.listener(Self::text_end))
                    .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            })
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
                        // below them as a field of one line has.
                        .when(self.is_multi_line(), |input| {
                            let room = (self.size.pick(HEIGHT) - window.line_height()) / 2.;
                            input.h_auto().items_start().py(room.max(px(0.)))
                        })
                }
            })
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

#[cfg(test)]
#[path = "tests/text_input_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/text_input.rs"]
mod tests;
