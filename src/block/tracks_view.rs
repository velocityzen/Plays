//! The menu of tracks the controls open, and the rows it shares with the
//! track reel.

use gpui::prelude::*;
use gpui::{AnyElement, Context, Div, ElementId, div};
use serde_json::{Value, json};

use super::block_view::BlockView;
use super::controls_view::BlockControlsView;
use super::tracks::{TrackChoice, shows_forced, track_choices, track_heading};
use crate::media::decoder::MediaInfo;
use crate::media::tracks::TrackKind;
use crate::ui::components::{MenuRow, Panel};
use crate::ui::theme::Theme;
use crate::ui::theme::menu;
use crate::ui::theme::player::TRACK_MENU_WIDTH;
use crate::ui::theme::text::TextStyle;

impl BlockControlsView {
    /// The menu of tracks: a column each for audio and subtitles (when the
    /// file has any, or is a video, which files can be added to, each
    /// column then ending in a row to add one) and video (when it has more
    /// than one), each scrolling on its own, so a long list of subtitles
    /// leaves audio in view.
    pub(super) fn render_tracks_menu(
        &self,
        info: &MediaInfo,
        theme: &Theme,
        cx: &Context<BlockView>,
    ) -> AnyElement {
        let mut menu = Panel::new().occlude().flex();
        let mut first = true;
        for kind in [TrackKind::Video, TrackKind::Audio, TrackKind::Subtitle] {
            let heading = track_heading(kind);
            let choices = track_choices(info, kind);
            let tracks = choices.iter().filter(|c| c.index.is_some()).count();
            let adds = kind != TrackKind::Video && info.has_video;
            let listed = match kind {
                TrackKind::Video => tracks > 1,
                _ => tracks > 0 || adds,
            };
            if !listed {
                continue;
            }
            let selected = info.selected(kind);
            let mut list = div()
                .id(heading)
                .max_h(menu::MAX_HEIGHT)
                .overflow_y_scroll()
                .pb_1();
            for choice in &choices {
                let (index, number) = (choice.index, choice.number);
                list = list.child(
                    track_row(
                        ("track", index.map_or(0, |i| i + 1)),
                        choice,
                        selected == index,
                    )
                    .mx_1()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.controls.tracks_menu.set_open(false, cx);
                        cx.notify();
                        this.send(select_command(kind), json!({"number": number}), cx);
                    })),
                );
            }
            menu = menu.child(
                div()
                    .flex()
                    .flex_col()
                    .w(TRACK_MENU_WIDTH)
                    .when(!first, |this| this.border_l_1().border_color(theme.border))
                    .child(track_heading_row(heading, theme))
                    .child(list)
                    .when(
                        kind == TrackKind::Subtitle && shows_forced(info),
                        |column| column.child(forced_row(info, theme, cx)),
                    )
                    .when(adds, |column| column.child(add_file_row(kind, theme, cx))),
            );
            first = false;
        }
        menu.into_any_element()
    }
}

/// Below the subtitles, the row that shows their forced events alone
/// or all of them.
fn forced_row(info: &MediaInfo, theme: &Theme, cx: &Context<BlockView>) -> Div {
    div()
        .border_t_1()
        .border_color(theme.border)
        .py(menu::PADDING)
        .child(
            MenuRow::new("forced", "Forced only")
                .checked(info.forced_subtitles)
                .mx_1()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.controls.tracks_menu.set_open(false, cx);
                    cx.notify();
                    this.send("block.subtitles.forced.toggle", Value::Null, cx);
                })),
        )
}

/// Below a kind's tracks, the row that asks for a file to add its tracks
/// of that kind.
fn add_file_row(kind: TrackKind, theme: &Theme, cx: &Context<BlockView>) -> Div {
    let (id, command) = match kind {
        TrackKind::Subtitle => ("add-subtitle-file", "block.subtitles.add_file"),
        _ => ("add-audio-file", "block.audio.add_file"),
    };
    div()
        .border_t_1()
        .border_color(theme.border)
        .py(menu::PADDING)
        .child(
            MenuRow::new(id, "Add File…")
                .mx_1()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.controls.tracks_menu.set_open(false, cx);
                    cx.notify();
                    this.send(command, Value::Null, cx);
                })),
        )
}

/// The command that plays a track of `kind`.
pub(super) fn select_command(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "block.video.select_track",
        TrackKind::Audio => "block.audio.select_track",
        TrackKind::Subtitle => "block.subtitles.select_track",
    }
}

/// A track's row, in the menu or on the reel: a check if it's the one
/// picked, its name, and what it is.
pub(super) fn track_row(id: impl Into<ElementId>, choice: &TrackChoice, checked: bool) -> MenuRow {
    MenuRow::new(id, choice.label.clone())
        .checked(checked)
        .when_some(choice.detail.clone(), |row, detail| {
            row.detail(div().text_xs().child(detail))
        })
}

fn track_heading_row(heading: &'static str, theme: &Theme) -> Div {
    div()
        .px_3()
        .pt_2()
        .pb_1()
        .text_label()
        .text_color(theme.text_muted)
        .child(heading)
}

#[cfg(test)]
#[path = "tests/tracks_view.rs"]
mod tests;
