//! What the screenshot shortcut and menu item do to a block: save the frame
//! it shows, and say where it went.

use std::path::Path;

use gpui::{AppContext as _, Context, Window};
use subtitles::Showing;
use subtitles::render::{Places, raster};

use super::PlayerView;
use crate::settings::Settings;
use crate::ui::screenshot::{self, Frame, Request};
use crate::ui::theme::Theme;

impl PlayerView {
    /// Save the frame showing as a file, in the background, and say where
    /// it went once it's there.
    pub fn take_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = self.playback.local().info().filter(|info| info.has_video) else {
            self.note("No video", cx);
            return;
        };
        let player = self.playback.local();
        // A live stream can't be opened again where it was.
        let frame = if info.live {
            player.frame().map(Frame::Shown)
        } else {
            info.video_track
                .zip(player.frame_timestamp())
                .map(|(stream, timestamp)| Frame::Decoded {
                    max_short_side: player.max_short_side(),
                    stream,
                    timestamp,
                })
        };
        let (Some(frame), Some(position)) = (frame, player.frame_pts()) else {
            self.note("No picture yet", cx);
            return;
        };
        let settings = cx.global::<Settings>();
        let shots = settings.screenshots.clone();
        let Some(folder) = shots.folder() else {
            self.note("No folder to save screenshots in", cx);
            return;
        };
        let cues = if shots.subtitles {
            self.cues.clone()
        } else {
            Showing::default()
        };
        let framing = self.framing();
        let bitmaps = cues
            .iter()
            .flat_map(|cue| &cue.bitmaps)
            .map(|bitmap| {
                let rect = framing.map_or(bitmap.rect, |framing| bitmap.rect_on(framing.aspect()));
                (bitmap.image.clone(), rect)
            })
            .collect();
        let style = settings.subtitles.clone();
        let font = Theme::get(window, cx).font;
        let text = framing.map_or_else(Vec::new, |framing| {
            let places = &mut Places::default();
            raster::text_overlay(
                &cues,
                &style,
                &font,
                framing.size,
                Some(&framing),
                places,
                window.text_system(),
            )
        });
        let request = Request {
            source: self.playback.local().source().clone(),
            frame,
            position,
            orientation: info.orientation,
            adjustments: self.adjustments,
            bitmaps,
            text,
            text_system: cx.text_system().clone(),
            settings: shots,
            folder,
        };
        let task = cx.background_spawn(async move { screenshot::take(request) });
        cx.spawn(async move |this, cx| {
            let taken = task.await;
            this.update(cx, |this, cx| match taken {
                Ok(path) => {
                    log::info!("saved a screenshot to {}", path.display());
                    this.note_change(saved(&path), cx);
                }
                Err(err) => {
                    log::warn!("screenshot failed: {err:#}");
                    this.note(format!("Screenshot failed: {err}"), cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// Where a screenshot went, as a note says it.
fn saved(path: &Path) -> String {
    match path.parent().and_then(Path::file_name) {
        Some(folder) => format!("Screenshot saved to {}", folder.to_string_lossy()),
        None => "Screenshot saved".to_owned(),
    }
}

#[cfg(test)]
#[path = "tests/screenshot.rs"]
mod tests;
