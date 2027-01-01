//! The model of a block: what it plays, and how.
//!
//! A block holds a file or a stream, which plays here or on the device that
//! the block casts to (`Playback`). It also holds the playlist and the folder
//! of the file, the selected tracks, the picture adjustments, the delays and
//! the notes. The API reads the state of the block from here.
//!
//! Nothing in this module draws. A [`BlockView`](super::BlockView) draws the
//! block, and its controls run commands on the block. The fields are private
//! to this file and its submodules. The view reads them through methods.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, Bounds, Context, EventEmitter, Pixels, RenderImage, SharedString, Task};

use self::ab_loop::AbLoop;
use self::playback::Playback;
use self::received::Received;
use self::saved::{HELD, Trust};
use self::sync::Delays;
use super::around::{Around, Folders, Step};
use super::console_window_view::ConsoleWindowView;
use super::equalizer_window_view::EqualizerWindowView;
use super::overlays::Overlays;
use super::playlist::Playlist;
use super::playlist_window_view::PlaylistWindowView;
use super::routing::Routing;
use super::side::Side;
use crate::api::events::{self, cues};
use crate::api::{self, Invocation, Run};
use crate::audio::OutputLease;
use crate::cast::Device;
use crate::equalizer::BlockEqualizer;
use crate::hooks::Unhooked;
use crate::id::Id;
use crate::progress::{self, Kept, Note};
use crate::recents;
use crate::resources::Resources;
use crate::settings::{AudioDevice, OverVideo, Settings, Upscaling, VideoFit};
use crate::time::Seconds;
use media::added::Added;
use media::chapters;
use media::clock::Time;
use media::decoder::MediaInfo;
use media::filtering::SharedFilters;
use media::framing::{Adjustments, BARS_CUT, Framing};
use media::loudness::Measured;
use media::nudge::Nudge;
use media::picking::{Carried, Picked, Wanted};
use media::picture::SharedTone;
use media::player::Tick;
use media::sphere::Facing;
use media::zoom::Zoom;
use media::{Certificates, Effects, Mixer, Picture, PlayerOptions, Source, Tags};

// The model's own files, which alone reach its fields besides this one:
// what draws it goes through its methods.
#[path = "ab_loop.rs"]
pub(super) mod ab_loop;
#[path = "adding.rs"]
pub(super) mod adding;
#[path = "adjust.rs"]
pub(super) mod adjust;
#[path = "cast.rs"]
pub(super) mod cast;
#[path = "clip.rs"]
pub(super) mod clip;
#[path = "commands.rs"]
pub(super) mod commands;
#[path = "console.rs"]
pub(super) mod console;
#[path = "console_window.rs"]
pub(super) mod console_window;
#[path = "effects.rs"]
pub(super) mod effects;
#[path = "equalizer_window.rs"]
pub(super) mod equalizer_window;
#[path = "failed.rs"]
pub(super) mod failed;
#[cfg(target_os = "macos")]
#[path = "get_info+macos.rs"]
mod get_info;
#[path = "inspect.rs"]
pub(super) mod inspect;
#[path = "loudness.rs"]
mod loudness;
#[path = "osd.rs"]
pub(super) mod osd;
#[path = "playback.rs"]
pub(super) mod playback;
#[path = "playlist_editing.rs"]
pub(super) mod playlist_editing;
#[path = "playlist_window.rs"]
pub(super) mod playlist_window;
#[path = "recap.rs"]
mod recap;
#[path = "received.rs"]
pub(super) mod received;
#[path = "saved.rs"]
pub mod saved;
#[path = "screenshot.rs"]
pub mod screenshot;
#[path = "skip.rs"]
pub(super) mod skip;
#[path = "speed.rs"]
pub(super) mod speed;
#[path = "sync.rs"]
pub(super) mod sync;
#[path = "zoom.rs"]
pub(super) mod zoom;

/// An event that a block sends to the view that draws it.
pub enum BlockEvent {
    /// Another file opened in place of the file that the block played.
    ///
    /// The event holds the pictures of the previous file. The view must
    /// release them as it releases all pictures that it drew.
    Reopened(Vec<Picture>),
    /// Picture in Picture must open (`true`) or close (`false`).
    PictureInPicture(bool),
    /// The block was told where to play ([`Block::cast_to`]). The view closes
    /// its cast menu.
    CastTo,
    /// Something changed that the menus show or that events report.
    ///
    /// A block sends this event at most once in each tick.
    Changed,
}

/// The state of Picture in Picture, as the view of the block reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PictureInPicture {
    #[default]
    Closed,
    /// Picture in Picture was requested, but it does not show the video yet.
    Opening,
    Open,
}

/// A block's change record: what the menus show of it and events tell of
/// it, but where it is, as it last told of it (`Block::tell_changes`).
#[derive(Default)]
struct Told {
    /// What its file holds, held: changed, it is another (`Arc::make_mut`).
    info: Option<Arc<MediaInfo>>,
    /// The device it casts to.
    casting: Option<Device>,
    playlist: Option<Playlist>,
    /// The rest of it.
    shown: Shown,
}

/// What `Told` has of a block, but what's compared in place.
#[derive(Default, PartialEq)]
struct Shown {
    /// The chapter it's in.
    chapter: Option<usize>,
    label: Option<String>,
    title: SharedString,
    /// Counts the files opened in it.
    opening: u64,
    /// It knows what its file holds, and whether it has a cover.
    known: bool,
    cover_known: bool,
    failed: Option<String>,
    /// It plays, and has moved since it was set to.
    playing: bool,
    ended: bool,
    /// Counts the seeks, and where the last went.
    seeks: (u64, f64),
    /// Counts the times it went anywhere, also by itself, as a loop does.
    /// None while the seek bar is dragged.
    jumps: Option<u64>,
    /// There's a file before it, and one after it.
    beside: [bool; 2],
    duration: Option<f64>,
    volume: f32,
    muted: bool,
    speed: f64,
    picture_in_picture: bool,
    looping: bool,
    ab_loop: AbLoop,
    deinterlace: bool,
    effects: Effects,
    console: bool,
    console_window: bool,
    equalizer_window: bool,
    playlist_window: bool,
    over_video: OverVideo,
}

/// A player inside a window: what it plays, and how.
///
/// A [`BlockView`](super::BlockView) draws it.
pub struct Block {
    /// What the API knows it by, from window to window.
    id: Id,
    /// What it's called, besides its id, if it's been named.
    label: Option<String>,
    /// The player here, and the device it plays on instead while it casts.
    playback: Playback,
    /// What showed of the sound file it played before, held so that sound
    /// files go from one to the next with no "Opening…" or missing cover
    /// between them: its tags and title, till this file's are known
    /// (`Player::is_known`)…
    held_sound: Option<(Arc<MediaInfo>, SharedString)>,
    /// …and its cover, till this file's is (`Player::cover_known`).
    held_cover: Option<Arc<RenderImage>>,
    /// What another Plays casting here says of what it plays, where its
    /// tags say nothing (`tags`).
    sent_tags: Tags,
    /// How loud a track is, as another Plays casting here says, till the file
    /// is open and the player can be told (`follow_loudness`).
    sent_loudness: Option<Measured>,
    /// What another Plays last cast here.
    received: Option<Received>,
    title: SharedString,
    /// Its title without its extension, where it has one.
    stem: Option<SharedString>,
    /// What plays before and after this file: its playlist, else its
    /// folder's files; and whether it goes on to the next at its end.
    around: Around,
    /// Where the seek bar is dragged to, until it plays from there.
    scrub: Option<f64>,
    /// The panels it shows over its video, and the note on what a shortcut
    /// did.
    overlays: Overlays,
    /// The subtitles that show for a while after the user went back.
    recap: recap::Recap,
    /// Its subtitles being fitted to its sound, stopped as it's let go.
    pub(super) syncing: Option<sync::Syncing>,
    /// The sounds whose loudness is measured, stopped as they're let go of.
    measuring: Vec<loudness::Measuring>,
    /// The opening ([`openings`](Self::openings)) whose file has its details
    /// for Finder, or gets them now (`follow_get_info`).
    #[cfg(target_os = "macos")]
    details_stored: Option<u64>,
    /// The clip being saved, whatever it plays meanwhile, stopped as it's
    /// let go.
    clip: Option<clip::Saving>,
    /// The tracks picked in its file, since it opened or before, as
    /// `progress` keeps them for it.
    picked: Picked,
    /// The files added to what it plays, since it opened or before, as
    /// `progress` keeps them for it.
    added: Vec<Added>,
    /// The languages picked in the files it played before this one, for
    /// those it plays in their place.
    carried: Carried,
    /// Its equalizer, where that isn't the one in Settings, from one file to
    /// the next.
    equalizer: BlockEqualizer,
    /// How the picture is turned, reshaped and cropped.
    adjustments: Adjustments,
    /// How far it zooms into the picture, and where, till another file opens.
    zoom: Zoom,
    /// Where it looks in 360° and 180° video, till another file opens.
    facing: Facing,
    /// Where its view last drew it in the window.
    drawn_in: Rc<Cell<Bounds<Pixels>>>,
    /// The part of the frame the shot on screen fills, where it cuts its
    /// bars (`BARS_CUT`), as last drawn.
    cut_to: Option<hdr::ActiveArea>,
    /// How HDR is tone mapped, from one file to the next, shared with the
    /// players that convert its pictures.
    tone: SharedTone,
    /// How its frames are deinterlaced, deblocked and debanded as they're decoded,
    /// from one file to the next, shared with its players' decoder
    /// threads.
    filters: SharedFilters,
    /// How the picture fits it, whole or filling it, from one file to the
    /// next.
    fit: VideoFit,
    /// How the picture is scaled up, from one file to the next.
    upscaling: Upscaling,
    /// The console, while it shows: what keeps it up to date.
    console: Option<Task<()>>,
    /// Copies a screenshot to the clipboard. A new one stops the one before.
    copying: Option<Task<()>>,
    /// The console's window of its own, while it's open.
    console_window: Side<ConsoleWindowView>,
    /// Its equalizer's window, while it's open.
    equalizer_window: Side<EqualizerWindowView>,
    /// Its playlist's window, while it's open.
    playlist_window: Side<PlaylistWindowView>,
    /// Picture in Picture, as the view drawing it says.
    picture_in_picture: PictureInPicture,
    /// Where its sound goes: an output of its own, or its window's.
    routing: Routing,
    /// Whether its file can end Plays, as far as that is known.
    trust: Trust,
    /// Its change record, as last told (`tell_changes`).
    told: Told,
    /// What a test makes of it: nothing outside tests.
    pub(crate) hooks: Hooked,
}

impl EventEmitter<BlockEvent> for Block {}

/// What the API knows a block by.
impl Block {
    /// Returns the id of the block in the API. The id stays the same if the
    /// block moves to another window.
    pub fn id(&self) -> Id {
        self.id
    }

    /// Returns how many files were opened in this block after the first one.
    ///
    /// The number is different for each file, so it identifies the current
    /// one.
    pub fn openings(&self) -> u64 {
        self.playback.openings()
    }

    /// Run `command` on this block, given `args` (null for none), once the
    /// event is handled: what its controls do.
    pub(super) fn send(&self, command: &str, args: serde_json::Value, cx: &mut App) {
        send(self.id, command, args, cx);
    }

    /// Run on this block what `run` runs on the block in front, as a menu
    /// item does.
    pub(super) fn send_run(&self, Run(invocation): Run, cx: &mut App) {
        self.send(&invocation.command, invocation.args, cx);
    }

    /// Returns the label of the block, or `None` if the block has no label.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// Sets the label of the block, or removes it if `label` is `None`.
    ///
    /// The header shows the label in place of the file name.
    pub fn set_label(&mut self, label: Option<String>, cx: &mut Context<Self>) {
        self.label = label;
        cx.notify();
    }

    /// Returns the title for the header: the label, or the file name if there
    /// is no label.
    pub fn header_title(&self) -> SharedString {
        self.label
            .clone()
            .map_or_else(|| self.title.clone(), SharedString::from)
    }

    /// Returns the file name without its extension, for a header with little
    /// room.
    ///
    /// Returns `None` if the block has a label, or if the file name has no
    /// extension.
    pub fn header_stem(&self) -> Option<SharedString> {
        self.stem.clone().filter(|_| self.label.is_none())
    }

    /// Returns the current place in the file, for the cues that watch this
    /// block.
    ///
    /// A cue is a point in the file that a client waits for. Returns `None`
    /// until the file is open.
    pub fn moment(&self) -> Option<cues::Moment> {
        let player = self.playback.local();
        if !player.is_known() {
            return None;
        }
        let (seeks, _) = self.playback.seeks();
        Some(cues::Moment {
            time: self.position(),
            moves: [self.playback.openings(), seeks, player.serial()],
            duration: self.duration(),
            frame_rate: player.info().and_then(|info| info.frame_rate),
        })
    }

    /// Tell the cues set on it those it has reached, as it ticked.
    fn watch_cues(&self, cx: &mut App) {
        if cues::watched(self.id, cx)
            && let Some(now) = self.moment()
        {
            cues::see(self.id, now, cx);
        }
    }
}

/// Run `command` on the block `id`, given `args` (null for none), once the
/// event is handled.
pub(super) fn send(id: Id, command: &str, args: serde_json::Value, cx: &mut App) {
    let invocation = Invocation::new(command)
        .with_args(args)
        .on_block(id.to_string());
    api::dispatch(invocation, cx);
}

/// What a block playing `source` is called: its name, and without its
/// extension where it has one.
fn names(source: &Source) -> (SharedString, Option<SharedString>) {
    (
        source.name().into(),
        source.name_without_extension().map(SharedString::from),
    )
}

/// How long before the end of a sound file the next file opens, in seconds.
///
/// This gives the next file, or a stream, time to get ready. Its sound then
/// follows with no gap.
pub const AHEAD: f64 = 10.;

/// How long before the end of a cast file the next file opens, in seconds.
///
/// This gives Plays time to serve the next file, and the device time to fetch
/// some of it.
pub const CAST_AHEAD: f64 = 30.;

/// How a file opens in place of another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Opening {
    Playing,
    Paused,
    /// The device it casts to plays it already, as it went on to it by
    /// itself.
    There,
}

/// How `source` was set to play when it played last, if Settings say to resume
/// it, in a playlist or not (`in_playlist`).
fn kept_of(source: &Source, in_playlist: bool, cx: &App) -> Kept {
    match source {
        Source::File(path) => progress::kept(path, in_playlist, cx),
        Source::Url(_) => Kept::default(),
    }
}

/// The tracks to play as a file opens: those picked in it before, with the
/// files added to it, as was `kept` of it, else in the languages Settings
/// prefer.
fn wanted(kept: Kept, cx: &App) -> Wanted {
    let languages = &cx.global::<Settings>().languages;
    Wanted {
        picked: kept.picked,
        audio_languages: languages.audio.clone(),
        subtitle_languages: languages.subtitles.clone(),
        carried_subtitles: None,
        added: kept.added,
        measured: kept.measured,
    }
}

impl Block {
    /// Creates a block that opens `source`.
    ///
    /// If `autoplay` is `true`, playback starts when the file is open. After
    /// the file, the block plays the rest of `playlist`, whose first entry
    /// must be `source`. If `playlist` has fewer than two entries, the block
    /// has no playlist. The sound goes into `mixer`, if there is one.
    pub fn new(
        source: Source,
        playlist: Vec<Source>,
        autoplay: bool,
        mixer: Option<Arc<Mixer>>,
        cx: &App,
    ) -> Self {
        let around = Around::new(playlist);
        Self::with(source, around, autoplay, Trust::New, None, mixer, cx)
    }

    /// Creates a block and opens `source` in it, which another Plays casts
    /// here. The `certificates` are those of its servers.
    pub fn receiving(
        source: Source,
        certificates: Certificates,
        autoplay: bool,
        mixer: Option<Arc<Mixer>>,
        cx: &App,
    ) -> Self {
        let received = Received {
            source: source.clone(),
            certificates,
        };
        let (around, trust) = (Around::new(Vec::new()), Trust::New);
        Self::with(source, around, autoplay, trust, Some(received), mixer, cx)
    }

    /// A block of `source`, which plays `around` it, opened unless it's
    /// `Trust::Held`.
    fn with(
        source: Source,
        around: Around,
        autoplay: bool,
        trust: Trust,
        received: Option<Received>,
        mixer: Option<Arc<Mixer>>,
        cx: &App,
    ) -> Self {
        let (title, stem) = names(&source);
        let settings = cx.global::<Settings>();
        let kept = kept_of(&source, around.has_playlist(), cx);
        let (effects, equalizer) = (effects::opened_with(&kept, cx), kept.equalizer);
        let colors = kept.picture.colors;
        let wanted = wanted(kept, cx);
        let (picked, added) = (wanted.picked, wanted.added.clone());
        // As Settings start blocks; B and Shift+B change it from there.
        let tone = SharedTone::with_gamma(Resources::of(cx).gamma.clone());
        tone.set(settings.tone_mapping);
        tone.set_colors(colors);
        let filters = SharedFilters::default();
        filters.set(settings.filters());
        let options = PlayerOptions {
            autoplay,
            looping: settings.loop_by_default,
            volume: settings.default_volume(),
            effects,
            max_short_side: settings.max_resolution.short_side(),
            hardware_decoding: settings.hardware_decoding,
            live_recording: settings.live_recording(),
            wanted,
            tone: tone.clone(),
            filters: filters.clone(),
            prefetch: true,
            previews: settings.seek_preview,
            time: Time::of(cx.background_executor()),
            nudge: Nudge::of(cx),
            certificates: (received.as_ref())
                .map(|received| received.certificates.clone())
                .unwrap_or_default(),
            resources: Resources::of(cx).media.clone(),
        };
        let mut playback = match trust {
            Trust::Held => Playback::refuse(source, mixer, options, HELD.to_owned()),
            _ => Playback::open(source, mixer, options),
        };
        playback.set_max_volume(settings.max_volume());
        Self {
            id: Id::next(),
            label: None,
            playback,
            held_sound: None,
            held_cover: None,
            sent_tags: Tags::default(),
            sent_loudness: None,
            received,
            title,
            stem,
            around,
            scrub: None,
            overlays: Overlays::new(settings.over_video),
            recap: recap::Recap::default(),
            syncing: None,
            measuring: Vec::new(),
            #[cfg(target_os = "macos")]
            details_stored: None,
            clip: None,
            picked,
            added,
            carried: Carried::default(),
            equalizer,
            adjustments: Adjustments::default(),
            zoom: Zoom::default(),
            facing: Facing::default(),
            drawn_in: Rc::default(),
            cut_to: None,
            tone,
            filters,
            fit: settings.video_fit,
            upscaling: settings.upscaling,
            console: None,
            copying: None,
            console_window: Side::new(),
            equalizer_window: Side::new(),
            playlist_window: Side::new(),
            picture_in_picture: PictureInPicture::Closed,
            routing: Routing::new(),
            trust,
            told: Told::default(),
            hooks: Hooked::default(),
        }
    }

    /// Finds the other media files in the folder of this file, in the
    /// background.
    ///
    /// `folders` lists each folder only once for all blocks that open
    /// together.
    pub fn find_neighbors(&mut self, folders: &mut Folders, cx: &mut Context<Self>) {
        let listing = folders.neighbors(self.playback.local().source().clone(), cx);
        let listing = cx.spawn(async move |this, cx| {
            let neighbors = listing.await;
            this.update(cx, |this, cx| {
                this.around.set_neighbors(neighbors);
                cx.notify();
            })
            .ok();
        });
        self.around.list_folder(listing);
    }

    /// What it's called, as its header shows it.
    pub(super) fn title(&self) -> &SharedString {
        &self.title
    }

    /// What showed of the cover of the sound file it played before, held
    /// till this file's is known.
    pub(super) fn held_cover(&self) -> Option<&Arc<RenderImage>> {
        self.held_cover.as_ref()
    }

    /// Returns the place of the file in its playlist as the header shows it,
    /// such as "2 of 5".
    ///
    /// Returns `None` if the block has no playlist.
    pub fn playlist_counter(&self) -> Option<String> {
        self.around.playlist().map(Playlist::counter)
    }

    /// Returns `true` if there is a file before (`-1`) or after (`1`) this
    /// file.
    ///
    /// If the block has a playlist, the method looks there. Otherwise it looks
    /// in the folder of the file, and returns `false` until the folder is
    /// listed.
    pub fn has_beside(&self, direction: i32) -> bool {
        self.around.has_beside(direction)
    }

    /// Plays the media file before (`-1`) or after (`1`) this file.
    ///
    /// The file comes from the playlist if the block has one, and otherwise
    /// from the folder of the current file. If there is no such file, a note
    /// says so.
    pub fn open_neighbor(&mut self, direction: i32, cx: &mut Context<Self>) {
        let side = if direction < 0 { "previous" } else { "next" };
        match self.around.step(direction) {
            Step::InPlaylist(source) => {
                let playing = self.is_playing();
                self.switch_to(source, playing, cx);
            }
            Step::PastPlaylist => self.note(format!("No {side} file in its playlist"), cx),
            Step::InFolder(path) => self.play_instead(path, cx),
            Step::PastFolder => self.note(format!("No {side} file in its folder"), cx),
            Step::Listing => self.note("Still looking through its folder", cx),
        }
    }

    /// The file in its folder numbered one more than this one, where there's
    /// one (`Neighbors::next_episode`).
    pub(super) fn next_episode(&self) -> Option<&Path> {
        self.around.next_episode()
    }

    /// Once this file has played to its end, play on, playing, as
    /// `State::plays_on` says (`skip`): the next file in its playlist, if it has
    /// one, else its next episode in its folder (`Neighbors::next_episode`).
    /// A file in a playlist that can't play while it's set to gives way to
    /// the next, saying so.
    fn play_on(&mut self, cx: &mut Context<Self>) {
        let failed = self.around.has_playlist()
            && self.casting().is_none()
            && self.playback.local().failed_playing();
        if !(self.playback.played_out() || failed) || !self.skip_state(cx).plays_on() {
            return;
        }
        let failed = failed.then(|| self.title.clone());
        if let Some(next) = self.around.play_on() {
            self.switch_to(next, true, cx);
            if let Some(title) = failed {
                self.note(format!("Can't play {title}"), cx);
            }
        }
    }

    /// Returns the media files in the folder of this file, sorted by name.
    ///
    /// Returns `None` until the folder is listed. For a stream, the list is
    /// empty.
    pub fn folder_files(&self) -> Option<&[PathBuf]> {
        self.around.folder_files()
    }

    /// Returns the media information and the title that the block shows.
    ///
    /// After a sound file, these are the values of that file until the next
    /// file is known. The block then has no empty moment between two songs.
    /// Returns `None` if nothing is known.
    pub fn shown_info(&self) -> Option<(Arc<MediaInfo>, &SharedString)> {
        match self.playback.local().info() {
            Some(info) => Some((info, &self.title)),
            None => (self.held_sound.as_ref()).map(|(info, title)| (info.clone(), title)),
        }
    }

    /// Returns the tags to show for `info`, which must come from
    /// [`shown_info`](Self::shown_info).
    ///
    /// If another Plays casts this file here, the tags that it sent replace
    /// the missing ones. They do not apply while `info` still belongs to the
    /// previous file.
    pub fn tags(&self, info: &MediaInfo) -> Tags {
        let own = info.tags.clone();
        if self.playback.local().info().is_none() {
            return own;
        }
        own.or(&self.sent_tags)
    }

    /// Sets the tags to show where the file has none. They apply until another
    /// file opens.
    pub fn set_sent_tags(&mut self, tags: Tags, cx: &mut Context<Self>) {
        self.sent_tags = tags;
        cx.notify();
    }

    /// Shows the picture at `url` as the cover, if the file has no cover of
    /// its own.
    ///
    /// The URL comes from another Plays that casts this file here.
    pub fn show_sent_cover(&mut self, url: String) {
        self.playback.show_sent_cover(url);
    }

    /// Returns the cover art to show for a sound file.
    ///
    /// While the block still looks for the cover of the file, this is the
    /// cover of the previous file, if it had one.
    pub fn cover(&self) -> Option<Arc<RenderImage>> {
        let player = self.playback.local();
        (player.cover()).or_else(|| (!player.cover_known()).then(|| self.held_cover.clone())?)
    }

    /// What it held of the file before that this file's has taken the
    /// place of, or all of it once this file has gone wrong: the cover,
    /// to let go of, as it was drawn.
    pub(super) fn let_go_of_held(&mut self) -> Option<Arc<RenderImage>> {
        let player = self.playback.local();
        if player.is_known() || player.error().is_some() {
            self.held_sound = None;
        }
        if player.cover_known() || player.error().is_some() {
            self.held_cover.take()
        } else {
            None
        }
    }

    /// Take every picture it may have drawn, the cover held from the file
    /// before too, so they can be released.
    pub(super) fn take_pictures(&mut self) -> Vec<Picture> {
        let mut pictures = self.playback.take_pictures();
        pictures.extend(self.held_cover.take().map(Picture::Image));
        pictures
    }

    /// Returns the path of the file, or `None` for a stream.
    pub fn file(&self) -> Option<&Path> {
        match self.playback.local().source() {
            Source::File(path) => Some(path),
            Source::Url(_) => None,
        }
    }

    /// Plays the file at `path` in place of the current file.
    ///
    /// The volume, the mute state and the loop state stay the same. The new
    /// file plays if the current file plays, or if Settings start files
    /// automatically. If the file is in the playlist, the playlist continues
    /// from there. Otherwise the playlist ends.
    pub fn play_instead(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let source = Source::File(path);
        self.around.go_to(&source);
        let playing = self.is_playing();
        self.switch_to(source, playing, cx);
    }

    /// Play `source` instead, at the same volume, muted and looping as this
    /// file is, and playing if `playing` (or files start playing): in the
    /// languages picked in this one, its subtitles hidden if they are, and
    /// with its delays, where it has none of its own. The pictures of the
    /// one it played go to whoever drew them (`BlockEvent::Reopened`).
    pub(super) fn switch_to(&mut self, source: Source, playing: bool, cx: &mut Context<Self>) {
        let opening = match playing || cx.global::<Settings>().autoplay {
            true => Opening::Playing,
            false => Opening::Paused,
        };
        self.reopen_as(source, opening, self.progress(cx), cx);
    }

    /// Opens `source` in place of the current file, paused, and ends the
    /// playlist.
    ///
    /// This is for another Plays that casts here. It says how to play the file
    /// after the file is open (`crate::receiving`). The source is not added to
    /// the recent files.
    pub fn open_in_place(
        &mut self,
        source: Source,
        certificates: Certificates,
        cx: &mut Context<Self>,
    ) {
        self.around.end_playlist();
        self.received = Some(Received {
            source: source.clone(),
            certificates,
        });
        self.reopen_as(source, Opening::Paused, self.progress(cx), cx);
    }

    /// `switch_to`, playing or not as `opening` says, the file it played
    /// left as `progress` says, to resume.
    pub(super) fn reopen_as(
        &mut self,
        source: Source,
        opening: Opening,
        progress: Option<Note>,
        cx: &mut Context<Self>,
    ) {
        if !self.was_received(&source) {
            recents::note_source(&source, cx);
        }
        log::info!("opening {source}");
        let there = opening == Opening::There;
        let autoplay = opening == Opening::Playing;
        progress::note(progress, true, cx);
        // A cast goes on with the new file, which waits here meanwhile.
        let casting = self.casting().cloned();
        let player = self.playback.local();
        let info = player.info();
        let tracks = info
            .as_deref()
            .map_or(&[][..], |info| info.tracks.as_slice());
        self.carried = std::mem::take(&mut self.carried).updated_by(self.picked, tracks);
        let delays = Delays::of(player);
        let effects = self.effects_for(&source, cx);
        self.equalizer = self.equalizer_for(&source, cx);
        let kept = self.kept_of(&source, cx);
        let picture = kept.picture;
        let wanted = wanted(kept, cx);
        // Those picked in it, not those carried, are kept for it.
        self.picked = wanted.picked;
        self.added.clone_from(&wanted.added);
        let wanted = wanted.carrying(&self.carried);
        let autoplays = autoplay && casting.is_none();
        let options = self.options(&source, wanted, effects, autoplays, cx);
        let muted = player.is_muted();
        // What showed as its cover shows on till the new file's is known.
        let (known, failed) = (player.cover_known(), player.error().is_some());
        let shown = match self.playback.take_cover() {
            Some(cover) => Some(cover),
            None if !known => self.held_cover.take(),
            None => None,
        };
        let mut pictures = self.playback.take_pictures();
        pictures.extend(std::mem::replace(&mut self.held_cover, shown).map(Picture::Image));
        // And its tags, a sound file's, till the new file's are known; not
        // where it showed why it couldn't play.
        self.held_sound = match info {
            Some(info) => (!info.has_video && !failed).then(|| (info, self.title.clone())),
            None => self.held_sound.take(),
        };
        (self.title, self.stem) = names(&source);
        self.sent_tags = Tags::default();
        self.sent_loudness = None;
        // The device is left as it is for the new file, which it plays in
        // the same place if it can.
        if casting.is_some() && !there {
            self.playback.pass_on_cast();
        }
        // Before its first frames are decoded.
        self.tone.set_colors(picture.colors);
        self.playback.reopen(source, options, there);
        self.trust = Trust::New;
        self.adjustments = picture;
        self.zoom = Zoom::default();
        self.facing = Facing::default();
        self.resume(cx);
        self.carry_delays(delays);
        self.find_neighbors(&mut Folders::default(), cx);
        self.playback.set_muted(muted);
        self.scrub = None;
        self.recap = recap::Recap::default();
        self.syncing = None;
        self.overlays.opened();
        self.around.reset_stay();
        if there {
            // Changed since the device was given it, if they were.
            if self.playback.local().is_known() {
                self.send_cast_changes(cx);
            }
        } else if let Some(device) = casting {
            self.cast_once_known(device, autoplay, cx);
        }
        cx.emit(BlockEvent::Reopened(pictures));
        cx.notify();
    }

    /// How `source` opens in place of this one: with `wanted`'s tracks and
    /// `effects`, playing from the moment it opens if `autoplay`, as loud and
    /// looping as this one, as Settings say.
    fn options(
        &self,
        source: &Source,
        wanted: Wanted,
        effects: Effects,
        autoplay: bool,
        cx: &App,
    ) -> PlayerOptions {
        let settings = cx.global::<Settings>();
        let player = self.playback.local();
        PlayerOptions {
            autoplay,
            looping: self.is_looping(),
            volume: player.volume(),
            effects,
            max_short_side: settings.max_resolution.short_side(),
            hardware_decoding: settings.hardware_decoding,
            live_recording: settings.live_recording(),
            wanted,
            tone: self.tone.clone(),
            filters: self.filters.clone(),
            prefetch: true,
            previews: settings.seek_preview,
            time: Time::of(cx.background_executor()),
            nudge: Nudge::of(cx),
            certificates: self.certificates_of(source),
            resources: Resources::of(cx).media.clone(),
        }
    }

    /// The file whose sound this one's runs straight into, as Settings say
    /// (`gapless`): the one it plays on to, over its last `AHEAD` seconds.
    /// Only sound runs into sound: not while it's a video, casts, loops or
    /// stays on this file, nor into a file that resumes partway.
    fn runs_on_to(&self, cx: &App) -> Option<Source> {
        let player = self.playback.local();
        let sound = player.info().is_some_and(|info| !info.has_video);
        if !cx.global::<Settings>().gapless
            || !sound
            || self.casting().is_some()
            || self.is_looping()
            || !self.skip_state(cx).plays_on()
            || self.duration()? - self.position() > AHEAD
        {
            return None;
        }
        self.next_from_its_start(cx)
    }

    /// The file its device can go on to by itself, given it ahead: the one
    /// this one plays on to, over its last `CAST_AHEAD` seconds. Not while
    /// it loops or stays on this file, nor one that resumes partway, nor
    /// with the picture here, which follows the device.
    fn casts_on_to(&self, cx: &App) -> Option<Source> {
        let cast = self.playback.cast.as_ref()?;
        if !cast.link.takes_next()
            || cast.picture_here
            || self.is_looping()
            || !self.skip_state(cx).plays_on()
            || self.duration()? - self.position() > CAST_AHEAD
        {
            return None;
        }
        self.next_from_its_start(cx)
    }

    /// The file it plays on to, unless that resumes partway.
    fn next_from_its_start(&self, cx: &App) -> Option<Source> {
        let next = self.around.next()?;
        let in_playlist = self.around.has_playlist();
        let resumes = matches!(&next, Source::File(path)
            if progress::recall(path, in_playlist, cx).is_some());
        (!resumes).then_some(next)
    }

    /// Open the file this one's sound runs straight into ahead, waiting,
    /// as it would open in its place, and run into it once it's ready; or,
    /// while it casts, the one its device can go on to, and give it that;
    /// or let go of one opened that it doesn't go on to now.
    fn open_next(&mut self, cx: &App) {
        let casting = self.playback.cast.is_some();
        let next = match casting {
            true => self.casts_on_to(cx),
            false => self.runs_on_to(cx),
        };
        let Some(next) = next else {
            self.playback.let_go_of_next();
            return;
        };
        if !self.playback.has_opened_next(&next) {
            let info = self.playback.local().info();
            let tracks = info
                .as_deref()
                .map_or(&[][..], |info| info.tracks.as_slice());
            let carried = self.carried.clone().updated_by(self.picked, tracks);
            let wanted = wanted(self.kept_of(&next, cx), cx).carrying(&carried);
            let effects = self.effects_for(&next, cx);
            let options = self.options(&next, wanted, effects, false, cx);
            self.playback.open_next(&next, options);
            if casting {
                let before = Delays::of(self.playback.local());
                let own = Delays::kept(&self.kept_of(&next, cx));
                self.playback.delay_next(own.or(before));
            }
        }
        if casting {
            self.give_next(cx);
        } else {
            self.playback.run_on();
        }
    }

    /// How `source` was set to play, for the block to play it so.
    pub(super) fn kept_of(&self, source: &Source, cx: &App) -> Kept {
        kept_of(source, self.around.has_playlist(), cx)
    }

    /// Hear and show its file with `delays`, the one's it played before,
    /// where this one has none of its own.
    fn carry_delays(&mut self, before: Delays) {
        let own = Delays::of(self.playback.local());
        let delays = own.or(before);
        if delays == own {
            return;
        }
        self.playback.set_audio_delay(Seconds(delays.audio));
        self.playback.set_subtitle_delay(Seconds(delays.subtitles));
        self.playback.set_subtitle_speed(delays.subtitle_speed);
    }

    /// Returns how to show the video, or `None` until the size of the video is
    /// known.
    ///
    /// The result applies the orientation of the file first, and then the
    /// adjustments of this block. If the crop cuts black bars, it uses the
    /// bars of the shot on screen.
    pub fn framing(&self) -> Option<Framing> {
        self.framing_for(self.playback.local().info().as_deref())
    }

    pub(super) fn framing_for(&self, info: Option<&MediaInfo>) -> Option<Framing> {
        let info = info?;
        let frame = self.playback.local().frame();
        let size = info
            .video_size
            .or_else(|| frame.as_ref().map(Picture::size))?;
        let ycbcr = info.video_details.as_ref().and_then(|video| video.ycbcr);
        let bars = frame.as_ref().and_then(Picture::active_area);
        let framing = Framing::new(size, info.orientation, &self.adjustments)?.with_sphere(
            &info.immersive,
            info.orientation,
            &self.adjustments,
        );
        Some(framing.with_ycbcr(ycbcr).with_bars(bars))
    }

    /// Where it cuts the bars of the shot on screen (`BARS_CUT`), have it
    /// drawn again when the shot's picture fills another part of the
    /// frame: its frames are drawn without it.
    fn follow_bars(&mut self, cx: &mut Context<Self>) {
        if self.adjustments.crop != Some(BARS_CUT) {
            return;
        }
        let bars = self
            .playback
            .local()
            .frame()
            .and_then(|frame| frame.active_area());
        if bars != self.cut_to {
            self.cut_to = bars;
            cx.notify();
        }
    }

    /// Applies a change of the picture settings, such as the gamma.
    ///
    /// Most pictures get the new settings when they are drawn or converted.
    /// Only a paused video that shows a converted image must decode its frame
    /// again. A device that plays the picture gets the change too.
    pub fn picture_settings_changed(&mut self, cx: &App) {
        self.playback.refresh_picture();
        self.send_cast_changes(cx);
    }

    /// Take in what its player's threads found out: whether that was
    /// anything. It ticks then, to tell whoever goes by it.
    pub(crate) fn hear(&mut self, cx: &mut App) -> bool {
        let heard = self.playback.hear();
        self.playback.share_frames(cx);
        heard
    }

    /// Move playback along, as its window draws a frame: frame queues, end
    /// of file, looping; tell the cues set on it where it is, whoever draws
    /// it what changed (`tell_changes`), and those listening for it where
    /// it is (`events::moved`). What it hands
    /// back, the view drawing it takes: the picture it retired, and whether
    /// anything moves.
    pub(super) fn tick(&mut self, cx: &mut Context<Self>) -> Tick {
        self.hooks.ticking();
        self.open_held(cx);
        let tick = self.playback.tick();
        self.playback.share_frames(cx);
        self.follow_recap(cx);
        self.follow_bars(cx);
        self.watch_cues(cx);
        self.tell_changes(cx);
        self.follow_loudness(cx);
        #[cfg(target_os = "macos")]
        self.follow_get_info(cx);
        if events::positions_wanted(cx) {
            events::moved(self.id, self.position(), cx);
        }
        tick
    }

    /// Tell whoever draws it (`BlockEvent::Changed`) if its change record
    /// (`Told`) changed since it last told: what the menus show of it or
    /// events tell of it, but where it is. Whatever changed it, a command
    /// or the file itself as it opens, reaches a chapter or ends, it is
    /// told once, at the tick after.
    fn tell_changes(&mut self, cx: &mut Context<Self>) {
        let info = self.playback.local().info();
        let shown = self.shown(info.as_deref());
        let told = &self.told;
        let same_info = match (&told.info, &info) {
            (Some(told), Some(now)) => Arc::ptr_eq(told, now),
            (told, now) => told.is_none() && now.is_none(),
        };
        let same_casting = told.casting.as_ref() == self.casting();
        let same_playlist = told.playlist.as_ref() == self.around.playlist();
        if same_info && same_casting && same_playlist && told.shown == shown {
            return;
        }
        let playlist = match same_playlist {
            true => self.told.playlist.take(),
            false => self.around.playlist().cloned(),
        };
        self.told = Told {
            info,
            casting: self.casting().cloned(),
            playlist,
            shown,
        };
        cx.emit(BlockEvent::Changed);
    }

    /// The rest of its change record (`Told`), as it is now.
    fn shown(&self, info: Option<&MediaInfo>) -> Shown {
        let player = self.playback.local();
        Shown {
            chapter: info.and_then(|info| chapters::at(&info.chapters, self.position())),
            label: self.label.clone(),
            title: self.title.clone(),
            opening: self.playback.openings(),
            known: player.is_known(),
            cover_known: player.cover_known(),
            failed: player.error(),
            playing: self.has_started(),
            ended: self.has_ended(),
            seeks: self.playback.seeks(),
            jumps: self.scrub.is_none().then(|| self.playback.jumps()),
            beside: [-1, 1].map(|direction| self.around.has_beside(direction)),
            duration: self.duration(),
            volume: player.volume(),
            muted: player.is_muted(),
            speed: player.speed(),
            picture_in_picture: self.in_picture_in_picture(),
            looping: self.is_looping(),
            ab_loop: self.ab_loop(),
            deinterlace: self.deinterlaces(),
            effects: player.effects(),
            console: self.shows_console(),
            console_window: self.shows_console_window(),
            equalizer_window: self.shows_equalizer_window(),
            playlist_window: self.shows_playlist_window(),
            over_video: self.overlays.panels(),
        }
    }

    /// Advances playback while the window does not draw, for example when it
    /// is minimized.
    ///
    /// This handles the frame queues, the end of the file and looping. It also
    /// starts the next file after the end. Returns the picture that the player
    /// no longer shows, if there is one. The view must release it.
    pub fn background_tick(&mut self, cx: &mut Context<Self>) -> Option<Picture> {
        let was_playing = self.playback.local().is_playing();
        let tick = self.tick(cx);
        if tick.retired.is_some() || was_playing != self.playback.local().is_playing() {
            cx.notify();
        }
        self.follow_on(cx);
        self.open_next(cx);
        self.play_on(cx);
        tick.retired
    }

    /// Returns what is needed to resume the file later.
    ///
    /// This is the position, the length of the file, the selected tracks, the
    /// picture adjustments, the delays, the sound effects and the added files.
    /// Returns `None` for
    /// a stream, or if the length of the file is not known.
    pub fn progress(&self, cx: &App) -> Option<Note> {
        let player = self.playback.local();
        let Source::File(path) = player.source() else {
            return None;
        };
        Some(Note {
            file: path.clone(),
            position: self.position(),
            duration: self.duration()?,
            kept: Kept {
                picked: self.picked,
                picture: self.adjustments,
                audio_delay: player.audio_delay(),
                subtitle_delay: player.subtitle_delay(),
                subtitle_speed: player.subtitle_speed(),
                effects: effects::to_keep(player.effects(), cx),
                equalizer: self.equalizer,
                measured: player.measured(),
                added: self.added.clone(),
            },
        })
    }

    /// Continues the file from the position where it was left, with the same
    /// picture adjustments and delays.
    ///
    /// This depends on Settings, which have separate options for files in a
    /// playlist. The file must have played within the last
    /// `progress::KEEP_DAYS` days. The tracks and the sound effects are not part
    /// of this, because they are set when the file opens.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        let Source::File(path) = self.playback.local().source() else {
            return;
        };
        let in_playlist = self.around.has_playlist();
        let (kept, position) = (
            progress::kept(path, in_playlist, cx),
            progress::recall(path, in_playlist, cx),
        );
        self.set_adjustments(kept.picture);
        self.playback.set_audio_delay(Seconds(kept.audio_delay));
        self.playback
            .set_subtitle_delay(Seconds(kept.subtitle_delay));
        self.playback.set_subtitle_speed(kept.subtitle_speed);
        let Some(position) = position else {
            return;
        };
        self.playback.seek(Seconds(position));
        self.note_change(format!("Resumed at {}", Seconds(position)), cx);
    }

    /// Sets where the sound of the block goes.
    ///
    /// If `own` is an output, the block plays through that output. If it is
    /// `None`, the block plays into `mixer`, which belongs to its window. The
    /// block releases the output of its own that it used before. `screen` is
    /// the audio device of the screen that the window follows, if there is
    /// one.
    pub fn play_into(
        &mut self,
        mixer: Option<Arc<Mixer>>,
        own: Option<OutputLease>,
        screen: Option<AudioDevice>,
    ) {
        let mixer = self.routing.route(mixer, own, screen);
        self.playback.set_mixer(mixer);
    }

    /// Returns the output that was selected for this block only.
    ///
    /// Returns `None` if the block plays through the output of its window.
    pub fn sound_device(&self) -> Option<&AudioDevice> {
        self.routing.own()
    }

    /// The speakers of the screen its window follows, if they're known.
    pub(super) fn screen_sound(&self) -> Option<&AudioDevice> {
        self.routing.screen()
    }

    /// Releases the output that was selected for this block. Call it when the
    /// block closes.
    pub fn let_go_of_sound(&mut self) {
        self.routing.let_go_of_own();
    }

    /// Returns the panels that the block shows over its video.
    pub fn over_video(&self) -> OverVideo {
        self.overlays.panels()
    }

    /// Sets the panels that the block shows over its video.
    pub fn set_over_video(&mut self, shown: OverVideo, cx: &mut Context<Self>) {
        self.overlays.show_panels(shown);
        cx.notify();
    }

    /// Returns `true` if the Picture in Picture window shows the block.
    pub fn in_picture_in_picture(&self) -> bool {
        self.picture_in_picture == PictureInPicture::Open
    }

    /// Where Picture in Picture is, as the view drawing it says.
    pub(super) fn set_picture_in_picture(&mut self, now: PictureInPicture, cx: &mut Context<Self>) {
        if self.picture_in_picture != now {
            self.picture_in_picture = now;
            cx.notify();
        }
    }

    /// Opens or closes Picture in Picture.
    ///
    /// `turn` gets `true` if Picture in Picture is open or about to open, and
    /// returns the new state. The view of the block does the work when it gets
    /// [`BlockEvent::PictureInPicture`]. A note says so if the picture plays
    /// on another device, or if there is no picture.
    pub fn turn_picture_in_picture(
        &mut self,
        turn: impl FnOnce(bool) -> bool,
        cx: &mut Context<Self>,
    ) {
        let open = self.picture_in_picture != PictureInPicture::Closed;
        if turn(open) == open {
            return;
        }
        if open {
            cx.emit(BlockEvent::PictureInPicture(false));
            return;
        }
        if self.casts_picture() {
            self.note("The picture plays on the device it casts to", cx);
            return;
        }
        if self.playback.local().frame().is_none() {
            self.note("No picture for Picture in Picture", cx);
            return;
        }
        self.picture_in_picture = PictureInPicture::Opening;
        cx.emit(BlockEvent::PictureInPicture(true));
    }

    /// Drawing it panicked: it's failed, as a file that can't be decoded
    /// has, saying `why`.
    pub(super) fn fail(&mut self, why: String) {
        self.playback.fail(why);
    }
}

/// The hooks a block calls: none, but in a test.
#[cfg(not(test))]
type Hooked = Unhooked;
#[cfg(test)]
use hooks::Hooked;

impl Hooks for Unhooked {}

/// What a block tells a test.
trait Hooks {
    /// It is to tick.
    fn ticking(&self) {}
}

#[cfg(test)]
#[path = "tests/block_hooks.rs"]
pub(crate) mod hooks;

#[cfg(test)]
#[path = "tests/block.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/block_samples.rs"]
mod samples;
