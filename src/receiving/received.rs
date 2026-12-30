//! The media that one sender casts here (`peers::Connection`).
//!
//! Each sender has one window, which has its name and opens in front. Each
//! block of the sender plays in a block of its own in that window, side by
//! side. When a block of the sender casts its next file, that file opens in
//! the same block here. The sender controls playback, and hears what happens.
//!
//! The Stop command closes the block, and also the window if it is then empty.
//! The sender is told that the cast is over in these cases:
//!
//! - The block here is closed.
//! - The block plays another file, or playback fails.
//! - Another connection of the same sender plays its next file in the block.
//!
//! If the sender goes away, the block pauses and its window stays open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ffmpeg_safe::Pinned;
use filters::Filters;
use futures::StreamExt;
use gpui::{App, AppContext, Context, Entity, EntityId, Global, Subscription, WeakEntity};
use peers::{Asked, Command, Connection, Event, Load, Pick, State, Status, Subtitles, Tells};
use subtitles::captions::Kind;

use crate::api::commands::window::opened;
use crate::block::{Block, BlockEvent, Direction, PlayedAs};
use crate::player_window::{Opening, PlayerWindowHandle};
use crate::receiving::Receiving;
use crate::settings::{Debanding, Deblocking, SeveralFiles};
use crate::time::Seconds;
use media::decoder;
use media::fitting::{Speed, speeds};
use media::framing::{ASPECT_RATIOS, Adjustments, CROPS, Ratio};
use media::hdr::ToneCurve;
use media::loudness::Measured;
use media::picture::Tone;
use media::tracks::TrackKind;
use media::{Orientation, Source, Tags};

/// What a command is refused with while nothing plays.
const NOTHING: &str = "nothing plays";

/// The largest subtitle file fetched, in bytes.
const MAX_SUBTITLES: usize = 16 << 20;

/// The media that one connection of a sender casts here.
pub struct ReceivedCast {
    /// The sender's pairing id.
    sender: String,
    /// The sender's name, as it says it.
    name: String,
    tells: Tells,
    /// What it plays, once loaded.
    playing: Option<Playing>,
}

/// Where what each Plays casts here plays.
#[derive(Default)]
struct Placed {
    /// Each sender's window, by its pairing id, with the label it was
    /// given.
    windows: HashMap<String, (PlayerWindowHandle, String)>,
    /// The block each block of a sender casts to, by the sender's pairing
    /// id and the id of that block's casts (`peers::Load::cast`), with what
    /// plays it there.
    blocks: HashMap<(String, String), (WeakEntity<Block>, WeakEntity<ReceivedCast>)>,
}

impl Global for Placed {}

/// The folders of the subtitle files fetched for each block, by its id:
/// each block's deleted as it goes, and all of them as receiving turns off.
#[derive(Default)]
struct Fetched(HashMap<EntityId, Vec<PathBuf>>);

impl Global for Fetched {}

/// What the servers of what each block plays prove themselves with, by its
/// id: taken there while the block is here, as it plays on though its
/// sender went.
#[derive(Default)]
struct Proven(HashMap<EntityId, Vec<Pinned>>);

impl Global for Proven {}

/// The block playing what's cast here.
struct Playing {
    block: WeakEntity<Block>,
    /// What it loaded, to tell another file from it.
    source: Source,
    /// What waits for the file to open.
    waiting: Option<Waiting>,
    /// The tracks the media picked as it opened: what `Pick::Default`
    /// plays.
    defaults: Option<(Option<usize>, Option<usize>)>,
    /// Subtitles asked for that aren't listed yet.
    subtitles: Option<Wanted>,
    /// It was told the block played to the end, and it hasn't played on.
    told_ended: bool,
    _watching: [Subscription; 3],
}

/// What a load asks for once the file opens.
struct Waiting {
    start: f64,
    autoplay: bool,
    video: Pick,
    audio: Pick,
    subtitles: Option<Subtitles>,
}

/// Subtitles to show, as the block lists them.
#[derive(Clone, Debug, PartialEq)]
enum Wanted {
    Stream {
        index: usize,
        forced: bool,
    },
    Captions {
        video: usize,
        kind: Kind,
    },
    /// The file fetched to `path`.
    File {
        path: PathBuf,
        stream: usize,
        forced: bool,
        class: Option<String>,
    },
    /// The file at `url`, fetching.
    Fetching {
        url: String,
    },
}

impl ReceivedCast {
    /// Carries out the commands of `connection` until it ends.
    pub fn start(connection: Connection, cx: &mut App) {
        log::info!(
            "receiving: {} ({}) connected",
            connection.name,
            connection.version
        );
        let Connection {
            sender,
            name,
            mut commands,
            tells,
            ..
        } = connection;
        renamed(&sender, &name, cx);
        let cast = cx.new(|_| Self {
            sender,
            name,
            tells,
            playing: None,
        });
        cx.spawn(async move |cx| {
            while let Some(asked) = commands.next().await {
                if cast.update(cx, |cast, cx| cast.asked(asked, cx)).is_err() {
                    return;
                }
            }
            cast.update(cx, |cast, cx| cast.sender_gone(cx)).ok();
        })
        .detach();
    }

    fn asked(&mut self, asked: Asked, cx: &mut Context<Self>) {
        let answer = match asked.command.clone() {
            Command::Status => return asked.status(self.status(cx)),
            Command::Load(load) => self.load(*load, cx),
            Command::Stop => {
                self.stop(cx);
                Ok(())
            }
            Command::Play => self
                .with_block(cx, |block, _| block.play())
                .map(|()| self.played_on()),
            Command::Pause => self.with_block(cx, |block, _| block.pause()),
            Command::Seek { time } => self
                .with_block(cx, |block, _| block.seek(Seconds(time)))
                .map(|()| self.played_on()),
            Command::Speed { speed } => self.with_block(cx, |block, cx| block.set_speed(speed, cx)),
            Command::Step { forward } => self
                .with_block(cx, |block, cx| {
                    let direction = match forward {
                        true => Direction::Forward,
                        false => Direction::Backward,
                    };
                    block.step_frame(direction, cx);
                })
                .map(|()| self.played_on()),
            Command::Volume { volume, muted } => self.with_block(cx, |block, _| {
                block.set_volume(volume);
                block.set_muted(muted);
            }),
            Command::Changes(changes) => self.with_block(cx, |block, cx| {
                let played = played_as(&changes, block.tone(), block.filters());
                block.play_as(played, cx);
            }),
            Command::Tracks { video, audio } => self.pick(video, audio, cx),
            Command::Subtitles { subtitles } => match self.playing {
                Some(_) => {
                    self.show(subtitles, cx);
                    Ok(())
                }
                None => Err(NOTHING.into()),
            },
        };
        let loads = matches!(asked.command, Command::Load(_));
        match answer {
            Ok(()) => asked.done(),
            Err(why) => asked.refuse(why),
        }
        // What's loaded may have failed by now: told once that's answered,
        // as the sender hears no more after it.
        if loads {
            self.block_changed(cx);
        }
    }

    /// Do `what` to the block playing, if one is.
    fn with_block(
        &self,
        cx: &mut Context<Self>,
        what: impl FnOnce(&mut Block, &mut Context<Block>),
    ) -> Result<(), String> {
        let block = self.block().ok_or(NOTHING)?;
        block.update(cx, |block, cx| {
            what(block, cx);
            cx.notify();
        });
        Ok(())
    }

    /// Play `load`: in place of what this connection plays, or of what the
    /// block of the sender that cast it last played here, while that
    /// block is here; or else in a new block in the sender's window, in
    /// front. Its URL is a network stream's, as `Command::checked` let it
    /// through.
    fn load(&mut self, load: Load, cx: &mut Context<Self>) -> Result<(), String> {
        let source = match Source::parse_url(&load.url) {
            Ok(source @ Source::Url(_)) => source,
            _ => return Err("only network streams are played".into()),
        };
        let (block, before) = match self.block() {
            Some(block) => (Some(block), None),
            None => self.cast_to(&load.cast, cx).unzip(),
        };
        // What it played, it plays no longer: it's told nothing of it.
        self.playing = None;
        // Before it opens.
        let proven = proven(&source, &load);
        if let Some(block) = block {
            // The connection that played it is told it's replaced, though
            // it's the same file again.
            let me = cx.entity().downgrade();
            if let Some(before) = before.filter(|before| *before != me) {
                before
                    .update(cx, |before, _| before.over(Event::Replaced))
                    .ok();
            }
            block.update(cx, |block, cx| block.open_in_place(source.clone(), cx));
            keep_proven(&block, proven, cx);
            self.play_in(block, source, load, cx);
            return Ok(());
        }
        // Made now, so what's asked next finds it; beside the sender's
        // others, whatever Settings → Playback say of several files.
        let window = self.window(cx)?;
        let opening = Opening {
            autoplay: Some(false),
            several_files: Some(SeveralFiles::Together),
            received: true,
            ..Opening::default()
        };
        let block = window
            .update(cx, |player_window, window, cx| {
                window.activate_window();
                player_window.open_now(source.clone(), opening, cx)
            })
            .map_err(|_| "the window closed".to_owned())?
            .ok_or_else(|| "the block didn't open".to_owned())?;
        keep_proven(&block, proven, cx);
        self.play_in(block, source, load, cx);
        Ok(())
    }

    /// The block that the sender's block with casts of `cast`, if any,
    /// last cast to here, while it's here, and what played it then.
    fn cast_to(&self, cast: &str, cx: &App) -> Option<(Entity<Block>, WeakEntity<Self>)> {
        if cast.is_empty() {
            return None;
        }
        let placed = cx.try_global::<Placed>()?;
        let key = (self.sender.clone(), cast.to_owned());
        let (block, played) = placed.blocks.get(&key)?;
        Some((block.upgrade()?, played.clone()))
    }

    /// The sender's window, the one its casts play in while it's open, or
    /// a new one in front, named after it.
    fn window(&self, cx: &mut Context<Self>) -> Result<PlayerWindowHandle, String> {
        let open = cx
            .try_global::<Placed>()
            .and_then(|placed| placed.windows.get(&self.sender))
            .map(|&(window, _)| window)
            .filter(|window| window.read(cx).is_ok());
        if let Some(window) = open {
            return Ok(window);
        }
        let window = opened(cx).map_err(|err| err.to_string())?;
        let label = label_after(window, &self.name, cx);
        let placed = cx.default_global::<Placed>();
        placed.windows.insert(self.sender.clone(), (window, label));
        Ok(window)
    }

    /// Play `source` in `block`, where it's opening, as `load` says.
    fn play_in(
        &mut self,
        block: Entity<Block>,
        source: Source,
        load: Load,
        cx: &mut Context<Self>,
    ) {
        let label = (!load.title.trim().is_empty()).then(|| load.title.clone());
        let tags = Tags {
            title: label.clone(),
            artist: load.artist,
            album: load.album,
            album_artist: load.album_artist,
            ..Tags::default()
        };
        block.update(cx, |block, cx| {
            block.set_label(label, cx);
            block.set_sent_tags(tags, cx);
            if let Some(cover) = load.cover {
                block.show_sent_cover(cover.url);
            }
            block.set_looping(false);
            block.set_volume(load.volume);
            block.set_muted(load.muted);
            if load.speed != block.speed() {
                block.set_speed(load.speed, cx);
            }
            let played = played_as(&load.changes, block.tone(), block.filters());
            block.play_as(played, cx);
        });
        if !load.cast.is_empty() {
            let me = cx.entity().downgrade();
            let key = (self.sender.clone(), load.cast.clone());
            let blocks = &mut cx.default_global::<Placed>().blocks;
            // Each block is cast to by one of the sender's blocks, as last
            // asked; those let go of here are forgotten.
            blocks.retain(|(sender, _), (placed, _)| {
                placed.upgrade().is_some() && (*sender != key.0 || *placed != block.downgrade())
            });
            blocks.insert(key, (block.downgrade(), me));
        }
        let waiting = Waiting {
            start: load.start,
            autoplay: load.autoplay,
            video: load.video,
            audio: load.audio,
            subtitles: load.subtitles,
        };
        self.watch(block, source, waiting, cx);
    }

    /// Follow `block`, playing what was loaded. What it does by now is
    /// yet to be seen (`block_changed`).
    fn watch(
        &mut self,
        block: Entity<Block>,
        source: Source,
        waiting: Waiting,
        cx: &mut Context<Self>,
    ) {
        let watching = [
            cx.observe(&block, |this, _, cx| this.block_changed(cx)),
            // Another file played in it ends the cast, by its source: not
            // what's loaded in it here.
            cx.subscribe(&block, |this, _, _: &BlockEvent, cx| this.block_changed(cx)),
            cx.observe_release(&block, |this, _, _| {
                if this.playing.take().is_some() {
                    this.tells.tell(&Event::Stopped);
                }
            }),
        ];
        self.playing = Some(Playing {
            block: block.downgrade(),
            source,
            waiting: Some(waiting),
            defaults: None,
            subtitles: None,
            told_ended: false,
            _watching: watching,
        });
    }

    fn block(&self) -> Option<Entity<Block>> {
        self.playing.as_ref()?.block.upgrade()
    }

    /// See what the block does: once its file opens, do what waits for
    /// it; tell the sender if it played to the end, plays something
    /// else, or failed.
    fn block_changed(&mut self, cx: &mut Context<Self>) {
        let Some(block) = self.block() else {
            return;
        };
        let read = block.read(cx);
        let player = read.player();
        let Some(playing) = &self.playing else {
            return;
        };
        // Another file's failure isn't the sender's.
        if player.source() != &playing.source {
            return self.over(Event::Replaced);
        }
        if let Some(why) = player.error() {
            return self.over(Event::Failed(why));
        }
        let Some(info) = player.info() else {
            return;
        };
        let defaults = (info.video_track, info.audio_track);
        let played_out = player.has_played_out();
        let Some(playing) = &mut self.playing else {
            return;
        };
        playing.defaults.get_or_insert(defaults);
        if played_out && !playing.told_ended {
            playing.told_ended = true;
            self.tells.tell(&Event::Ended);
        }
        if let Some(waiting) = self.playing.as_mut().and_then(|p| p.waiting.take()) {
            self.opened(waiting, &block, cx);
        }
        self.show_wanted(cx);
    }

    /// The file opened: pick its tracks and subtitles, go to where it
    /// starts, and play if asked.
    fn opened(&mut self, waiting: Waiting, block: &Entity<Block>, cx: &mut Context<Self>) {
        if let Err(why) = self.pick(waiting.video, waiting.audio, cx) {
            log::warn!("receiving: {why}");
        }
        self.show(waiting.subtitles, cx);
        block.update(cx, |block, cx| {
            if waiting.start > 0.0 {
                block.seek(Seconds(waiting.start));
            }
            if waiting.autoplay {
                block.play();
            }
            cx.notify();
        });
    }

    /// Play these streams.
    fn pick(&mut self, video: Pick, audio: Pick, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(playing) = &mut self.playing else {
            return Err(NOTHING.into());
        };
        let Some(block) = playing.block.upgrade() else {
            return Err(NOTHING.into());
        };
        let Some(info) = block.read(cx).player().info() else {
            // Picked as it opens.
            if let Some(waiting) = &mut playing.waiting {
                waiting.video = video;
                waiting.audio = audio;
            }
            return Ok(());
        };
        let (default_video, default_audio) = playing
            .defaults
            .unwrap_or((info.video_track, info.audio_track));
        let index = |kind: TrackKind, pick: Pick, default: Option<usize>| match pick {
            Pick::Default => Ok(default),
            // Refused before it comes here (`Command::checked`): the
            // decoder plays on what plays.
            Pick::Off if kind == TrackKind::Video => Err("the picture can't be turned off".into()),
            Pick::Off => Err("the sound can't be turned off".into()),
            Pick::Stream(index) => {
                let index = index as usize;
                info.tracks(kind)
                    .any(|track| track.index == index)
                    .then_some(Some(index))
                    .ok_or_else(|| format!("there's no {kind:?} stream {index}").to_lowercase())
            }
        };
        let video = index(TrackKind::Video, video, default_video)?;
        let audio = index(TrackKind::Audio, audio, default_audio)?;
        block.update(cx, |block, cx| {
            if block
                .player()
                .info()
                .is_some_and(|info| info.video_track != video)
            {
                block.select_track(TrackKind::Video, video, cx);
            }
            if block
                .player()
                .info()
                .is_some_and(|info| info.audio_track != audio)
            {
                block.select_track(TrackKind::Audio, audio, cx);
            }
            cx.notify();
        });
        Ok(())
    }

    /// Show these subtitles, or none, once they're listed.
    fn show(&mut self, subtitles: Option<Subtitles>, cx: &mut Context<Self>) {
        let Some(playing) = &mut self.playing else {
            return;
        };
        if let Some(waiting) = &mut playing.waiting {
            waiting.subtitles = subtitles;
            return;
        }
        let wanted = match subtitles {
            None => {
                if let Some(block) = playing.block.upgrade() {
                    block.update(cx, |block, cx| {
                        block.select_track(TrackKind::Subtitle, None, cx);
                        cx.notify();
                    });
                }
                None
            }
            Some(Subtitles::Stream { index, forced }) => Some(Wanted::Stream {
                index: index as usize,
                forced,
            }),
            Some(Subtitles::Captions { video, cea708 }) => Some(Wanted::Captions {
                video: video as usize,
                kind: if cea708 { Kind::Cea708 } else { Kind::Cea608 },
            }),
            Some(Subtitles::File {
                url,
                certificate,
                stream,
                forced,
                class,
            }) => {
                let at = (url.clone(), certificate);
                self.fetch(at, stream as usize, forced, class, cx);
                Some(Wanted::Fetching { url })
            }
        };
        if let Some(playing) = &mut self.playing {
            playing.subtitles = wanted;
        }
        self.show_wanted(cx);
    }

    /// The subtitle file at `url` fetched, as `wanted` says: shown in the
    /// block, and kept for it till it goes, if it's still the one wanted
    /// there while receiving is on. Whether it's kept: if not, it's deleted
    /// now.
    fn fetched(&mut self, url: &str, wanted: Wanted, cx: &mut Context<Self>) -> bool {
        let Wanted::File { path, .. } = &wanted else {
            return false;
        };
        let (Some(block), Some(playing)) = (self.block(), &mut self.playing) else {
            return false;
        };
        let asked = Wanted::Fetching {
            url: url.to_owned(),
        };
        // Not if others were asked for meanwhile.
        if !Receiving::is_on(cx) || playing.subtitles.as_ref() != Some(&asked) {
            return false;
        }
        let path = path.clone();
        keep_for(&block, path.parent().map(Path::to_owned), cx);
        playing.subtitles = Some(wanted);
        block.update(cx, |block, cx| {
            block.add_file(path, TrackKind::Subtitle, cx)
        });
        self.show_wanted(cx);
        true
    }

    /// Fetch the subtitle file at `url`, whose server proves itself with
    /// `certificate` where there's one, then add it to the block. Its URL
    /// is http or https, as `Command::checked` let it through.
    fn fetch(
        &mut self,
        (url, certificate): (String, Option<String>),
        stream: usize,
        forced: bool,
        class: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let asked = url.clone();
        let fetched = cx.background_spawn(async move {
            let _proven = certificate.map(|certificate| Pinned::new(&url, certificate));
            let fetched = decoder::fetch_small(&url, MAX_SUBTITLES)
                .map_err(|err| err.to_string())?
                .ok_or("too large")?;
            let path = kept_as(&url);
            made(&path).map_err(|err| err.to_string())?;
            if let Err(err) = crate::files::write_whole(&path, &fetched.body) {
                delete(path.parent().map(Path::to_owned));
                return Err(err.to_string());
            }
            Ok::<_, String>(path)
        });
        cx.spawn(async move |this, cx| {
            let path = match fetched.await {
                Ok(path) => path,
                Err(why) => {
                    log::warn!("receiving: can't fetch subtitles: {why}");
                    return;
                }
            };
            let folder = path.parent().map(Path::to_owned);
            let wanted = Wanted::File {
                path,
                stream,
                forced,
                class,
            };
            let kept = this.update(cx, |this, cx| this.fetched(&asked, wanted, cx));
            if !matches!(kept, Ok(true)) {
                let deleting = async move { delete(folder) };
                cx.background_executor().spawn(deleting).detach();
            }
        })
        .detach();
    }

    /// Show the subtitles asked for, if they're listed now.
    fn show_wanted(&mut self, cx: &mut Context<Self>) {
        let Some(playing) = &mut self.playing else {
            return;
        };
        let Some(wanted) = &playing.subtitles else {
            return;
        };
        let Some(block) = playing.block.upgrade() else {
            return;
        };
        let Some(info) = block.read(cx).player().info() else {
            return;
        };
        let (index, forced) = {
            let mut tracks = info.tracks(TrackKind::Subtitle);
            let found = match wanted {
                Wanted::Stream { index, forced } => tracks
                    .find(|track| track.index == *index && track.file.is_none())
                    .map(|track| (track.index, *forced)),
                Wanted::Captions { video, kind } => tracks
                    .find(|track| track.captions == Some((*video, *kind)))
                    .map(|track| (track.index, false)),
                Wanted::File {
                    path,
                    stream,
                    forced,
                    class,
                } => tracks
                    .find(|track| {
                        track
                            .file
                            .as_ref()
                            .is_some_and(|file| file.path == *path && file.stream == *stream)
                            && (class.is_none() || track.class == *class)
                    })
                    .map(|track| (track.index, *forced)),
                Wanted::Fetching { .. } => None,
            };
            match found {
                Some(found) => found,
                None => return,
            }
        };
        playing.subtitles = None;
        block.update(cx, |block, cx| {
            if info.subtitle_track != Some(index) {
                block.select_track(TrackKind::Subtitle, Some(index), cx);
            }
            block.show_forced(forced, cx);
            cx.notify();
        });
    }

    /// Where it is, and what it does.
    fn status(&mut self, cx: &mut Context<Self>) -> Status {
        self.block_changed(cx);
        let Some(block) = self.block() else {
            return Status {
                state: State::Ended,
                position: 0.0,
                duration: None,
                speed: 1.0,
            };
        };
        let block = block.read(cx);
        let player = block.player();
        // Paused, it waits for nothing, though it may not have the frames
        // it's at yet.
        let state = if player.has_played_out() {
            State::Ended
        } else if player.info().is_none() {
            State::Buffering
        } else if !block.is_playing() {
            State::Paused
        } else if player.is_buffering() {
            State::Buffering
        } else {
            State::Playing
        };
        Status {
            state,
            position: block.position(),
            duration: block.duration(),
            speed: block.speed(),
        }
    }

    /// Played on, so its end is told again.
    fn played_on(&mut self) {
        if let Some(playing) = &mut self.playing {
            playing.told_ended = false;
        }
    }

    /// Stop playing: the block closes, and its window once it's empty.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(playing) = self.playing.take() {
            close_block(playing.block.entity_id(), cx);
        }
    }

    /// The cast is over, as `event` tells the sender; the block stays.
    fn over(&mut self, event: Event) {
        if self.playing.take().is_some() {
            log::info!("receiving: the cast from {} is over: {event:?}", self.name);
            self.tells.tell(&event);
        }
    }

    /// The sender went: what it cast pauses where it is.
    fn sender_gone(&mut self, cx: &mut Context<Self>) {
        log::info!("receiving: {} went", self.name);
        if let Some(block) = self.playing.take().and_then(|p| p.block.upgrade()) {
            block.update(cx, |block, cx| {
                block.pause();
                cx.notify();
            });
        }
    }
}

/// How `changes` say to play, as the block takes them: what they leave to
/// the receiver, its `tone`, deblocking and debanding (`filters`), as the
/// block plays now.
fn played_as(changes: &peers::Changes, tone: Tone, filters: Filters) -> PlayedAs {
    let among = |value: Option<f64>, ratios: &[Ratio]| {
        let value = value?;
        ratios
            .iter()
            .copied()
            .find(|ratio| (f64::from(ratio.value) - value).abs() < 1e-3)
    };
    let tone = if changes.own_curves {
        Tone::Auto
    } else {
        ToneCurve::from_key(&changes.tone_curve).map_or(tone, Tone::Curve)
    };
    let subtitle_speed = speeds()
        .into_iter()
        .find(|speed| (speed.ratio() - changes.subtitle_speed).abs() < 1e-6)
        .unwrap_or(Speed::AsTimed);
    PlayedAs {
        picture: Adjustments {
            orientation: Orientation::new(i32::from(changes.turns), changes.mirrored),
            aspect: among(changes.aspect, &ASPECT_RATIOS),
            crop: among(changes.crop, &CROPS),
        },
        audio_delay: changes.audio_delay,
        subtitle_delay: changes.subtitle_delay,
        subtitle_speed,
        tone,
        deinterlace: changes.deinterlace,
        deblocking: Deblocking::from_key(&changes.deblock)
            .unwrap_or(Deblocking::of(filters.deblock)),
        debanding: Debanding::from_key(&changes.deband).unwrap_or(Debanding::of(filters.deband)),
        effects: changes.effects,
        loudness: changes.loudness.map(|loudness| Measured {
            track: loudness.stream as usize,
            loudness: loudness.lufs,
        }),
    }
}

/// Where the subtitle file at `url` is kept: in a folder of its own in the
/// temp folder (`made`), by the name it ends in, of letters, digits, dots,
/// dashes and underscores.
fn kept_as(url: &str) -> PathBuf {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let name: String = path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(64)
        .collect();
    let name = match name.trim_start_matches('.') {
        "" => "subtitles.srt".to_owned(),
        name => name.to_owned(),
    };
    let folder = format!("plays-received-{:016x}", rand_id());
    std::env::temp_dir().join(folder).join(name)
}

/// Make the folder of `path`, as `kept_as` names it, open to this user
/// alone. Others on the computer can write in the temp folder on Linux, so
/// one that's there already, or a link, is another's, and an error.
fn made(path: &Path) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or(path);
    let mut new = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut new, 0o700);
    new.create(folder)
}

/// What the servers of `source`, which `load` loads, and of its cover
/// prove themselves with, where the sender says: taken there from now on,
/// till they're dropped.
fn proven(source: &Source, load: &Load) -> Vec<Pinned> {
    let media = match source {
        Source::Url(url) => Some((url, &load.certificate)),
        Source::File(_) => None,
    };
    let cover = load.cover.as_ref();
    (media.into_iter())
        .chain(cover.map(|cover| (&cover.url, &cover.certificate)))
        .filter_map(|(url, certificate)| Some(Pinned::new(url, certificate.as_ref()?)))
        .collect()
}

/// Keep what's `proven` for what `block` plays till the block goes, in
/// place of what was for what it played before. Their files are deleted
/// away from here.
fn keep_proven(block: &Entity<Block>, proven: Vec<Pinned>, cx: &mut App) {
    let id = block.entity_id();
    let kept = &mut cx.default_global::<Proven>().0;
    let first = !kept.contains_key(&id);
    let before = kept.insert(id, proven);
    cx.background_spawn(async move { drop(before) }).detach();
    if first {
        cx.observe_release(block, move |_, cx| {
            let proven = cx.default_global::<Proven>().0.remove(&id);
            cx.background_spawn(async move { drop(proven) }).detach();
        })
        .detach();
    }
}

/// A number for a folder of its own.
fn rand_id() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(std::time::SystemTime::now())
}

/// Keep `folder`, of subtitles fetched for `block`, till the block goes, or
/// receiving turns off (`delete_fetched`), deleting it then.
fn keep_for(block: &Entity<Block>, folder: Option<PathBuf>, cx: &mut App) {
    let Some(folder) = folder else {
        return;
    };
    let id = block.entity_id();
    let fetched = &mut cx.default_global::<Fetched>().0;
    let first = !fetched.contains_key(&id);
    fetched.entry(id).or_default().push(folder);
    if first {
        cx.observe_release(block, move |_, cx| {
            let folders = cx.default_global::<Fetched>().0.remove(&id);
            cx.background_spawn(async move { delete(folders.into_iter().flatten()) })
                .detach();
        })
        .detach();
    }
}

/// Deletes the downloaded subtitle files of all casts. This is for when
/// receiving turns off.
pub fn delete_fetched(cx: &mut App) {
    let fetched = std::mem::take(&mut cx.default_global::<Fetched>().0);
    cx.background_spawn(async move { delete(fetched.into_values().flatten()) })
        .detach();
}

/// Delete `folders`, and what's in them: those already gone are no error.
/// Those that can't be deleted, which it logs.
fn delete(folders: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut kept = Vec::new();
    for folder in folders {
        match std::fs::remove_dir_all(&folder) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                log::warn!("receiving: can't delete {}: {err}", folder.display());
                kept.push(folder);
            }
        }
    }
    kept
}

/// Close the block `id`, in whatever window holds it, and the window if
/// that leaves it empty.
fn close_block(id: EntityId, cx: &mut App) {
    let window = cx
        .windows()
        .into_iter()
        .filter_map(PlayerWindowHandle::of)
        .find(|window| {
            window.read(cx).is_ok_and(|player_window| {
                player_window
                    .all_blocks()
                    .iter()
                    .any(|block| block.entity_id() == id)
            })
        });
    let Some(window) = window else {
        return;
    };
    let empty = window.update(cx, |player_window, _, cx| {
        player_window.close(id, cx);
        player_window.all_blocks().is_empty()
    });
    if matches!(empty, Ok(true)) {
        window
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
}

/// Name the window of the sender `sender`, if it has one, after it as
/// `name` now calls it: unless it was named otherwise since it was named
/// after it.
fn renamed(sender: &str, name: &str, cx: &mut App) {
    let Some((window, label)) = cx
        .try_global::<Placed>()
        .and_then(|placed| placed.windows.get(sender))
        .cloned()
    else {
        return;
    };
    let named_so = window
        .read(cx)
        .is_ok_and(|player_window| player_window.label().unwrap_or_default() == label);
    if !named_so || label == name.trim() {
        return;
    }
    let label = label_after(window, name, cx);
    let placed = cx.default_global::<Placed>();
    placed.windows.insert(sender.to_owned(), (window, label));
}

/// Label `window` after the sender called `name`, numbered where another
/// window has that label: the label it's given, empty if none.
fn label_after(window: PlayerWindowHandle, name: &str, cx: &mut App) -> String {
    let name = name.trim();
    let labels = std::iter::once(name.to_owned()).chain((2..1000).map(|n| format!("{name} {n}")));
    window
        .update(cx, |player_window, window, cx| {
            labels
                .into_iter()
                .find(|label| player_window.set_label(label, window, cx).is_ok())
        })
        .ok()
        .flatten()
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "tests/received.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/received_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/received_fuzz.rs"]
mod fuzz;
