//! Cover art from a file beside a sound file.
//!
//! The file is called `cover` or `folder`, with the extension `jpg`, `jpeg`,
//! `png`, `tif` or `tiff`, in upper or lower case. `cover` comes before
//! `folder`.
//!
//! It shows only if the media has no video and no cover art in its tags. The
//! search and the decoding run on a separate thread, because a picture can be
//! large and the folder can be on a network share. The same applies to a
//! picture that another device sends for media without its own cover
//! (`show_sent`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use anyhow::{Context as _, Result, anyhow};
use ffmpeg::{Packet, media};
use ffmpeg_next as ffmpeg;

use super::cover_tag;
use super::hooks::Hooks as _;
use super::video::VideoDecoder;
use super::{DecodeOptions, Shared, Source, StreamInfo, open_input};
use crate::clock::Time;
use crate::cover::Found;
use crate::source::is_file;

/// What a cover file can be called, before its extension, the one picked
/// first first.
const NAMES: &[&str] = &["cover", "folder"];

/// The extensions a cover file can have, the one picked first first.
const EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "tif", "tiff"];

/// Look for the cover of `source`, a file, and show it as `shared`'s,
/// scaled down as `options` say: in its tags, where it's an MP4 (`mp4`),
/// else beside it. `shared` knows its cover once it has looked, found or
/// not.
pub(super) fn show(source: &Source, shared: &Arc<Shared>, options: DecodeOptions, mp4: bool) {
    shared.hooks().looking_for_cover();
    let Source::File(file) = source else {
        shared.found_cover(None);
        return;
    };
    let beside = file.clone();
    let looking = shared.clone();
    let spawned = thread::Builder::new()
        .name("cover file".into())
        .spawn(move || {
            let tagged = mp4
                .then(|| cover_tag::open(&beside, options.max_short_side, options.tone.look()))
                .flatten()
                .and_then(|opened| {
                    opened
                        .inspect_err(|err| {
                            log::warn!(
                                "{}: not showing the cover in its tags: {err:#}",
                                beside.display()
                            );
                        })
                        .ok()
                });
            let cover = tagged.or_else(|| {
                let path = find(&beside)?;
                looking.hooks().opening_cover(&path);
                open(&Source::File(path.clone()), &options, || false)
                    .inspect_err(|err| {
                        log::warn!("{}: not showing it as the cover: {err:#}", path.display())
                    })
                    .ok()
            });
            looking.found_cover(cover);
        });
    if let Err(err) = spawned {
        log::warn!("{}: not looking for a cover: {err}", file.display());
        shared.found_cover(None);
    }
}

/// Show the picture at `url` as `shared`'s cover, scaled down as `options`
/// say, where its file turns out to have none of its own nor
/// one beside it: its player waits for it from now on (`Cover::sent`).
/// Given up on once nothing plays it any more.
pub(crate) fn show_sent(url: String, shared: &Arc<Shared>, options: DecodeOptions) {
    let playing = Arc::downgrade(shared);
    let spawned = thread::Builder::new()
        .name("cover sent".into())
        .spawn(move || {
            let gone = {
                let playing = playing.clone();
                move || playing.strong_count() == 0
            };
            let cover = open(&Source::Url(url.clone()), &options, gone)
                .inspect_err(|err| log::warn!("{url}: not showing it as the cover: {err:#}"))
                .ok();
            if let Some(shared) = playing.upgrade() {
                shared.sent_cover_came(cover);
            }
        });
    if let Err(err) = spawned {
        log::warn!("not fetching the cover sent: {err}");
        shared.sent_cover_came(None);
    }
}

/// The cover file beside `file`, if any: of those, the one whose name comes
/// first in `NAMES`, then whose extension comes first in `EXTENSIONS`.
pub(super) fn find(file: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(file.parent()?).ok()?;
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let (stem, extension) = name.to_str()?.rsplit_once('.')?;
            let named = NAMES
                .iter()
                .position(|known| stem.eq_ignore_ascii_case(known))?;
            let extended = EXTENSIONS
                .iter()
                .position(|known| extension.eq_ignore_ascii_case(known))?;
            Some(((named, extended), entry))
        })
        .filter(|(_, entry)| is_file(entry))
        .map(|(rank, entry)| (rank, entry.path()))
        .min()
        .map(|(_, path)| path)
}

/// The picture in the file `source` is, decoded as cover art in a file's
/// tags is, and as the file holds it; given up on once `stop` says so.
fn open(
    source: &Source,
    options: &DecodeOptions,
    stop: impl Fn() -> bool + Clone + Send + Sync + 'static,
) -> Result<Found> {
    let options = DecodeOptions {
        hardware: false,
        ..options.clone()
    };
    let mut input = open_input(source, &options.certificates, None, stop)?;
    let info = input
        .streams()
        .best(media::Type::Video)
        .map(|stream| StreamInfo::of(&stream))
        .ok_or_else(|| anyhow!("it isn't a picture"))?;
    let mut decoder = VideoDecoder::timed(&info, &options, &Time::System)?;
    let mut packet = Packet::empty();
    loop {
        packet.read(&mut input).context("reading it")?;
        if packet.stream() == info.index {
            let image = decoder
                .decode_still(&packet)
                .ok_or_else(|| anyhow!("its picture can't be decoded"))?;
            let coded = match source {
                Source::File(path) => fs::read(path).context("reading it")?.into(),
                Source::Url(_) => packet.data().unwrap_or_default().into(),
            };
            return Ok(Found { image, coded });
        }
    }
}

#[cfg(test)]
#[path = "tests/cover_file.rs"]
mod tests;
