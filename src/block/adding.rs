//! Files added to what a block plays, from anywhere and whatever they're
//! called: their subtitles, or their sound, as tracks after its own,
//! picked as they're added. They're kept with its file, as the tracks
//! picked in it are, and added again as it opens again.

use std::path::PathBuf;

use anyhow::Result;
use gpui::{AppContext as _, Context, PathPromptOptions};

use super::block::Block;
use crate::media::Source;
use crate::media::added::{self, Added, AddedKind};
use crate::media::tracks::{Track, TrackKind};

impl Block {
    /// Add the `kind` of tracks of the file at `path`, subtitles or sound,
    /// and play the first: opened to see what it holds off the main
    /// thread, as that can take a while. A note says why not, if not.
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

    /// Ask for a file to add the `kind` of tracks of, as `add_file` does.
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
