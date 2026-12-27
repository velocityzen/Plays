//! Subtitle and sound files that the user adds to what a block plays.
//!
//! An added file can be anywhere and can have any name. Its tracks come after
//! the tracks of the media, and the first one is selected. The block remembers
//! added files together with the selected tracks, and adds them again when the
//! media opens again.

use std::path::PathBuf;

use anyhow::Result;
use gpui::{AppContext as _, Context, PathPromptOptions};

use super::Block;
use media::Source;
use media::added::{self, Added, AddedKind};
use media::tracks::{Track, TrackKind};

impl Block {
    /// Adds the tracks of `kind` from the file at `path`, and plays the first
    /// one.
    ///
    /// `kind` must be subtitles or sound. For video, the method does nothing.
    /// The file opens in the background, because that can take a while. If the
    /// file cannot be added, a note says why.
    pub fn add_file(&mut self, path: PathBuf, kind: TrackKind, cx: &mut Context<Self>) {
        let Some(added_kind) = AddedKind::of(kind) else {
            return;
        };
        let source = self.playback.local().source().clone();
        let video = match &source {
            Source::File(video) => Some(video.clone()),
            Source::Url(_) => None,
        };
        let opening = path.clone();
        let tracks =
            cx.background_spawn(async move { added::tracks(&opening, kind, video.as_deref()) });
        cx.spawn(async move |this, cx| {
            let tracks = tracks.await;
            this.update(cx, |block, cx| {
                // Unless it plays another file meanwhile.
                if block.playback.local().source() == &source {
                    let added = Added {
                        path,
                        kind: added_kind,
                    };
                    block.take_added(added, tracks, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks the user for a file, and adds its tracks of `kind` as
    /// [`add_file`](Self::add_file) does.
    pub fn ask_to_add_file(&mut self, kind: TrackKind, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(path) = paths.into_iter().next()
            {
                this.update(cx, |block, cx| block.add_file(path, kind, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// Add the `tracks` found in the file `added`, and play the first.
    fn take_added(&mut self, added: Added, tracks: Result<Vec<Track>>, cx: &mut Context<Self>) {
        let name = added.path.file_name().map_or_else(
            || added.path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let kind = added.kind.track_kind();
        let index = match tracks {
            Ok(tracks) => self.playback.add_tracks(tracks, kind, cx),
            Err(err) => {
                self.note(format!("Can't add {name}: {err}"), cx);
                return;
            }
        };
        let Some(index) = index else {
            self.note(format!("Can't add {name} till what plays has opened"), cx);
            return;
        };
        self.picked.pick(kind, Some(index));
        self.added.push(added);
        self.note_change(format!("Added {name}"), cx);
    }
}

#[cfg(test)]
#[path = "tests/adding.rs"]
mod tests;
