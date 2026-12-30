use std::sync::{Arc, Mutex};

use gpui::TestAppContext;
use hegel::TestCase;
use hegel::generators as gs;
use network::lock;
use peers::{Changes, Load, Pick, Sender, State};

/// An ask of a sender, on a thread of its own.
type Asking = Box<dyn FnOnce(&mut Sender) -> peers::Result<()> + Send>;

use crate::receiving::tests::{app, connected, load_of, meanwhile, windows};

/// What a sender asks: of what's right, and of what a receiver refuses.
#[derive(Debug, Clone)]
enum Ask {
    Load {
        web: bool,
        start: f64,
        volume: f32,
        speed: f64,
        autoplay: bool,
    },
    Play,
    Pause,
    Seek(f64),
    Speed(f64),
    Step(bool),
    Volume(f32, bool),
    Tracks,
    Subtitles,
    Changes,
    Status,
}

/// Any time: often within the clip, about its start, or not a number.
fn time(tc: &TestCase) -> f64 {
    tc.draw(hegel::one_of!(
        gs::sampled_from(vec![0.0, -0.0, 0.5, 1e9, -0.5, f64::NAN, f64::INFINITY]),
        gs::floats::<f64>().min_value(-1.0).max_value(5.0),
        gs::floats::<f64>(),
    ))
}

/// Any volume: often from 0 to 2, at its ends, or not a number.
fn volume(tc: &TestCase) -> f32 {
    tc.draw(hegel::one_of!(
        gs::sampled_from(vec![
            0.0f32,
            -0.0,
            1.0,
            2.0,
            -0.1,
            2.5,
            f32::NAN,
            f32::INFINITY
        ]),
        gs::floats::<f32>().min_value(0.0).max_value(2.0),
        gs::floats::<f32>(),
    ))
}

/// Any speed: often one Plays plays at, at its ends, or none, or not a
/// number.
fn speed(tc: &TestCase) -> f64 {
    tc.draw(hegel::one_of!(
        gs::sampled_from(vec![
            0.25,
            1.0,
            4.0,
            0.0,
            -1.0,
            0.2,
            4.5,
            f64::NAN,
            f64::INFINITY
        ]),
        gs::floats::<f64>().min_value(0.25).max_value(4.0),
        gs::floats::<f64>(),
    ))
}

fn ask(tc: &TestCase) -> Ask {
    match tc.draw(gs::integers::<u8>().max_value(12)) {
        0..=2 => {
            // Mostly right, so one load often follows another.
            let right = tc.draw(gs::weighted_booleans(0.7));
            Ask::Load {
                web: right || tc.draw(gs::booleans()),
                start: if right { 0.0 } else { time(tc) },
                volume: if right { 1.0 } else { volume(tc) },
                speed: if right { 1.0 } else { speed(tc) },
                autoplay: tc.draw(gs::booleans()),
            }
        }
        3 => Ask::Play,
        4 => Ask::Pause,
        5 => Ask::Seek(time(tc)),
        6 => Ask::Volume(volume(tc), tc.draw(gs::booleans())),
        7 => Ask::Tracks,
        8 => Ask::Subtitles,
        9 => Ask::Changes,
        10 => Ask::Speed(speed(tc)),
        11 => Ask::Step(tc.draw(gs::booleans())),
        _ => Ask::Status,
    }
}

/// Whether `time` is one a receiver goes to: finite, not before the start.
fn a_time(time: f64) -> bool {
    time.is_finite() && time >= 0.0
}

/// Whether a receiver takes `volume`: 0 to 2.
fn a_volume(volume: f32) -> bool {
    (0.0..=2.0).contains(&volume)
}

/// Whether a receiver plays at `speed`: no more than 4 times faster or
/// slower than its own.
fn a_speed(speed: f64) -> bool {
    (0.25..=4.0).contains(&speed)
}

/// What a paired sender asks, in any order, of what's right and of what's
/// not, is answered: done where it's right and something plays, else
/// refused, with the cast going on. What's loaded plays in a window of its
/// own, each load in place of the one before, in the same window, at the
/// speed last told; nothing playing, its state is ended. Once the sender
/// stops, its window closes.
#[hegel::test(test_cases = 40)]
fn what_a_paired_sender_asks_in_any_order_is_done_or_refused(tc: TestCase) {
    let mut cx = TestAppContext::single();
    let (_, mut cx) = app(&mut cx, true);
    let before = windows(&mut cx);
    let (sender, _events) = connected(&mut cx);
    let sender = Arc::new(Mutex::new(sender));
    let clip = load_of("clip.mp4");
    let mut playing = false;
    // The speed it plays at, as last told.
    let mut at_speed = 1.0;
    // The window what's cast plays in, once it's loaded.
    let mut cast_in = None;
    for _ in 0..tc.draw(gs::integers::<usize>().min_value(1).max_value(10)) {
        let ask = ask(&tc);
        let (done, right) = match ask.clone() {
            Ask::Load {
                web,
                start,
                volume,
                speed,
                autoplay,
            } => {
                let load = Load {
                    url: if web {
                        clip.url.clone()
                    } else {
                        "file:///etc/passwd".into()
                    },
                    start,
                    volume,
                    speed,
                    autoplay,
                    ..clip.clone()
                };
                let sender = sender.clone();
                let done = meanwhile(&mut cx, move || lock(&sender).load(&load)).is_ok();
                if done {
                    at_speed = speed;
                }
                let right = web && a_time(start) && a_volume(volume) && a_speed(speed);
                (done, right)
            }
            Ask::Status => {
                let sender = sender.clone();
                let status = meanwhile(&mut cx, move || lock(&sender).status());
                let said = status.as_ref().ok();
                if !playing {
                    assert_eq!(said.map(|s| s.state), Some(State::Ended));
                }
                let speed = if playing { at_speed } else { 1.0 };
                assert_eq!(said.map(|s| s.speed), Some(speed), "the speed told");
                (status.is_ok(), true)
            }
            ask => {
                let (asking, right): (Asking, bool) = match ask {
                    Ask::Play => (Box::new(Sender::play), true),
                    Ask::Pause => (Box::new(Sender::pause), true),
                    Ask::Seek(time) => (Box::new(move |s| s.seek(time)), a_time(time)),
                    Ask::Speed(speed) => (Box::new(move |s| s.set_speed(speed)), a_speed(speed)),
                    Ask::Step(forward) => (Box::new(move |s| s.step(forward)), true),
                    Ask::Volume(volume, muted) => (
                        Box::new(move |s| s.set_volume(volume, muted)),
                        a_volume(volume),
                    ),
                    Ask::Tracks => (
                        Box::new(|s| s.set_tracks(Pick::Default, Pick::Default)),
                        true,
                    ),
                    Ask::Subtitles => (Box::new(|s| s.set_subtitles(None)), true),
                    _ => (Box::new(|s| s.set_changes(&Changes::default())), true),
                };
                let sender = sender.clone();
                let done = meanwhile(&mut cx, move || asking(&mut lock(&sender))).is_ok();
                (done, right && playing)
            }
        };
        assert_eq!(done, right, "{ask:?}, playing: {playing}");
        match ask {
            Ask::Load { .. } if done => playing = true,
            Ask::Speed(speed) if done => at_speed = speed,
            _ => {}
        }
        let opened: Vec<_> = windows(&mut cx)
            .into_iter()
            .filter(|window| !before.contains(window))
            .collect();
        assert_eq!(opened.len(), usize::from(playing), "{ask:?}");
        if let Some(&window) = opened.first() {
            assert_eq!(
                *cast_in.get_or_insert(window),
                window,
                "{ask:?} in its window"
            );
        }
    }

    let sender = Arc::into_inner(sender).unwrap();
    meanwhile(&mut cx, move || sender.into_inner().unwrap().stop());
    crate::testing::wait_until(&mut cx, |cx| windows(cx) == before);
    cx.run_until_parked();
    cx.quit();
}

/// What one of two paired Plays does here, by the place of a connection
/// or a block among those there are, whichever it comes to.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// One of the two connects.
    Connect(usize),
    /// A connection loads a file cast from its Plays' block whose casts
    /// have this id, none where it's empty: where it plays in a block here
    /// already, the file that block plays, if `again`.
    Load {
        at: usize,
        id: &'static str,
        again: bool,
    },
    /// A connection asks to play, one whose cast is over among them.
    Play(usize),
    /// A connection stops.
    Stop(usize),
    /// A connection lets go with no Stop, as a block does that plays its
    /// next file.
    Leave(usize),
    /// A block here is closed by hand.
    Close(usize),
    /// A block here plays a file of this computer's instead, by hand.
    Open(usize),
}

fn step(tc: &TestCase) -> Step {
    let at = |tc: &TestCase| tc.draw(gs::integers::<usize>().max_value(7));
    match tc.draw(gs::integers::<u8>().max_value(10)) {
        0 | 1 => Step::Connect(at(tc)),
        2..=4 => Step::Load {
            at: at(tc),
            id: tc.draw(gs::sampled_from(vec!["", "a", "b"])),
            again: tc.draw(gs::booleans()),
        },
        5 => Step::Play(at(tc)),
        6 => Step::Stop(at(tc)),
        7 => Step::Leave(at(tc)),
        8 => Step::Open(at(tc)),
        _ => Step::Close(at(tc)),
    }
}

/// A connection, and what the model says of it.
struct Link {
    sender: Arc<Mutex<Sender>>,
    _events: network::events::Receiver<peers::Event>,
    /// What does as it asks, here.
    cast: gpui::WeakEntity<super::ReceivedCast>,
    /// Which of the two Plays it's from.
    from: usize,
    /// The block it drives, if any.
    drives: Option<gpui::EntityId>,
    /// Whether its cast is over, as it was told: replaced, or its block
    /// closed. Asked anything, it's refused.
    over: bool,
}

/// A block here, as the model has it.
struct Here {
    block: gpui::EntityId,
    /// Which of the two Plays casts to it.
    from: usize,
    /// What it plays.
    load: Load,
}

/// What two paired Plays cast, over any connections, in any order, plays
/// where each cast belongs: a load in place in the block its connection
/// drives, else in the block its Plays' block last cast to while that's
/// here, the same file again or another, which its connection then drives
/// in place of the one before, whose cast is over; else in a new block in
/// its Plays' window, or in a window of its own, named after it. Stop
/// closes its block alone, and the window that leaves empty; a connection
/// let go leaves its block; a block closed by hand is gone, and the cast to
/// it over, as it is where the block plays another file by hand. Each
/// window holds its Plays' blocks and no other, however Settings say
/// several files open.
#[hegel::test(test_cases = 200)]
fn what_two_plays_cast_plays_in_its_block_and_their_window(tc: TestCase) {
    use std::collections::{HashMap, HashSet};

    use gpui::EntityId;

    use super::tests::{casts_made, connect, named, playing};
    use crate::player_window::PlayerWindowHandle;
    use crate::receiving::tests::{ask, paired, source_of};
    use crate::settings::{Save, Settings, SeveralFiles};
    use crate::testing::wait_until;

    const NAMES: [&str; 2] = ["Den", "Attic"];
    let mut cx = TestAppContext::single();
    let (_, mut cx) = app(&mut cx, true);
    // Whatever Settings → Playback say of several files opened at once.
    let several = tc.draw(gs::sampled_from(vec![
        SeveralFiles::Together,
        SeveralFiles::Playlist,
        SeveralFiles::Windows,
    ]));
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.several_files = several));
    let before = windows(&mut cx);
    let plays = [paired(&mut cx), paired(&mut cx)];
    let made = casts_made(&mut cx);
    let mut connected = 0;
    let mut links: Vec<Link> = Vec::new();
    let mut blocks: Vec<Here> = Vec::new();
    // The block each Plays' block last cast to, by the id of its casts.
    let mut cast_to: HashMap<(usize, &str), EntityId> = HashMap::new();
    // The window each Plays' casts play in.
    let mut their: [Option<PlayerWindowHandle>; 2] = [None, None];

    for _ in 0..tc.draw(gs::integers::<usize>().min_value(1).max_value(12)) {
        let step = step(&tc);
        let here = |block: &EntityId, blocks: &[Here]| blocks.iter().any(|h| h.block == *block);
        let live: Vec<usize> = (0..links.len()).filter(|&i| !links[i].over).collect();
        // The cast over for the connection that drove `block`, if any.
        let over = |block: EntityId, links: &mut Vec<Link>| {
            for link in links.iter_mut().filter(|link| link.drives == Some(block)) {
                link.drives = None;
                link.over = true;
            }
        };
        // What needs a connection, or a block, connects where there's none.
        let step = match step {
            Step::Load { at, .. } | Step::Stop(at) | Step::Leave(at) if live.is_empty() => {
                Step::Connect(at)
            }
            Step::Play(at) if links.is_empty() => Step::Connect(at),
            Step::Close(at) | Step::Open(at) if blocks.is_empty() => Step::Connect(at),
            step => step,
        };
        match step {
            Step::Connect(_) if live.len() == 4 => continue,
            Step::Connect(from) => {
                let from = from % 2;
                let (sender, events) = connect(&mut cx, &plays[from], NAMES[from]);
                connected += 1;
                wait_until(&mut cx, |_| made.borrow().len() == connected);
                links.push(Link {
                    sender,
                    _events: events,
                    cast: made.borrow()[connected - 1].clone(),
                    from,
                    drives: None,
                    over: false,
                });
            }
            Step::Load { at, id, again } => {
                let at = live[at % live.len()];
                let from = links[at].from;
                let expected = (links[at].drives)
                    .or_else(|| cast_to.get(&(from, id)).copied())
                    .filter(|block| here(block, &blocks));
                let playing_there = expected
                    .and_then(|block| blocks.iter().find(|h| h.block == block))
                    .map(|h| h.load.clone());
                let load = match playing_there {
                    Some(load) if again => Load {
                        cast: id.into(),
                        ..load
                    },
                    _ => Load {
                        cast: id.into(),
                        ..load_of("clip.mp4")
                    },
                };
                let source = source_of(&load.url);
                let asked = load.clone();
                ask(&mut cx, &links[at].sender, move |sender| {
                    sender.load(&asked)
                })
                .expect("loaded");
                let (window, block) = playing(&mut cx, &source);
                let block = block.entity_id();
                if let Some(expected) = expected {
                    assert_eq!(block, expected, "{step:?} plays in place");
                    // The connection that drove it before: its cast is over.
                    let others = links.iter_mut().enumerate().filter(|(i, _)| *i != at);
                    for (_, link) in others.filter(|(_, link)| link.drives == Some(block)) {
                        link.drives = None;
                        link.over = true;
                    }
                    let h = blocks.iter_mut().find(|h| h.block == block).unwrap();
                    h.load = load;
                } else {
                    assert!(!here(&block, &blocks), "{step:?} plays in a new block");
                    let opened = their[from].get_or_insert(window);
                    assert_eq!(*opened, window, "{step:?} in its Plays' window");
                    blocks.push(Here { block, from, load });
                }
                links[at].drives = Some(block);
                if !id.is_empty() {
                    cast_to.retain(|&(cast_from, _), &mut cast| cast_from != from || cast != block);
                    cast_to.insert((from, id), block);
                }
            }
            Step::Play(at) => {
                let link = &links[at % links.len()];
                let done = ask(&mut cx, &link.sender, |sender| sender.play()).is_ok();
                assert_eq!(done, link.drives.is_some(), "{step:?}, over: {}", link.over);
            }
            Step::Stop(at) => {
                let link = links.remove(live[at % live.len()]);
                let sender = Arc::into_inner(link.sender).unwrap();
                meanwhile(&mut cx, move || sender.into_inner().unwrap().stop());
                if let Some(block) = link.drives {
                    blocks.retain(|h| h.block != block);
                    if !blocks.iter().any(|h| h.from == link.from) {
                        their[link.from] = None;
                    }
                }
            }
            Step::Leave(at) => {
                drop(links.remove(live[at % live.len()]));
                cx.run_until_parked();
            }
            Step::Close(at) => {
                let Here { block, .. } = blocks.remove(at % blocks.len());
                cx.update(|_, cx| {
                    for window in windows_of(cx) {
                        window
                            .update(cx, |player_window, _, cx| player_window.close(block, cx))
                            .ok();
                    }
                });
                cx.run_until_parked();
                over(block, &mut links);
            }
            Step::Open(at) => {
                let block = blocks[at % blocks.len()].block;
                cx.update(|_, cx| {
                    let blocks = windows_of(cx).into_iter().flat_map(|window| {
                        window.read(cx).map(|w| w.all_blocks()).unwrap_or_default()
                    });
                    let found = blocks.collect::<Vec<_>>().into_iter();
                    for here in found.filter(|here| here.entity_id() == block) {
                        let file = crate::testing::fixture("clip.mp4");
                        here.update(cx, |here, cx| here.play_instead(file, cx));
                    }
                });
                cx.run_until_parked();
                over(block, &mut links);
            }
        }

        // Each connection drives the block the model says, if any.
        for (i, link) in links.iter().enumerate() {
            let drives = cx.update(|_, cx| {
                let cast = link.cast.upgrade()?;
                Some(cast.read(cx).block()?.entity_id())
            });
            assert_eq!(drives, link.drives, "{step:?}: what connection {i} drives");
        }

        // Each Plays' window holds its blocks, named after it, and no
        // other window opened.
        let opened: HashSet<_> = windows(&mut cx)
            .into_iter()
            .filter(|window| !before.contains(window))
            .collect();
        let expected: HashSet<_> = their.iter().flatten().copied().collect();
        assert_eq!(opened, expected, "{step:?}: the windows open");
        for (from, window) in their.iter().enumerate() {
            let Some(window) = *window else { continue };
            let mut held: Vec<_> = cx.update(|_, cx| {
                let players = window.read(cx).unwrap().all_blocks();
                players.iter().map(|block| block.entity_id()).collect()
            });
            let mut theirs: Vec<_> = (blocks.iter())
                .filter(|h| h.from == from)
                .map(|h| h.block)
                .collect();
            held.sort();
            theirs.sort();
            assert_eq!(held, theirs, "{step:?}: {}'s blocks", NAMES[from]);
            assert_eq!(named(&mut cx, window).0.as_deref(), Some(NAMES[from]));
        }
    }
    cx.quit();
}

/// The player windows open.
fn windows_of(cx: &mut gpui::App) -> Vec<crate::player_window::PlayerWindowHandle> {
    let windows = cx.windows().into_iter();
    windows
        .filter_map(crate::player_window::PlayerWindowHandle::of)
        .collect()
}
