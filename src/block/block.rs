//! A block: what it plays and how. Its file or stream, here or on the
//! device it casts to (`Playback`), its playlist and folder, the tracks
//! picked, its picture's adjustments, its delays, Skip, its notes and what
//! the API reads of it. Nothing here draws: a `BlockView` draws a block,
//! and what its controls do, they run as commands on it. Its fields are
//! private to this file and its parts, each a file declared here; what
//! draws it reads them through methods.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Context, EventEmitter, RenderImage, SharedString, Task};

use self::playback::Playback;
use self::sync::Delays;
use super::around::{Around, Folders, Step};
use super::console_window_view::ConsoleWindowView;
use super::overlays::Overlays;
use super::playlist::Playlist;
use super::playlist_window_view::PlaylistWindowView;
use super::routing::Routing;
use super::side::Side;
use crate::api::events::{self, cues};
use crate::api::{self, Invocation, Run};
use crate::audio::OutputLease;
use crate::cast::Device;
use crate::hooks::Unhooked;
use crate::id::Id;
use crate::progress::{self, Kept, Note};
use crate::recents;
use crate::settings::{AudioDevice, OverVideo, Settings, Upscaling, VideoFit};
use crate::tags::Tags;
use crate::time::Seconds;
use media::added::Added;
use media::chapters;
use media::clock::Time;
use media::decoder::MediaInfo;
use media::filtering::SharedFilters;
use media::framing::{Adjustments, BARS_CUT, Framing};
use media::nudge::Nudge;
use media::picking::{Carried, Picked, Wanted};
use media::picture::SharedTone;
use media::player::Tick;
use media::{Mixer, Picture, PlayerOptions, Source};

// The model's own files, which alone reach its fields besides this one:
// what draws it goes through its methods.
#[path = "adding.rs"]
pub(super) mod adding;
#[path = "adjust.rs"]
pub(super) mod adjust;
#[path = "cast.rs"]
pub(super) mod cast;
#[path = "commands.rs"]
pub(super) mod commands;
#[path = "console.rs"]
pub(super) mod console;
#[path = "console_window.rs"]
pub(super) mod console_window;
#[path = "failed.rs"]
pub(super) mod failed;
#[path = "inspect.rs"]
pub(super) mod inspect;
#[path = "osd.rs"]
pub(super) mod osd;
#[path = "playback.rs"]
pub(super) mod playback;
#[path = "playlist_editing.rs"]
pub(super) mod playlist_editing;
#[path = "playlist_window.rs"]
pub(super) mod playlist_window;
#[path = "received.rs"]
pub(super) mod received;
#[path = "screenshot.rs"]
pub mod screenshot;
#[path = "skip.rs"]
pub(super) mod skip;
#[path = "speed.rs"]
pub(super) mod speed;
#[path = "sync.rs"]
pub(super) mod sync;

/// What a block tells whoever draws it.
pub enum BlockEvent {
    /// It opened another file in place of the one it played, whose
    /// pictures, which may have been drawn, are these: to release as
    /// drawn ones are.
    Reopened(Vec<Picture>),
    /// Open Picture in Picture (`true`), or close it.
    PictureInPicture(bool),
    /// It was told where to play (`cast_to`): its cast menu has done.
    CastTo,
    /// What the menus show of it, or events tell of it, changed
    /// (`Block::tell_changes`).
    Changed,
}

/// Where Picture in Picture is, as the view drawing the block says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PictureInPicture {
    #[default]
    Closed,
    /// Asked for, not yet showing.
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
    duration: Option<f64>,
    volume: f32,
    muted: bool,
    speed: f64,
    picture_in_picture: bool,
    looping: bool,
    deinterlace: bool,
    console: bool,
    console_window: bool,
    playlist_window: bool,
    over_video: OverVideo,
}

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
    /// What another Plays last cast here (`set_received`).
    received: Option<Source>,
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
    /// The subtitles hidden with a shortcut, to show again.
    hidden_subtitles: Option<usize>,
    /// Its subtitles being fitted to its sound, stopped as it's let go.
    pub(super) syncing: Option<sync::Syncing>,
    /// The tracks picked in its file, since it opened or before, as
    /// `progress` keeps them for it.
    picked: Picked,
    /// The files added to what it plays, since it opened or before, as
    /// `progress` keeps them for it.
    added: Vec<Added>,
    /// The languages picked in the files it played before this one, for
    /// those it plays in their place.
    carried: Carried,
    /// How the picture is turned, reshaped and cropped.
    adjustments: Adjustments,
    /// The part of the frame the shot on screen fills, where it cuts its
    /// bars (`BARS_CUT`), as last drawn.
    cut_to: Option<hdr::ActiveArea>,
    /// How HDR is tone mapped, from one file to the next, shared with the
    /// players that convert its pictures.
    tone: SharedTone,
    /// How its frames are deinterlaced and deblocked as they're decoded,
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
    /// The console's window of its own, while it's open.
    console_window: Side<ConsoleWindowView>,
    /// Its playlist's window, while it's open.
    playlist_window: Side<PlaylistWindowView>,
    /// Picture in Picture, as the view drawing it says.
    picture_in_picture: PictureInPicture,
    /// Where its sound goes: an output of its own, or its window's.
    routing: Routing,
    /// Its change record, as last told (`tell_changes`).
    told: Told,
    /// What a test makes of it: nothing outside tests.
    pub(crate) hooks: Hooked,
}

impl EventEmitter<BlockEvent> for Block {}

/// What the API knows a block by.
impl Block {
    pub fn id(&self) -> Id {
        self.id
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

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// Label the block, or take its label away: its header shows the label
    /// in place of the file's name.
    pub fn set_label(&mut self, label: Option<String>, cx: &mut Context<Self>) {
        self.label = label;
        cx.notify();
    }

    /// What its header calls it: its label, else its file's name.
    pub fn header_title(&self) -> SharedString {
        self.label
            .clone()
            .map_or_else(|| self.title.clone(), SharedString::from)
    }

    /// What its header calls it short of room: its file's name without its
    /// extension; none for a label, which has no extension, or a name
    /// without one.
    pub fn header_stem(&self) -> Option<SharedString> {
        self.stem.clone().filter(|_| self.label.is_none())
    }

    /// Where it is, as the cues set on it watch it: none until its file
    /// has opened.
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

/// How long before a sound file's end the file that plays on after it is
/// opened ahead, for its sound to run straight into: in time for it to be
/// ready, a stream's too.
pub const AHEAD: f64 = 10.;

/// How long before the end of what it casts the file that plays on after it
/// is opened ahead, for the device to be given: in time for that to be
/// served, and for the device to fetch some of it.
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

/// The tracks to play as `source` opens: those picked in it before, with
/// the files added to it, if Settings say to resume it, in a playlist or
/// not (`in_playlist`), else in the languages Settings prefer.
fn wanted(source: &Source, in_playlist: bool, cx: &App) -> Wanted {
    let kept = match source {
        Source::File(path) => progress::kept(path, in_playlist, cx),
        Source::Url(_) => Kept::default(),
    };
    let languages = &cx.global::<Settings>().languages;
    Wanted {
        picked: kept.picked,
        audio_languages: languages.audio.clone(),
        subtitle_languages: languages.subtitles.clone(),
        forced_language: None,
        added: kept.added,
    }
}

impl Block {
    /// A block for `source`, playing from the moment it opens if
    /// `autoplay`, and then the rest of `playlist`, the first of which
    /// `source` is; none for fewer than two.
    pub fn new(
        source: Source,
        playlist: Vec<Source>,
        autoplay: bool,
        mixer: Option<Arc<Mixer>>,
        cx: &App,
    ) -> Self {
        let (title, stem) = names(&source);
        let settings = cx.global::<Settings>();
        let around = Around::new(playlist);
        let wanted = wanted(&source, around.has_playlist(), cx);
        let (picked, added) = (wanted.picked, wanted.added.clone());
        // As Settings start blocks; B and Shift+B change it from there.
        let tone = SharedTone::default();
        tone.set(settings.tone_mapping);
        let filters = SharedFilters::default();
        filters.set(settings.filters());
        let playback = Playback::open(
            source,
            mixer,
            PlayerOptions {
                autoplay,
                looping: settings.loop_by_default,
                volume: settings.default_volume(),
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
            },
        );
        Self {
            id: Id::next(),
            label: None,
            playback,
            held_sound: None,
            held_cover: None,
            sent_tags: Tags::default(),
            received: None,
            title,
            stem,
            around,
            scrub: None,
            overlays: Overlays::new(settings.over_video),
            hidden_subtitles: None,
            syncing: None,
            picked,
            added,
            carried: Carried::default(),
            adjustments: Adjustments::default(),
            cut_to: None,
            tone,
            filters,
            fit: settings.video_fit,
            upscaling: settings.upscaling,
            console: None,
            console_window: Side::new(),
            playlist_window: Side::new(),
            picture_in_picture: PictureInPicture::Closed,
            routing: Routing::new(),
            told: Told::default(),
            hooks: Hooked::default(),
        }
    }

    /// Find the files before and after this one in its folder, listed in
    /// `folders` for all that open with it, in the background.
    pub fn find_neighbors(&mut self, folders: &mut Folders, cx: &mut Context<Self>) {
        let listing = folders.neighbors(self.playback.local().source().clone(), cx);
        let listing = cx.spawn(async move |this, cx| {
            let neighbors = listing.await;
            this.update(cx, |this, cx| {
                this.around.listed(neighbors);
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

    /// Where what it plays is in its playlist, as its header says: "2 of
    /// 5"; none without one.
    pub fn playlist_counter(&self) -> Option<String> {
        self.around.playlist().map(Playlist::counter)
    }

    /// There's a file before (`-1`) or after (`1`) this one: in its
    /// playlist, if it has one, else in its folder, once looked through.
    pub fn has_beside(&self, direction: i32) -> bool {
        self.around.has_beside(direction)
    }

    /// Play the media file before (`-1`) or after (`1`) this one instead:
    /// in its playlist, if it has one, else in its folder (`play_instead`).
    /// Without one, say so, as only a shortcut gets here then.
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
        self.around.next_episode(self.file()?)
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
        let file = self.file().map(Path::to_owned);
        if let Some(next) = self.around.play_on(file.as_deref()) {
            self.switch_to(next, true, cx);
            if let Some(title) = failed {
                self.note(format!("Couldn't play {title}"), cx);
            }
        }
    }

    /// The media files in its file's folder, by name, once it has been
    /// looked through; none for a stream.
    pub fn folder_files(&self) -> Option<&[PathBuf]> {
        self.around.folder_files()
    }

    /// What it shows of its file, and its title: the sound file's before,
    /// held, till this one's are known (`held_sound`).
    pub fn shown_info(&self) -> Option<(Arc<MediaInfo>, &SharedString)> {
        match self.playback.local().info() {
            Some(info) => Some((info, &self.title)),
            None => (self.held_sound.as_ref()).map(|(info, title)| (info.clone(), title)),
        }
    }

    /// What `info`, what it shows of its file (`shown_info`), says in its
    /// tags; and of this file, not the one before, what they don't say as
    /// the Plays casting it here says it.
    pub fn tags(&self, info: &MediaInfo) -> Tags {
        let own = Tags::of(info);
        if self.playback.local().info().is_none() {
            return own;
        }
        own.or(&self.sent_tags)
    }

    /// Show `tags` where its file's say nothing, till it plays another.
    pub fn set_sent_tags(&mut self, tags: Tags, cx: &mut Context<Self>) {
        self.sent_tags = tags;
        cx.notify();
    }

    /// Show the picture at `url`, which another copy of Plays sent with this
    /// file, as its cover, where the file has none.
    pub fn show_sent_cover(&self, url: String) {
        self.playback.local().show_sent_cover(url);
    }

    /// The cover art it shows for sound: its file's, else, while that's
    /// looked for, the one it held from the file before (`held_cover`).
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

    /// Its file's path; none for a stream.
    pub fn file(&self) -> Option<&Path> {
        match self.playback.local().source() {
            Source::File(path) => Some(path),
            Source::Url(_) => None,
        }
    }

    /// Play `path` instead, at the same volume, muted and looping as this
    /// file is, and playing if it is (or files start playing). In its
    /// playlist, it plays on from there; not, it ends the playlist.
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
        self.reopen_as(source, opening, self.progress(), cx);
    }

    /// Play `source` instead, out of any playlist, as `switch_to` does, but
    /// paused as it opens, whatever Settings say: for another Plays casting
    /// here, which says how it plays (`crate::receiving`).
    pub fn open_in_place(&mut self, source: Source, cx: &mut Context<Self>) {
        self.around.end_playlist();
        self.received = Some(source.clone());
        self.reopen_as(source, Opening::Paused, self.progress(), cx);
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
        if self.received.as_ref() != Some(&source) {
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
        self.carried = std::mem::take(&mut self.carried).on(self.picked, tracks);
        let delays = Delays::of(player);
        let wanted = wanted(&source, self.around.has_playlist(), cx);
        // Those picked in it, not those carried, are kept for it.
        self.picked = wanted.picked;
        self.added.clone_from(&wanted.added);
        let wanted = wanted.carrying(&self.carried);
        let options = self.options(wanted, autoplay && casting.is_none(), cx);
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
        // The device is left as it is for the new file, which it plays in
        // the same place if it can.
        if casting.is_some() && !there {
            self.playback.pass_on_cast();
        }
        self.playback.reopen(source, options, there);
        self.adjustments = Adjustments::default();
        self.resume(cx);
        self.carry_delays(delays);
        self.find_neighbors(&mut Folders::default(), cx);
        self.playback.set_muted(muted);
        self.scrub = None;
        self.hidden_subtitles = None;
        self.syncing = None;
        self.overlays.opened();
        self.around.opened();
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

    /// How a file opens in place of this one: with `wanted`'s tracks,
    /// playing from the moment it opens if `autoplay`, as loud and looping
    /// as this one, as Settings say.
    fn options(&self, wanted: Wanted, autoplay: bool, cx: &App) -> PlayerOptions {
        let settings = cx.global::<Settings>();
        let player = self.playback.local();
        PlayerOptions {
            autoplay,
            looping: player.is_looping(),
            volume: player.volume(),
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
            || player.is_looping()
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
            || self.playback.local().is_looping()
            || !self.skip_state(cx).plays_on()
            || self.duration()? - self.position() > CAST_AHEAD
        {
            return None;
        }
        self.next_from_its_start(cx)
    }

    /// The file it plays on to, unless that resumes partway.
    fn next_from_its_start(&self, cx: &App) -> Option<Source> {
        let next = self.around.next(self.file())?;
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
        if !self.playback.opened_next(&next) {
            let info = self.playback.local().info();
            let tracks = info
                .as_deref()
                .map_or(&[][..], |info| info.tracks.as_slice());
            let carried = self.carried.clone().on(self.picked, tracks);
            let wanted = wanted(&next, self.around.has_playlist(), cx).carrying(&carried);
            let options = self.options(wanted, false, cx);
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
        match source {
            Source::File(path) => progress::kept(path, self.around.has_playlist(), cx),
            Source::Url(_) => Kept::default(),
        }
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

    /// How the video shows, once its size is known: turned as the file
    /// says, then as adjusted here, the bars of the shot on screen cut
    /// where it cuts them.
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
        Framing::new(size, info.orientation, &self.adjustments)
            .map(|framing| framing.with_ycbcr(ycbcr).with_bars(bars))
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

    /// How pictures look changed (gamma). Surfaces take it as they are
    /// drawn and new frames as they are converted, so only a paused video
    /// showing a converted image needs its frame decoded again.
    pub fn picture_settings_changed(&mut self, cx: &App) {
        self.playback.refresh_picture();
        self.send_cast_changes(cx);
    }

    /// Move playback along, as its window draws a frame: frame queues, end
    /// of file, looping; tell the cues set on it where it is, whoever draws
    /// it what changed (`tell_changes`), and those listening for it where
    /// it is (`events::moved`). What it hands
    /// back, the view drawing it takes: the picture it retired, and whether
    /// anything moves.
    pub(super) fn tick(&mut self, cx: &mut Context<Self>) -> Tick {
        self.hooks.ticking();
        let tick = self.playback.tick();
        self.follow_bars(cx);
        self.watch_cues(cx);
        self.tell_changes(cx);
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
            duration: self.duration(),
            volume: player.volume(),
            muted: player.is_muted(),
            speed: player.speed(),
            picture_in_picture: self.in_picture_in_picture(),
            looping: self.is_looping(),
            deinterlace: self.deinterlaces(),
            console: self.shows_console(),
            console_window: self.shows_console_window(),
            playlist_window: self.shows_playlist_window(),
            over_video: self.overlays.panels(),
        }
    }

    /// Keeps playback moving (frame queues, end of file, looping) while the
    /// window isn't drawing, for example when it is minimized; and plays
    /// on once it has played to its end (`play_on`). The picture it
    /// retired, for the view drawing it to release (`BlockView::retire`).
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

    /// Where its file is, of how long, once it has opened, and how it's
    /// set to play (the tracks picked in it, its picture's adjustments, its
    /// delays and the files added to it): to resume it there, as it was.
    /// Only files, not streams.
    pub fn progress(&self) -> Option<Note> {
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
                added: self.added.clone(),
            },
        })
    }

    /// Start its file where it was left, as it was set to play, if Settings
    /// say to, in its playlist or not, and it played lately
    /// (`progress::KEEP_DAYS`). Its tracks are picked as it opens
    /// (`wanted`).
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        let Source::File(path) = self.playback.local().source() else {
            return;
        };
        let in_playlist = self.around.has_playlist();
        let (kept, position) = (
            progress::kept(path, in_playlist, cx),
            progress::recall(path, in_playlist, cx),
        );
        self.adjustments = kept.picture;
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

    /// Play through `own`, an output of its own, from now on, or with
    /// `None` into its window's `mixer`, letting go of the output it played
    /// through of its own once it doesn't; `screen`, the speakers its
    /// window follows, if any.
    pub fn play_into(
        &mut self,
        mixer: Option<Arc<Mixer>>,
        own: Option<OutputLease>,
        screen: Option<AudioDevice>,
    ) {
        let mixer = self.routing.route(mixer, own, screen);
        self.playback.set_mixer(mixer);
    }

    /// The output it plays through of its own, if any.
    pub fn sound_device(&self) -> Option<&AudioDevice> {
        self.routing.own()
    }

    /// The speakers of the screen its window follows, if they're known.
    pub(super) fn screen_sound(&self) -> Option<&AudioDevice> {
        self.routing.screen()
    }

    /// Let go of the output it plays through of its own, as it closes.
    pub fn let_go_of_sound(&mut self) {
        self.routing.let_go_of_own();
    }

    /// The panels it shows over its video.
    pub fn over_video(&self) -> OverVideo {
        self.overlays.panels()
    }

    /// Show the panels `shown` has over its video, and hide the others.
    pub fn set_over_video(&mut self, shown: OverVideo, cx: &mut Context<Self>) {
        self.overlays.show_panels(shown);
        cx.notify();
    }

    /// Whether Picture in Picture shows it.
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

    /// Show it in Picture in Picture, or in its block again, as `turn` has
    /// it, given whether it does or is about to: the view drawing it opens
    /// it (`BlockEvent::PictureInPicture`). Where it can't, it says why.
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
