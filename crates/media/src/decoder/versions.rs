//! An HLS stream played in the versions the abr crate picks as it plays.
//!
//! FFmpeg plays one version at a time: a master playlist listing it alone
//! (`hls`), whose playlists and segments Plays serves FFmpeg (`segments`).
//! To switch, the input ends before the segment the new version starts at.
//! Once FFmpeg has handed on what it read, the new version opens from that
//! segment, and each rendition from the segment after the last one read.
//! Its packets go on after the old version's, in the first input's
//! streams and time bases. Packets that start before what was handed on
//! are left out, and a stream's new setup, as a new picture size's, comes
//! with its first packet, and a picture's with each keyframe after
//! (`splice`). A seek opens the version again where the input has nothing
//! of the target.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use ffmpeg::format::context::Input;
use ffmpeg::{Packet, media};
use ffmpeg_next as ffmpeg;
use parking_lot::Mutex;
use url::Url;

use super::demux::{Feed, Landing, ends_before, next_packet, seek_before};
use super::fetch::fetch;
use super::hls::Ladder;
use super::media_playlist::MediaPlaylist;
use super::segments::{Control, Ending, Fetching, Listed, Reading, serve};
use super::splice::{Splice, Stream};
use super::{AV_TIME_BASE, Shared};
use crate::source::Source;

/// A media playlist longer than this isn't read.
const MAX_PLAYLIST_BYTES: usize = 16 << 20;

/// The most inputs it opens to go on in one: each a version that would
/// not open, or whose segment came too slowly as it opened.
const MOST_OPENS: usize = 4;

/// The media playlists read, by address.
type Playlists = HashMap<String, Arc<MediaPlaylist>>;

/// What is opened of an HLS stream to switch versions as it plays, but
/// its input.
pub(super) struct Switching {
    reading: Arc<Mutex<Reading>>,
    fetching: Arc<Fetching>,
    ladder: Ladder,
    playlists: Playlists,
}

impl Switching {
    /// The version of `ladder` to start at, opened for `source` as
    /// `shared` plays it, and what switches it.
    pub fn open(source: &Source, ladder: Ladder, shared: &Arc<Shared>) -> Result<(Input, Self)> {
        let bitrates = ladder.versions.iter().map(|v| v.bandwidth).collect();
        let control = Control::new(bitrates, ladder.start).context("no versions")?;
        let (ahead, stop) = (Arc::clone(shared), Arc::clone(shared));
        let fetching = Arc::new(Fetching {
            network: Arc::new(super::segments::Ffmpeg),
            time: shared.time().clone(),
            ahead: Arc::new(move || ahead.read_ahead()),
            stop: Arc::new(move || stop.interrupted()),
            control: Mutex::new(control),
            name: source.name(),
        });
        Self::open_with(fetching, ladder)
    }

    /// The version of `ladder` to start at, opened as `fetching` fetches.
    pub fn open_with(fetching: Arc<Fetching>, ladder: Ladder) -> Result<(Input, Self)> {
        let mut playlists = Playlists::new();
        let renditions = vec![0; ladder.renditions.len()];
        let version = ladder.start;
        let opening = open(
            &fetching,
            &ladder,
            &mut playlists,
            version,
            0,
            &renditions,
            true,
        )?;
        let input = opening.input?;
        let switching = Self {
            reading: opening.reading,
            fetching,
            ladder,
            playlists,
        };
        Ok((input, switching))
    }
}

/// An input opening, and what it reads.
struct Opening {
    input: Result<Input, ffmpeg::Error>,
    reading: Arc<Mutex<Reading>>,
}

/// Open `ladder`'s `version` from segment `at` of its playlist, and each
/// rendition from the segment `renditions` says, as `fetching` fetches,
/// reading playlists into `playlists`. Its first segment of the version
/// comes as it is read if `streams_first`.
fn open(
    fetching: &Arc<Fetching>,
    ladder: &Ladder,
    playlists: &mut Playlists,
    version: usize,
    at: usize,
    renditions: &[usize],
    streams_first: bool,
) -> Result<Opening> {
    let chosen = ladder.versions.get(version).context("no such version")?;
    let mut lists = vec![Listed {
        url: chosen.playlist.clone(),
        playlist: playlist(fetching, playlists, &chosen.playlist)?,
        first: at,
    }];
    for (url, &first) in ladder.renditions.iter().zip(renditions) {
        lists.push(Listed {
            url: url.clone(),
            playlist: playlist(fetching, playlists, url)?,
            first,
        });
    }
    let reading = Arc::new(Mutex::new(Reading::new(version, lists, streams_first)));
    let stop = Arc::clone(&fetching.stop);
    let input = ffmpeg_safe::input_stream_serving(
        &chosen.master,
        move || stop(),
        ffmpeg_safe::network_options(),
        serve(Arc::clone(fetching), Arc::clone(&reading)),
    );
    Ok(Opening { input, reading })
}

/// The media playlist at `url`, read once into `playlists`: one that ends,
/// so not a live stream's, with a segment.
fn playlist(
    fetching: &Fetching,
    playlists: &mut Playlists,
    url: &str,
) -> Result<Arc<MediaPlaylist>> {
    if let Some(read) = playlists.get(url) {
        return Ok(Arc::clone(read));
    }
    let stop = Arc::clone(&fetching.stop);
    let options = ffmpeg_safe::network_options();
    let fetched = fetch(url, options, MAX_PLAYLIST_BYTES, move || stop())?
        .with_context(|| format!("{url} is too long"))?;
    let base = Url::parse(&fetched.location).or_else(|_| Url::parse(url))?;
    let text = String::from_utf8(fetched.body).context("not text")?;
    let read = MediaPlaylist::parse(&text, &base).with_context(|| format!("{url} isn't read"))?;
    ensure!(read.ended, "{url} is live");
    ensure!(!read.segments.is_empty(), "{url} lists no segments");
    let read = Arc::new(read);
    playlists.insert(url.to_owned(), Arc::clone(&read));
    Ok(read)
}

/// Where the picture or sound of `streams`, each's kind and start in
/// seconds if it says, starts first, as the player's time does; 0 where
/// none says.
fn first_start(streams: impl Iterator<Item = (media::Type, Option<f64>)>) -> f64 {
    streams
        .filter(|(medium, _)| matches!(medium, media::Type::Video | media::Type::Audio))
        .filter_map(|(_, start)| start)
        .reduce(f64::min)
        .unwrap_or(0.0)
}

/// An HLS stream, read in the version the abr crate picks.
pub(super) struct Versions {
    input: Input,
    reading: Arc<Mutex<Reading>>,
    fetching: Arc<Fetching>,
    ladder: Ladder,
    playlists: Playlists,
    splice: Splice,
    /// Where the playlists start, on the file's timeline, in seconds.
    origin: f64,
}

impl Versions {
    /// `input`, as `switching` opened it, read on.
    pub fn new(input: Input, switching: Switching) -> Self {
        let streams: Vec<Stream> = input
            .streams()
            .map(|stream| {
                let parameters = stream.parameters();
                Stream {
                    medium: parameters.medium(),
                    id: parameters.id(),
                    time_base: stream.time_base(),
                    subtitles: ffmpeg_safe::is_subtitles(&parameters),
                }
            })
            .collect();
        let extradata = input
            .streams()
            .map(|stream| ffmpeg_safe::extradata(&stream.parameters()).to_vec())
            .collect();
        let origin = first_start(input.streams().map(|stream| {
            let start = stream.start_time();
            let seconds = start as f64 * f64::from(stream.time_base());
            let says = start != ffmpeg::ffi::AV_NOPTS_VALUE;
            (stream.parameters().medium(), says.then_some(seconds))
        }));
        Self {
            splice: Splice::new(streams, extradata),
            origin,
            input,
            reading: switching.reading,
            fetching: switching.fetching,
            ladder: switching.ladder,
            playlists: switching.playlists,
        }
    }

    /// Whether `input` has the first input's streams, by kind and codec.
    fn plays_as_first(&self, input: &Input) -> bool {
        input.streams().count() == self.splice.streams().len()
            && input
                .streams()
                .zip(self.splice.streams())
                .all(|(stream, first)| {
                    let parameters = stream.parameters();
                    parameters.medium() == first.medium && parameters.id() == first.id
                })
    }

    /// Go on from `input`, which reads as `reading` says: its streams'
    /// time bases kept, and a stream's new setup to hand on.
    fn adopt(&mut self, input: Input, reading: Arc<Mutex<Reading>>) {
        for (index, stream) in input.streams().enumerate() {
            let parameters = stream.parameters();
            (self.splice).follow(
                index,
                stream.time_base(),
                ffmpeg_safe::extradata(&parameters),
            );
        }
        self.input = input;
        self.reading = reading;
    }

    /// Segment `at` of version `from`'s playlist, as a segment of version
    /// `to`'s. As it is if a playlist won't read, as the version then won't
    /// open.
    fn segment_in(&mut self, from: usize, at: usize, to: usize) -> usize {
        let mut list = |version: usize| {
            let url = &self.ladder.versions[version].playlist;
            playlist(&self.fetching, &mut self.playlists, url).ok()
        };
        match (list(from), list(to)) {
            (Some(from), Some(to)) => to.segment_like(&from, at),
            _ => at,
        }
    }

    /// Open version `version` from segment `at` of its playlist, each
    /// rendition from the segment `renditions` says, and go on from it:
    /// from the version the input read before, if that one won't open or
    /// plays otherwise. A segment that comes too slowly as it opens goes
    /// on in the version it was dropped for.
    fn go_on(
        &mut self,
        mut version: usize,
        mut at: usize,
        renditions: &[usize],
        streams_first: bool,
    ) -> Result<(), ffmpeg::Error> {
        let before = self.reading.lock().version;
        for _ in 0..MOST_OPENS {
            let opened = open(
                &self.fetching,
                &self.ladder,
                &mut self.playlists,
                version,
                at,
                renditions,
                streams_first,
            );
            let failed = match opened {
                Ok(Opening {
                    input: Ok(input),
                    reading,
                }) if self.plays_as_first(&input) => {
                    self.adopt(input, reading);
                    return Ok(());
                }
                Ok(Opening {
                    input: Ok(_),
                    reading: _,
                }) => {
                    let name = &self.fetching.name;
                    log::warn!("{name}: version {version} plays otherwise: no more switching");
                    self.fetching.control.lock().fixed = true;
                    None
                }
                Ok(Opening {
                    input: Err(err),
                    reading,
                }) => Some((err.into(), reading.lock().ending)),
                Err(err) => Some((err, None)),
            };
            if (self.fetching.stop)() {
                return Err(ffmpeg::Error::Exit);
            }
            if let Some((_, Some(ending))) = &failed {
                at = self.segment_in(version, ending.at, ending.version);
                version = ending.version;
                continue;
            }
            if let Some((err, None)) = failed {
                let name = &self.fetching.name;
                log::warn!("{name}: version {version} won't open: {err:#}: no more switching");
                self.fetching.control.lock().fixed = true;
            }
            if version == before {
                return Err(ffmpeg::Error::Eof);
            }
            at = self.segment_in(version, at, before);
            version = before;
        }
        Err(ffmpeg::Error::Eof)
    }

    /// The input ended as `ending` says: go on in the version it says.
    fn switch(&mut self, ending: Ending) -> Result<(), ffmpeg::Error> {
        let (from, renditions) = {
            let reading = self.reading.lock();
            (reading.version, reading.renditions_on())
        };
        let at = self.segment_in(from, ending.at, ending.version);
        self.splice.switched();
        self.go_on(ending.version, at, &renditions, false)
    }

    /// Go where a seek to `target`, in `AV_TIME_BASE` units, can land with
    /// `seek`: in the input it reads, if that has it and goes on in the
    /// same version, else in the version opened again where the target is.
    fn seek(
        &mut self,
        target: i64,
        seek: impl FnOnce(&mut Input) -> Result<(), ffmpeg::Error>,
        reopened_lands: bool,
    ) -> Result<(), ffmpeg::Error> {
        self.fetching.control.lock().seeked();
        self.splice.seeked();
        let seconds = target as f64 / AV_TIME_BASE - self.origin;
        let (version, ending, covered) = {
            let reading = self.reading.lock();
            let covered = reading.lists.iter().all(|list| {
                let first = list.playlist.segments.get(list.first);
                first.is_some_and(|segment| segment.start <= seconds)
            });
            (reading.version, reading.ending, covered)
        };
        if ending.is_none() && covered {
            self.reading.lock().streams_first = true;
            return seek(&mut self.input);
        }
        let version = ending.map_or(version, |ending| ending.version);
        let renditions = (self.reading.lock().lists.iter().skip(1))
            .map(|list| list.playlist.at(seconds))
            .collect::<Vec<_>>();
        let url = &self.ladder.versions[version].playlist;
        let at =
            playlist(&self.fetching, &mut self.playlists, url).map_or(0, |list| list.at(seconds));
        self.go_on(version, at, &renditions, true)?;
        if reopened_lands {
            // Opened at the segment the target is in, which starts on a
            // keyframe before it.
            return Ok(());
        }
        seek(&mut self.input)
    }
}

impl Feed for Versions {
    fn read(&mut self) -> Result<Packet, ffmpeg::Error> {
        loop {
            let read = next_packet(&mut self.input);
            let ending = self.reading.lock().ending;
            match (read, ending) {
                (Ok(packet), _) => {
                    if let Some(packet) = self.splice.handed(packet) {
                        return Ok(packet);
                    }
                }
                // Stopped, or reading on past what can't be read.
                (Err(err @ (ffmpeg::Error::Exit | ffmpeg::Error::InvalidData)), _) => {
                    return Err(err);
                }
                (Err(ffmpeg::Error::Other { errno }), _)
                    if errno == ffmpeg::util::error::EAGAIN =>
                {
                    return Err(ffmpeg::Error::Other { errno });
                }
                // What the input had, all handed on.
                (Err(_), Some(ending)) => self.switch(ending)?,
                (Err(err), None) => return Err(err),
            }
        }
    }

    fn seek_before(&mut self, target: i64, by: Option<usize>) -> Result<(), ffmpeg::Error> {
        self.seek(target, |input| seek_before(input, target, by), true)
    }

    fn seek_after(&mut self, target: i64) -> Result<(), ffmpeg::Error> {
        self.seek(target, |input| input.seek(target, target..), false)
    }

    fn ends_before(&self, index: usize, seconds: f64) -> bool {
        ends_before(&self.input, index, seconds)
    }

    fn go_live(&mut self, _first: Option<(usize, f64)>, _name: &str) -> Landing {
        // A stream whose versions it switches between ends: it isn't live.
        Landing::default()
    }
}

#[cfg(test)]
#[path = "tests/versions.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/versions_samples.rs"]
mod samples;
