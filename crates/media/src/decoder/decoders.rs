//! The decoders for the tracks that play.
//!
//! They change when the user selects another track, or only the forced events
//! of the subtitles. This module also holds the tracks of other files, which
//! are the subtitle files beside the video and the files that the user added.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use ffmpeg_next as ffmpeg;
use subtitles::bitmap::vobsub;
use subtitles::captions::Kind;
use subtitles::{CueTiming, Fonts};

use super::AV_TIME_BASE;
use super::audio::AudioDecoder;
use super::captions::VideoCaptions;
use super::demux::{Demuxer, PacketQueue};
use super::sound_file::SoundFile;
use super::video::{Keeping, VideoDecoder};
use super::{DecodeOptions, Session, Shared, StreamInfo, projection};
use crate::details::{AudioDetails, VideoDetails};
use crate::external::{self, Reading, SubtitleFile};
use crate::frame_cache::{Joined, Place};
use crate::source::Source;
use crate::subtitles::SubtitleDecoder;
use crate::tracks::{Track, TrackKind};

/// A track of another file: which, of what kind, the stream in the file,
/// and the SAMI class it shows, if it shows one alone.
pub(super) struct FileTrack {
    pub(super) index: usize,
    pub(super) kind: TrackKind,
    pub(super) path: PathBuf,
    pub(super) stream: usize,
    pub(super) class: Option<String>,
}

/// The decoders for the tracks playing.
pub(super) struct Decoders {
    pub(super) streams: Vec<StreamInfo>,
    pub(super) options: DecodeOptions,
    /// The video's coded size, which bitmap subtitles are placed on when
    /// they don't say.
    pub(super) canvas: Option<(u32, u32)>,
    /// The video's frames a second, which subtitle files timed in frames
    /// are timed in when they don't say how many a second.
    pub(super) frame_rate: Option<f64>,
    /// The tracks of other files: the subtitle files beside the video,
    /// numbered after its streams, and those added as it plays.
    pub(super) files: Vec<FileTrack>,
    /// The fonts the file's attachments hold, which its ASS and SSA tracks,
    /// and those of the files beside it, are drawn with.
    fonts: Option<Arc<Fonts>>,
    /// The files of those, till a track that can use them plays.
    font_files: Vec<Vec<u8>>,
    /// The IFO beside a DVD's VOB, which its subpictures' palette is in.
    palette: Option<PathBuf>,
    /// The file it is, where it's one, whose movie may say more of its
    /// subtitles than FFmpeg gives.
    file: Option<PathBuf>,
    pub(super) video: Option<VideoDecoder>,
    /// Where the frames of its video are kept: the cache of its file, once
    /// its player joined it (`join`).
    pub(super) place: Place,
    /// The video track let go of as it rests, paused, or follows another
    /// player of the file: opened again at the next seek (`wake`), or to
    /// play on (`wake_on`).
    resting: Option<Resting>,
    pub(super) audio: Option<AudioDecoder>,
    /// What reads the sound playing, when it comes from a file of its own.
    pub(super) sound_file: Option<SoundFile>,
    pub(super) subtitle: Option<SubtitleDecoder>,
    /// The packets of the subtitles playing, when they come from a file.
    pub(super) subtitle_file: Option<SubtitleFile>,
    /// The subtitle file to play next, being read; what plays plays on
    /// until it is.
    reading: Option<Reading>,
    /// The number of the last pick of subtitles done.
    pub(super) subtitle_pick: u64,
    /// When the subtitles show, as the player has them.
    pub(super) timing: CueTiming,
    /// Whether the subtitles playing show their forced events alone.
    pub(super) forced_alone: bool,
    /// The CEA-608 captions the video's packets may carry.
    pub(super) captions: Option<VideoCaptions>,
    /// Whether the video's own subtitles play read whole, as a file's are,
    /// rather than as the demuxer reads them: to show sooner than their
    /// packets come, as those timed for another frame rate are.
    whole: bool,
    /// Where the media starts in the file, in its timestamps: what the
    /// video's subtitles, read whole, are timed from.
    pub(super) start: f64,
}

impl Decoders {
    /// For `input`'s streams, opened from `source`, none of them open, the
    /// frames kept in `place`.
    pub(super) fn new(
        input: &ffmpeg::format::context::Input,
        options: DecodeOptions,
        source: &Source,
        place: Place,
    ) -> Self {
        let file = match source {
            Source::File(path) => Some(path.clone()),
            Source::Url(_) => None,
        };
        let mut streams: Vec<_> = input.streams().map(|s| StreamInfo::of(&s)).collect();
        if let Some(path) = &file {
            projection::add_meshes(path, input, &mut streams);
        }
        let (fonts, font_files) = Fonts::new(&ffmpeg_safe::attached_fonts(input), None);
        Self {
            streams,
            options,
            canvas: None,
            frame_rate: None,
            files: Vec::new(),
            fonts,
            font_files,
            palette: file.as_deref().and_then(vobsub::ifo_beside),
            file,
            video: None,
            place,
            resting: None,
            audio: None,
            sound_file: None,
            subtitle: None,
            subtitle_file: None,
            reading: None,
            subtitle_pick: 0,
            timing: CueTiming::default(),
            forced_alone: false,
            captions: None,
            whole: false,
            start: 0.0,
        }
    }

    /// The track playing, or for subtitles the file being read to play.
    pub(super) fn selected(&self, kind: TrackKind) -> Option<usize> {
        match kind {
            TrackKind::Video => self.video.as_ref().map(|v| v.index),
            TrackKind::Audio => self.audio.as_ref().map(|a| a.index),
            TrackKind::Subtitle => self
                .reading
                .as_ref()
                .map(|reading| reading.index)
                .or_else(|| self.subtitle.as_ref().map(|s| s.index)),
        }
    }

    /// Whether it may rest, paused (`rest`): it decodes a file's video.
    pub(super) fn may_rest(&self) -> bool {
        self.file.is_some() && self.video.is_some()
    }

    /// What waking it to show the frame at `time` takes, resting
    /// (`VideoDecoder::wake_cost`); nothing where its video is decoded to
    /// the end, as playing on decodes no more.
    pub(super) fn wake_cost(&self, time: f64) -> Option<Duration> {
        let video = self.video.as_ref()?;
        if video.finished {
            return Some(Duration::ZERO);
        }
        video.wake_cost(time)
    }

    /// Whether it rests, or follows.
    pub(super) fn rests(&self) -> bool {
        self.resting.is_some()
    }

    /// Rest, paused: let go of the video decoder and the packets read for
    /// it, till `wake` or `wake_on`. The frames it queued stay, to play
    /// from at once as it wakes.
    pub(super) fn rest(&mut self, demuxer: &Demuxer) {
        let Some(video) = self.video.take() else {
            return;
        };
        self.resting = Some(Resting {
            index: video.index,
            pick: video.pick,
            decoded_to: video.position(),
            follows: None,
        });
        demuxer.select(TrackKind::Video, None);
    }

    /// Follow another player of the file, having queued the frame it kept
    /// at `pts`: let go of the video decoder and the packets read for it,
    /// as resting does, rung as that one decodes on, plays or not, or
    /// goes.
    pub(super) fn follow(&mut self, demuxer: &Demuxer, shared: &Arc<Shared>, pts: f64) {
        let Some(video) = self.video.take() else {
            return;
        };
        self.resting = Some(Resting {
            index: video.index,
            pick: video.pick,
            decoded_to: Some(pts),
            follows: Some(Follows {
                most: video.max_queued_frames(),
                frame_duration: video.frame_duration,
            }),
        });
        demuxer.select(TrackKind::Video, None);
        let Place { cache, taker } = &self.place;
        cache.follow_for(*taker, Some(shared.bell()));
    }

    /// How it follows another player of the file, if it does: the pick of
    /// the video it plays, and the time of the frame it queued last.
    pub(super) fn following(&self) -> Option<(Follows, u64, f64)> {
        let resting = self.resting.as_ref()?;
        Some((resting.follows?, resting.pick, resting.decoded_to?))
    }

    /// Following, it queued the frame at `pts` too.
    pub(super) fn followed(&mut self, pts: f64) {
        if let Some(resting) = &mut self.resting {
            resting.decoded_to = Some(pts);
        }
    }

    /// Whether the captions its video's packets carry play.
    pub(super) fn plays_captions(&self) -> bool {
        let (Some(captions), Some(subtitle)) = (&self.captions, &self.subtitle) else {
            return false;
        };
        captions.kind(subtitle.index).is_some()
    }

    /// No longer resting, nor following.
    fn woken(&mut self) -> Option<Resting> {
        let resting = self.resting.take()?;
        if resting.follows.is_some() {
            self.place.cache.follow_for(self.place.taker, None);
        }
        Some(resting)
    }

    /// Keep frames in `place` from now on, its player having joined the cache
    /// of the file, and those kept till now in the cache of `before`, too.
    pub(super) fn join(&mut self, place: Place, before: &Joined) {
        if let Some(video) = &mut self.video {
            // The picture made apart last is put where those before it are.
            video.converted();
            if let Some(keeping) = &mut video.keeping {
                keeping.place = place.clone();
            }
        }
        before.cache.move_to(&place.cache);
        self.place = place;
    }

    /// Let go of the frames kept, as it rests long: its player has them kept
    /// again (`Report::KeptGone`).
    pub(super) fn let_go_of_kept(&self, shared: &Shared) {
        self.place.cache.close_for(self.place.taker);
        shared.kept_gone();
    }

    /// Open the video decoder let go of as it rested again, its packets
    /// read from the next seek, which decodes what was queued again.
    pub(super) fn wake(&mut self, demuxer: &Demuxer, shared: &Shared) -> Result<()> {
        let Some(Resting { index, pick, .. }) = self.woken() else {
            return Ok(());
        };
        let decoder = self.reopened(index, shared)?;
        let queue = self.video_queue(&decoder);
        self.video = Some(decoder);
        demuxer.select(TrackKind::Video, queue);
        self.keep_video(pick);
        Ok(())
    }

    /// Open the video decoder let go of as it rested again, to play on
    /// after the frame it decoded last, queued, or else from `now`: its
    /// packets read again from the keyframe before it, the sound read on
    /// as it was, and the frames to it decoded without being queued again
    /// (`VideoDecoder::skip_to`).
    pub(super) fn wake_on(
        &mut self,
        demuxer: &Demuxer,
        shared: &Shared,
        now: f64,
        start_offset: f64,
    ) -> Result<()> {
        let Some(resting) = self.woken() else {
            return Ok(());
        };
        let mut decoder = self.reopened(resting.index, shared)?;
        decoder.skip_to = resting.decoded_to;
        let from = resting.decoded_to.unwrap_or(now);
        let queue = self.video_queue(&decoder);
        self.video = Some(decoder);
        if let Some(queue) = queue {
            let target = ((from + start_offset).max(0.0) * AV_TIME_BASE) as i64;
            demuxer.rewind(queue, target);
        }
        self.keep_video(resting.pick);
        Ok(())
    }

    /// Track `index`'s video decoder, opened again, for the player
    /// `shared` is of.
    fn reopened(&self, index: usize, shared: &Shared) -> Result<VideoDecoder> {
        let stream = self.stream(index)?;
        let decoder = VideoDecoder::timed(stream, &self.options, shared.time())?;
        Ok(decoder.with_layers(stream, &self.streams))
    }

    /// Note `tracks` of other files, numbered already, as tracks to play.
    pub(super) fn add(&mut self, tracks: &[Track]) {
        self.files.extend(tracks.iter().filter_map(|track| {
            let file = track.file.as_ref()?;
            Some(FileTrack {
                index: track.index,
                kind: track.kind,
                path: file.path.clone(),
                stream: file.stream,
                class: track.class.clone(),
            })
        }));
    }

    /// Track `index`, of `kind`, if it's another file's.
    pub(super) fn file(&self, index: usize, kind: TrackKind) -> Option<&FileTrack> {
        self.files
            .iter()
            .find(|file| file.index == index && file.kind == kind)
    }

    fn stream(&self, index: usize) -> Result<&StreamInfo> {
        self.streams
            .get(index)
            .ok_or_else(|| anyhow!("there is no stream {index}"))
    }

    /// A decoder for subtitle stream `index`.
    pub(super) fn open_subtitles(&self, index: usize) -> Result<SubtitleDecoder> {
        let stream = self.stream(index)?;
        let decoder = SubtitleDecoder::new(
            index,
            &stream.parameters,
            stream.time_base,
            self.canvas,
            None,
            self.fonts.clone(),
            self.palette.as_deref(),
        )?;
        Ok(match &self.file {
            Some(path) => decoder.in_file(path, stream.id),
            None => decoder,
        })
    }

    /// Start reading subtitles `index` if they come from a file, on a
    /// thread of its own, as a file can be large and far away: they play
    /// once it is read (`take_read`). Says whether they do.
    pub(super) fn read_subtitles(&mut self, index: usize, shared: &Arc<Shared>) -> Result<bool> {
        let (file, start) = match (self.file(index, TrackKind::Subtitle), &self.file) {
            (Some(file), _) => ((file.path.clone(), file.stream, file.class.clone()), 0.0),
            (None, Some(path)) if self.whole => ((path.clone(), index, None), self.start),
            _ => return Ok(false),
        };
        let shared = shared.clone();
        let video = external::Video {
            canvas: self.canvas,
            frame_rate: self.frame_rate,
            fonts: self.fonts.clone(),
        };
        let reading = Reading::start(file, index, (video, start), move || {
            shared.ring();
        })?;
        self.reading = Some(reading);
        Ok(true)
    }

    /// Play the subtitle file being read once it is, from a little before
    /// the playhead, in place of what played. Says whether it was read.
    pub(super) fn take_read(&mut self, demuxer: &Demuxer, shared: &Shared, name: &str) -> bool {
        let Some(read) = self.reading.as_ref().and_then(Reading::take) else {
            return false;
        };
        self.reading = None;
        match read {
            Ok((decoder, mut file)) => {
                file.seek(self.timing.cue_time(shared.clock().now()));
                // The other track's cues go.
                shared.clear_cues();
                // A file's subtitles don't come from the demuxer.
                self.play_subtitles(decoder, Some(file), None, demuxer);
            }
            Err(err) => log::warn!("{name}: can't play that track: {err:#}"),
        }
        self.say_subtitles(shared);
        true
    }

    /// Say what subtitles play, and how, as of the last pick done.
    fn say_subtitles(&self, shared: &Shared) {
        shared.played_subtitles(
            self.selected(TrackKind::Subtitle),
            self.forced_alone,
            self.subtitle_pick,
        );
    }

    /// Play another track, or no subtitles (video and audio can't be turned
    /// off), as pick number `pick` asks, as of the `session`'s seek. A
    /// track that can't be decoded leaves the one playing as it is.
    pub(super) fn switch(
        &mut self,
        kind: TrackKind,
        index: Option<usize>,
        pick: u64,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
        session: &Session,
    ) {
        let (name, serial) = (session.name, session.serial);
        if self.selected(kind) != index {
            // Another subtitle track shows whole.
            let forced = kind == TrackKind::Subtitle && std::mem::take(&mut self.forced_alone);
            if let Err(err) = self.try_switch(kind, index, serial, demuxer, shared) {
                log::warn!("{name}: can't play that track: {err:#}");
                self.forced_alone = forced;
            }
        }
        // Whatever happened, say what plays.
        if kind == TrackKind::Subtitle {
            self.subtitle_pick = pick;
            self.say_subtitles(shared);
        } else {
            shared.played(kind, self.selected(kind), pick);
        }
        // The frames it keeps from now on are of this pick.
        if kind == TrackKind::Video {
            self.keep_video(pick);
        }
    }

    /// Keep the frames the video decoder decodes, of pick `pick` of its
    /// track, while its player's paused.
    pub(super) fn keep_video(&mut self, pick: u64) {
        if let Some(video) = &mut self.video {
            video.pick = pick;
            let place = &self.place;
            (video.keeping).get_or_insert_with(|| Keeping::decoder(place.clone()));
        }
    }

    /// Show the subtitles playing's forced events `alone`, or all of them,
    /// as pick number `pick` asks: opened again, so what shows is decoded
    /// again from the packets kept of them, or their file read again.
    pub(super) fn show_forced(
        &mut self,
        alone: bool,
        pick: u64,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
        name: &str,
    ) {
        if let Some(index) = self.selected(TrackKind::Subtitle)
            && self.forced_alone != alone
        {
            self.forced_alone = alone;
            self.subtitle = None;
            self.subtitle_file = None;
            self.reading = None;
            if let Err(err) = self.try_switch(TrackKind::Subtitle, Some(index), 0, demuxer, shared)
            {
                log::warn!("{name}: can't play those subtitles: {err:#}");
            }
        }
        self.subtitle_pick = pick;
        self.say_subtitles(shared);
    }

    /// Play the video's own subtitles read whole, as a file's are, or as
    /// the demuxer reads them, as `whole` has it: those playing now opened
    /// again so, as pick number `pick` asks.
    pub(super) fn read_whole(
        &mut self,
        whole: bool,
        pick: u64,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
        name: &str,
    ) {
        if self.whole == whole {
            return;
        }
        self.whole = whole;
        if let Some(index) = self.selected(TrackKind::Subtitle)
            && self.file(index, TrackKind::Subtitle).is_none()
            && self
                .captions
                .as_ref()
                .is_none_or(|c| c.kind(index).is_none())
        {
            self.subtitle = None;
            self.subtitle_file = None;
            self.reading = None;
            if let Err(err) = self.try_switch(TrackKind::Subtitle, Some(index), 0, demuxer, shared)
            {
                log::warn!("{name}: can't play those subtitles: {err:#}");
            }
        }
        self.subtitle_pick = pick;
        self.say_subtitles(shared);
    }

    fn try_switch(
        &mut self,
        kind: TrackKind,
        index: Option<usize>,
        serial: u64,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
    ) -> Result<()> {
        let Some(index) = index else {
            if kind == TrackKind::Subtitle {
                demuxer.select(kind, None);
                self.subtitle = None;
                self.subtitle_file = None;
                self.reading = None;
                shared.clear_cues();
            }
            return Ok(());
        };
        if kind == TrackKind::Subtitle {
            // Back to what plays, while another was read.
            if self.subtitle.as_ref().is_some_and(|s| s.index == index) {
                self.reading = None;
                return Ok(());
            }
            if self.play_captions(index, demuxer, shared)? || self.read_subtitles(index, shared)? {
                return Ok(());
            }
            let decoder = self.open_subtitles(index)?;
            // The other track's cues go; this one's come from the packets
            // kept of it, without a seek.
            shared.clear_cues();
            let queue = PacketQueue::new(index, f64::from(self.stream(index)?.time_base));
            self.play_subtitles(decoder, None, Some(queue), demuxer);
            return Ok(());
        }
        if kind == TrackKind::Audio
            && let Some(file) = self.file(index, kind)
        {
            return self.play_sound_file(file.index, serial, demuxer, shared);
        }
        let stream = self.stream(index)?;
        let mut queue =
            Some(PacketQueue::new(index, f64::from(stream.time_base)).ending_at(stream.end));
        match kind {
            TrackKind::Video => {
                let decoder = VideoDecoder::timed(stream, &self.options, shared.time())?
                    .with_layers(stream, &self.streams);
                queue = self.video_queue(&decoder);
                let (size, orientation) = (decoder.display_size(), decoder.orientation);
                let immersive = decoder.immersive;
                let frame_rate = 1.0 / decoder.frame_duration;
                let codec = decoder.codec_name();
                let details = VideoDetails::of(&decoder.decoder);
                shared.update_info(move |info| {
                    info.video_size = Some(size);
                    info.orientation = orientation;
                    info.immersive = immersive;
                    info.frame_rate = Some(frame_rate);
                    info.video_codec = Some(codec);
                    info.video_details = Some(details);
                    info.hardware = None;
                    info.alpha = false;
                });
                self.video = Some(decoder);
                // Awake, with the track picked.
                self.woken();
            }
            TrackKind::Audio => {
                let output = shared
                    .audio()
                    .cloned()
                    .ok_or_else(|| anyhow!("no audio output device is available"))?;
                let decoder = AudioDecoder::new(stream, output)?;
                say_sound(&decoder, shared);
                self.audio = Some(decoder);
                self.sound_file = None;
            }
            TrackKind::Subtitle => unreachable!("subtitles are switched above"),
        }
        demuxer.select(kind, queue);
        Ok(())
    }

    /// Play the sound of track `index`, another file's, from the playhead,
    /// as of seek `serial`, in place of what played: read from that file,
    /// the video's own read without it.
    fn play_sound_file(
        &mut self,
        index: usize,
        serial: u64,
        demuxer: &Demuxer,
        shared: &Arc<Shared>,
    ) -> Result<()> {
        let output = shared
            .audio()
            .cloned()
            .ok_or_else(|| anyhow!("no audio output device is available"))?;
        let file = self
            .file(index, TrackKind::Audio)
            .ok_or_else(|| anyhow!("there is no track {index}"))?;
        let at = shared.clock().now();
        let (decoder, sound_file) = SoundFile::open(file, output, at, serial, shared)?;
        say_sound(&decoder, shared);
        self.audio = Some(decoder);
        self.sound_file = Some(sound_file);
        demuxer.select(TrackKind::Audio, None);
        Ok(())
    }

    /// Play the captions the video's packets carry, if they're track
    /// `index`: from the next decoded, in place of what played. Says
    /// whether they are.
    fn play_captions(&mut self, index: usize, demuxer: &Demuxer, shared: &Shared) -> Result<bool> {
        let Some((captions, kind)) = self
            .captions
            .as_ref()
            .and_then(|captions| Some((captions, captions.kind(index)?)))
        else {
            return Ok(false);
        };
        let video = &self.streams[captions.video];
        let decoder = SubtitleDecoder::new(
            index,
            &ffmpeg_safe::caption_parameters(),
            video.time_base,
            self.canvas,
            None,
            None,
            None,
        )?;
        let decoder = match kind {
            Kind::Cea608 => decoder,
            Kind::Cea708 => decoder.cea708(video.wide()),
        };
        shared.clear_cues();
        // They come with the video's packets.
        self.play_subtitles(decoder, None, None, demuxer);
        Ok(true)
    }

    /// Play `decoder`'s subtitles in place of what played (or was being
    /// read to), from `file`, or else `queue`'s packets, if any.
    fn play_subtitles(
        &mut self,
        mut decoder: SubtitleDecoder,
        file: Option<SubtitleFile>,
        queue: Option<PacketQueue>,
        demuxer: &Demuxer,
    ) {
        self.reading = None;
        self.load_fonts(&mut decoder);
        self.subtitle = Some(decoder.forced_alone(self.forced_alone));
        self.subtitle_file = file;
        demuxer.select(TrackKind::Subtitle, queue);
    }

    /// Load the fonts `decoder`'s lines are drawn with, if it's of an ASS or
    /// SSA track: those the track brings, and its file's, once. None of their
    /// files is kept here.
    pub(super) fn load_fonts(&mut self, decoder: &mut SubtitleDecoder) {
        let Some(mut files) = decoder.take_font_files() else {
            return;
        };
        files.append(&mut self.font_files);
        if let Some(loader) = &self.options.fonts
            && !files.is_empty()
        {
            loader.load(files);
        }
    }

    /// The packets to queue for `video`: its stream's, and its enhancement
    /// layer's when that has one of its own.
    pub(super) fn video_queue(&self, video: &VideoDecoder) -> Option<PacketQueue> {
        let stream = &self.streams[video.index];
        let queue =
            PacketQueue::new(video.index, f64::from(stream.time_base)).ending_at(stream.end);
        Some(match video.layer_stream() {
            Some(layer) => queue.with_layer(layer, self.streams[layer].time_base, stream.time_base),
            None => queue,
        })
    }

    /// Go on with the subtitles of a file from `time` on the player's clock,
    /// which may be another time on their own (`timing`).
    pub(super) fn seek_subtitles(&mut self, time: f64) {
        if let Some(file) = &mut self.subtitle_file {
            file.seek(self.timing.cue_time(time));
        }
    }

    /// After a seek to `time`.
    pub(super) fn reset(&mut self, time: f64) {
        if let Some(v) = &mut self.video {
            v.reset();
        }
        if let Some(a) = &mut self.audio {
            a.reset();
        }
        if let Some(s) = &mut self.subtitle {
            s.reset();
        }
        self.seek_subtitles(time);
        if let Some(captions) = &mut self.captions {
            captions.reset();
        }
    }
}

/// A video track let go of as it rests, paused.
struct Resting {
    index: usize,
    /// The pick of it it decoded.
    pick: u64,
    /// The time of the frame it decoded last, queued.
    decoded_to: Option<f64>,
    /// How it follows another player of the file, if it does.
    follows: Option<Follows>,
}

/// A video decoder let go of to follow another player of the file: how
/// many frames it queues at most, and how long each shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Follows {
    pub most: usize,
    pub frame_duration: f64,
}

/// Say what sound `decoder` plays.
fn say_sound(decoder: &AudioDecoder, shared: &Shared) {
    let codec = decoder.codec_name();
    let details = AudioDetails::of(&decoder.decoder);
    shared.update_info(move |info| {
        // A sound file's, where the video has none of its own.
        info.has_audio = true;
        info.audio_codec = Some(codec);
        info.audio_details = Some(details);
    });
}

#[cfg(test)]
#[path = "tests/decoders.rs"]
pub(super) mod tests;
