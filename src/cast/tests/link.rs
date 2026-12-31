use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::thread;

use gpui::TestAppContext;
use stream_server::{Hdr, Profile, Segments, Served, UHD, VideoCodec, VideoInfo};

use super::*;

use crate::cast::fake::{Call, FakeTarget};
use crate::cast::target::Shows;
use crate::cast::tests::{get, server_of};
use crate::testing::fixture;
use media::hdr::{ToneCurve, ToneMapping};

#[test]
fn keeps_only_the_last_of_seeks_in_a_row() {
    let kept = coalesce(vec![
        Command::Seek(Seconds(1.0)),
        Command::Seek(Seconds(2.0)),
        Command::Pause,
        Command::Seek(Seconds(3.0)),
        Command::Seek(Seconds(4.0)),
    ]);
    let seeks: Vec<Option<f64>> = kept
        .iter()
        .map(|command| match command {
            Command::Seek(time) => Some(time.0),
            _ => None,
        })
        .collect();
    assert_eq!(seeks, [Some(2.0), None, Some(4.0)]);
}

#[test]
fn keeps_only_the_last_volume_looping_subtitles_and_changes_asked_for() {
    let volume = |volume, muted| Command::Volume { volume, muted };
    let subtitles = |start| Command::Subtitles {
        subtitles: None,
        start,
        autoplay: true,
    };
    let changes = |audio_delay| Command::Changes {
        changes: Changes {
            audio_delay,
            ..Changes::default()
        },
        start: 0.0,
        autoplay: true,
    };
    // As dragging the volume slider sends them, with other things.
    let kept = coalesce(vec![
        volume(0.1, false),
        Command::Looping(true),
        changes(0.1),
        volume(0.2, false),
        Command::Seek(Seconds(1.0)),
        subtitles(1.0),
        volume(0.3, false),
        Command::Seek(Seconds(2.0)),
        Command::Play,
        changes(0.2),
        volume(0.4, true),
        Command::Looping(false),
        subtitles(2.0),
    ]);
    let said: Vec<String> = kept
        .iter()
        .map(|command| match command {
            Command::Volume { volume, muted } => format!("volume {volume} {muted}"),
            Command::Looping(looping) => format!("looping {looping}"),
            Command::Subtitles { start, .. } => format!("subtitles from {start}"),
            Command::Changes { changes, .. } => format!("delay {}", changes.audio_delay),
            Command::Seek(time) => format!("seek {}", time.0),
            Command::Play => "play".into(),
            _ => "other".into(),
        })
        .collect();
    assert_eq!(
        said,
        [
            "seek 2",
            "play",
            "delay 0.2",
            "volume 0.4 true",
            "looping false",
            "subtitles from 2"
        ]
    );
}

/// Sent back from the end and played at once, the two in one go before
/// the device says where it is, it plays from where it was sent, as it
/// does once the device has said: it isn't played again from the start.
#[test]
fn played_right_after_being_sent_back_from_the_end_it_plays_from_there() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, _) = worker(&fake, &device);
    // As heard at the end.
    worker.state = State::Ended;

    let round = worker.serve_once(
        vec![(0, Command::Seek(Seconds(1.0))), (0, Command::Play)],
        Instant::now,
    );
    assert_eq!(round, Round::Going);
    worker.stop();
    let calls = fake.screen(&device).lock().calls.clone();
    assert!(matches!(calls[0], Call::Load(_)), "{calls:?}");
    assert_eq!(calls[1..], [Call::Seek(1.0), Call::Play, Call::Stop]);
}

/// A picture `width` by `height`, coded as `format`.
fn picture(format: image::ImageFormat, width: u32, height: u32) -> Arc<[u8]> {
    let mut coded = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(width, height)
        .write_to(&mut coded, format)
        .unwrap();
    coded.into_inner().into()
}

/// The cover goes with the media to a device that shows it, served beside
/// it, and again as the media's served again; none goes to another, nor
/// what isn't a picture.
#[test]
fn a_device_that_shows_covers_is_given_the_medias() {
    let fake = FakeTarget::default();
    let loads = |device: &Device| -> Vec<Load> {
        let screen = fake.screen(device);
        let calls = screen.lock().calls.clone();
        calls
            .into_iter()
            .filter_map(|call| match call {
                Call::Load(load) => Some(*load),
                _ => None,
            })
            .collect()
    };
    let with = |cover: &Arc<[u8]>| Request {
        cover: Some(Arc::clone(cover)),
        ..request()
    };
    for (format, png) in [
        (image::ImageFormat::Jpeg, false),
        (image::ImageFormat::Png, true),
    ] {
        let coded = picture(format, 6, 4);
        let device = fake.add("TV", Shows::Video);
        let (mut worker, _) = worker_for(&fake, &device, with(&coded));
        let given = |load: &Load| {
            let cover = load.cover.clone().expect("a cover");
            assert_eq!((cover.png, cover.size), (png, Some((6, 4))));
            assert_eq!(get(&cover.url), (200, coded.to_vec()));
            cover.url
        };
        let first = given(&loads(&device)[0]);
        worker
            .apply(Command::Reload {
                video: Pick::Off,
                audio: Pick::Best,
                loudness: None,
                start: 1.0,
                autoplay: true,
            })
            .unwrap();
        assert_ne!(given(&loads(&device)[1]), first, "beside the new cast");
        worker.stop();
    }

    let coded = picture(image::ImageFormat::Png, 6, 4);
    let speaker = fake.add("Speaker", Shows::Sound);
    fake.screen(&speaker).lock().shows_cover = false;
    let (worker, _) = worker_for(&fake, &speaker, with(&coded));
    assert_eq!(loads(&speaker)[0].cover, None, "it shows none");
    worker.stop();
    let device = fake.add("Another TV", Shows::Video);
    let words = Arc::from(&b"not a picture"[..]);
    let (worker, _) = worker_for(&fake, &device, with(&words));
    assert_eq!(loads(&device)[0].cover, None, "not a picture");
    worker.stop();
}

/// Served again, as when its picture is turned off, the media is still
/// what it was said to be.
#[test]
fn media_served_again_keeps_its_tags() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, _) = worker(&fake, &device);
    let reload = Command::Reload {
        video: Pick::Off,
        audio: Pick::Best,
        loudness: None,
        start: 1.0,
        autoplay: true,
    };
    worker.apply(reload).unwrap();
    let tags: Vec<Tags> = calls(&fake, &device)
        .into_iter()
        .filter_map(|call| match call {
            Call::Load(load) => Some(load.tags),
            _ => None,
        })
        .collect();
    assert_eq!(tags, [Tags::titled("clip.mp4"), Tags::titled("clip.mp4")]);
    worker.stop();
}

/// A device saying it's at a time no media is, or plays media longer than
/// any is, is taken to be at its start, saying nothing of how long it is.
#[test]
fn a_device_saying_a_time_no_media_has_is_taken_to_say_none() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let heard = |position: f64, duration: Option<f64>| {
        let (mut worker, shared) = worker(&fake, &device);
        fake.screen(&device).lock().status = Status {
            state: State::Paused,
            position: Seconds(position),
            at: None,
            duration: duration.map(Seconds),
            loaded: None,
            speed: 1.0,
        };
        worker.serve_once(vec![(0, Command::Pause)], Instant::now);
        let (status, _) = shared.lock().status.expect("the device heard");
        (status.position.0, status.duration.map(|d| d.0))
    };
    assert_eq!(heard(12.5, Some(3600.0)), (12.5, Some(3600.0)));
    assert_eq!(heard(1.7e9, None), (1.7e9, None), "live, where it says");
    assert_eq!(heard(f64::INFINITY, Some(1e300)), (0.0, None));
    assert_eq!(heard(f64::NAN, Some(f64::INFINITY)), (0.0, None));
    assert_eq!(heard(-1e300, Some(f64::NAN)), (0.0, None));
    assert_eq!(heard(1e19, Some(-5.0)), (0.0, None));
}

/// The clip cast to `device`, as the link's task casts it, and what the
/// task tells the block.
pub(super) fn worker(fake: &FakeTarget, device: &Device) -> (Worker, Arc<Mutex<Shared>>) {
    worker_for(fake, device, request())
}

/// `request` cast to `device`, as the link's task casts it, and what the
/// task tells the block.
pub(super) fn worker_for(
    fake: &FakeTarget,
    device: &Device,
    request: Request,
) -> (Worker, Arc<Mutex<Shared>>) {
    worker_in(&Arc::default(), fake, device, request)
}

/// `worker_for`, its casts in `served`.
fn worker_in(
    served: &Arc<Mutex<Served>>,
    fake: &FakeTarget,
    device: &Device,
    request: Request,
) -> (Worker, Arc<Mutex<Shared>>) {
    let shared = connecting();
    let worker = Worker::start(
        fake,
        device,
        (server_of(served), Arc::default()),
        request,
        Arc::clone(&shared),
    );
    (worker.unwrap(), shared)
}

/// What the link's task tells the block, as it starts.
fn connecting() -> Arc<Mutex<Shared>> {
    Arc::new(Mutex::new(Shared {
        phase: Phase::Connecting,
        file: 0,
        went_on_to: None,
        takes_next: false,
        status: None,
        moving: false,
        done: 0,
        duration: None,
        failure: None,
        passing_on: false,
    }))
}

/// A link let go of as its cast is made has the device play nothing.
#[test]
fn a_link_let_go_of_as_its_cast_is_made_has_the_device_play_nothing() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let served = Arc::default();
    let cancel = Arc::new(AtomicBool::new(false));
    let server = (server_of(&served), Arc::clone(&cancel));
    let worker = Worker::made(&fake, &device, server, request(), connecting()).unwrap();
    assert_eq!(served.lock().casts().len(), 1);
    cancel.store(true, Ordering::Relaxed);
    assert!(worker.begin(&device).is_err());
    assert!(loaded_from(&fake, &device).is_empty(), "told to play it");
    assert!(served.lock().casts().is_empty(), "still served");
}

/// The clip to cast, from the start, playing.
pub(super) fn request() -> Request {
    Request {
        source: Source::File(fixture("clip.mp4")),
        tags: Tags::titled("clip.mp4"),
        cover: None,
        video: Pick::Best,
        audio: Pick::Best,
        subtitles: None,
        start: 0.0,
        autoplay: true,
        volume: 1.0,
        muted: false,
        looping: false,
        speed: 1.0,
        picture_here: false,
        changes: Changes::default(),
        cast_id: String::new(),
        resources: Resources::default(),
    }
}

/// Where the casts of `served` are listened for, by their URLs.
fn listened_at(served: &Mutex<Served>) -> Vec<SocketAddr> {
    let casts = served.lock().casts();
    let host = |cast: &Cast| {
        let url = cast.url();
        let rest = url.split_once("://")?.1;
        rest.split('/').next()?.parse().ok()
    };
    casts.iter().filter_map(host).collect()
}

/// A link casting the clip to `device`, its task on the test's executor,
/// which runs it as the test runs what's ready, by the test's time, and its
/// casts in `served`.
fn linked(
    cx: &TestAppContext,
    fake: &FakeTarget,
    device: &Device,
    served: &Arc<Mutex<Served>>,
) -> Link {
    linked_after(&mut Ends::default(), cx, fake, device, served)
}

/// `linked`, after the links in `ends`.
fn linked_after(
    ends: &mut Ends,
    cx: &TestAppContext,
    fake: &FakeTarget,
    device: &Device,
    served: &Arc<Mutex<Served>>,
) -> Link {
    let (target, server) = (Arc::new(fake.clone()), server_of(served));
    let executor = cx.executor();
    Link::start(target, device.clone(), server, request(), ends, &executor)
}

/// What `device` was told, in order.
fn calls(fake: &FakeTarget, device: &Device) -> Vec<Call> {
    fake.screen(device).lock().calls.clone()
}

/// The link does what it's told as it's told, with no time gone by. It
/// asks the device what it's doing each poll of the test's time, and moves
/// it on, playing, by that time since it was heard: here, when asked.
#[gpui::test]
fn a_link_does_what_its_told_at_once_and_asks_the_device_each_poll(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let mut link = linked(cx, &fake, &device, &Arc::default());
    cx.run_until_parked();
    assert_eq!(loaded_from(&fake, &device), [0.0]);
    link.seek(Seconds(0.25));
    cx.run_until_parked();
    assert_eq!(calls(&fake, &device).last(), Some(&Call::Seek(0.25)));
    assert_eq!(link.position(), 0.25);

    // The clip is 2 s long.
    fake.screen(&device).lock().status.position = Seconds(0.5);
    cx.run_until_parked();
    assert_eq!(link.position(), 0.25, "not asked before the poll");
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    assert!(link.is_moving());
    assert_eq!(link.position(), 0.5);
    cx.executor().advance_clock(STATUS_POLL / 2);
    cx.run_until_parked();
    assert_eq!(link.position(), 0.75, "moved on till the next poll");

    cx.executor().block_test(link.stop().expect("its task"));
    assert_eq!(calls(&fake, &device).last(), Some(&Call::Stop));
}

/// What a device loaded is ahead of where it is: told to go before that,
/// or past it, nothing is till it says so there; within it, or told
/// anything else, it stays.
#[gpui::test]
fn a_device_is_loaded_ahead_of_where_it_is_till_told_to_go_elsewhere(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let mut link = linked(cx, &fake, &device, &Arc::default());
    let says = |position: f64, loaded: Option<f64>, cx: &mut TestAppContext| {
        cx.run_until_parked();
        let screen = fake.screen(&device);
        let status = Status {
            position: Seconds(position),
            loaded: loaded.map(Seconds),
            ..screen.lock().status
        };
        screen.lock().status = status;
        cx.executor().advance_clock(STATUS_POLL);
        cx.run_until_parked();
    };
    assert_eq!(link.loaded(), None, "nothing said");
    link.pause();
    says(0.5, None, cx);
    assert_eq!(link.loaded(), None, "it doesn't say");
    says(0.5, Some(1.5), cx);
    assert_eq!(link.loaded(), Some(1.5));

    link.set_volume(0.5, false);
    assert_eq!(link.loaded(), Some(1.5), "turned down");
    link.seek(Seconds(1.0));
    assert_eq!(link.loaded(), Some(1.5), "within it");
    link.seek(Seconds(1.75));
    assert_eq!(link.loaded(), None, "past it");
    link.seek(Seconds(0.25));
    assert_eq!(link.loaded(), None, "before it");
    says(0.25, Some(0.75), cx);
    assert_eq!(link.loaded(), Some(0.75));

    says(0.5, Some(0.5), cx);
    assert_eq!(link.loaded(), None, "run dry");
    for unreasonable in [f64::NAN, f64::INFINITY, -1.0, 1e300] {
        says(0.5, Some(unreasonable), cx);
        assert_eq!(link.loaded(), None, "{unreasonable}");
    }
    cx.executor().block_test(link.stop().expect("its task"));
}

/// A device loading what it was given plays where it was asked to, once
/// it can: told to pause, it doesn't play, as a TV never ready to play
/// doesn't; told to play, it does.
#[gpui::test]
fn a_device_loading_plays_where_it_was_asked_to(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let mut link = linked(cx, &fake, &device, &Arc::default());
    // Once it has done what it was told, it says `state` at the next poll.
    let says = |state, cx: &mut TestAppContext| {
        cx.run_until_parked();
        fake.screen(&device).lock().status.state = state;
        cx.executor().advance_clock(STATUS_POLL);
        cx.run_until_parked();
    };
    link.pause();
    says(State::Buffering, cx);
    assert!(!link.is_playing(), "paused");
    link.play();
    says(State::Buffering, cx);
    assert!(link.is_playing(), "played");
    assert!(!link.is_moving(), "not yet");
    // Said to play, it plays, whatever it was asked.
    link.pause();
    says(State::Playing, cx);
    assert!(link.is_playing(), "played from the TV");
    cx.executor().block_test(link.stop().expect("its task"));
}

/// A device playing on that says it's a little behind where it's shown
/// moving on is late in saying so: where it's shown doesn't go back, and
/// moves on from there.
#[gpui::test]
fn a_device_late_in_saying_where_it_plays_is_not_shown_going_back(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let mut link = linked(cx, &fake, &device, &Arc::default());
    cx.run_until_parked();
    link.seek(Seconds(0.25));
    cx.run_until_parked();
    fake.screen(&device).lock().status.position = Seconds(0.5);
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    assert_eq!(link.position(), 0.5);
    // Shown at 1 s by the next poll, it says 0.75 s.
    fake.screen(&device).lock().status.position = Seconds(0.75);
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    assert_eq!(link.position(), 1.0);
    cx.executor().advance_clock(STATUS_POLL / 2);
    cx.run_until_parked();
    assert_eq!(link.position(), 1.25);
    cx.executor().block_test(link.stop().expect("its task"));
}

/// A link says a change after each round, so a test waiting for what the
/// device says looks again then.
#[gpui::test]
fn a_link_says_a_change_after_each_round(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let link = linked(cx, &fake, &device, &Arc::default());
    cx.run_until_parked();
    let seen = crate::testing::changes_here();
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    assert!(crate::testing::changes_here() > seen);
    cx.executor().block_test(link.stop().expect("its task"));
}

/// A link that can't start says a change as it gives up, so a test
/// waiting for it to fail looks again then.
#[gpui::test]
fn a_link_that_cant_start_says_a_change_as_it_gives_up(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    fake.remove(&device);
    let link = linked(cx, &fake, &device, &Arc::default());
    let seen = crate::testing::changes_here();
    cx.run_until_parked();
    assert!(matches!(link.phase(), Phase::Over(_)), "{:?}", link.phase());
    assert!(crate::testing::changes_here() > seen);
}

/// Without a test's hooks, a link runs on a thread of its own named for
/// its device, with a task that ends with it. It goes by the system's
/// time, whatever the executor's says, and a device heard at a time was
/// heard then.
#[gpui::test]
fn without_a_tests_hooks_a_link_runs_on_its_own_thread_by_the_systems_time(
    cx: &mut gpui::TestAppContext,
) {
    assert_eq!(size_of::<Unhooked>(), 0);
    let executor = cx.executor();
    executor.advance_clock(Duration::from_secs(3600));
    let before = Instant::now();
    let now = <Unhooked as Hooks>::now(&executor);
    let after = Instant::now();
    assert!(before <= now && now <= after, "not the executor's");
    let at = before - Duration::from_secs(5);
    let later = now + Duration::from_secs(60);
    assert_eq!(Hooks::heard_at(&mut Unhooked, at, later), at);

    let (sent, ran_on) = std::sync::mpsc::channel();
    let task = <Unhooked as Hooks>::apart("cast to TV".into(), &executor, async move {
        let name = std::thread::current().name().map(str::to_owned);
        sent.send(name).unwrap();
    })
    .unwrap();
    assert_eq!(ran_on.recv().unwrap().as_deref(), Some("cast to TV"));
    // Its thread may not have ended yet: the task waits for it.
    executor.allow_parking();
    executor.block_test(task);
}

/// When a device says it heard where it was, by the system's time, is
/// now on the test's time, the first time it says so; said again, it
/// stays where it was, however late; said anew, it's then.
#[test]
fn when_a_device_heard_is_now_on_the_tests_time_the_first_time_it_says_so() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, _) = worker(&fake, &device);
    let now = Instant::now() + Duration::from_secs(3600);
    let heard = Instant::now();
    assert_eq!(worker.hooks.heard_at(heard, now), now);
    let later = now + Duration::from_secs(5);
    assert_eq!(worker.hooks.heard_at(heard, later), now, "moved");
    let anew = heard + Duration::from_secs(1);
    assert_eq!(worker.hooks.heard_at(anew, later), later);
}

/// When a device says when it heard where it was, the link keeps it on
/// the time it goes by, a test's, however far the test moved that time
/// from the system's.
#[test]
fn when_a_device_says_it_heard_is_kept_on_the_links_time() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, shared) = worker(&fake, &device);
    let heard = Instant::now();
    fake.screen(&device).lock().status.at = Some(heard);
    let now = heard + Duration::from_secs(3600);
    assert_eq!(worker.serve_once(Vec::new(), move || now), Round::Going);
    let (_, at) = shared.lock().status.expect("heard");
    assert_eq!(at, now, "on the system's time");
}

/// What a device says is heard as it answers, not as the round began:
/// an answer that takes a while says where it was by then.
#[test]
fn what_a_device_says_is_heard_as_it_answers() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, shared) = worker(&fake, &device);
    let start = Instant::now();
    // A second goes by each time it's asked.
    let clock = || start + Duration::from_secs(u64::from(fake.screen(&device).lock().asked));
    let asked = fake.screen(&device).lock().asked;
    assert_eq!(worker.serve_once(Vec::new(), clock), Round::Going);
    let (_, at) = shared.lock().status.expect("heard");
    assert_eq!(at, start + Duration::from_secs(u64::from(asked + 1)));
}

/// Where a device playing on is taken to be, round by round: where it was
/// shown moving on from, while it says it's behind that by no more than
/// `LATE`, late in saying so; where it says, once it's ahead, or further
/// behind, or not playing.
#[test]
fn a_device_playing_on_is_taken_to_be_late_by_no_more_than_late() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, shared) = worker(&fake, &device);
    let start = Instant::now();
    // Where it's taken to be, and since when, once it says it's at
    // `position` `after` seconds.
    let mut says = |state, position: f64, after: f64| {
        fake.screen(&device).lock().status = Status {
            state,
            position: Seconds(position),
            at: None,
            duration: Some(Seconds(3600.0)),
            loaded: None,
            speed: 1.0,
        };
        let heard = start + Duration::from_secs_f64(after);
        worker.serve_once(Vec::new(), move || heard);
        let (status, at) = shared.lock().status.expect("heard");
        (status.position.0, at.duration_since(start).as_secs_f64())
    };
    assert_eq!(says(State::Playing, 10.0, 0.0), (10.0, 0.0));
    // Not yet seen moving, it's where it says.
    assert_eq!(says(State::Playing, 10.25, 0.5), (10.25, 0.5), "moving");
    assert_eq!(says(State::Playing, 10.5, 1.0), (10.25, 0.5), "late");
    assert_eq!(says(State::Playing, 11.75, 1.5), (11.75, 1.5), "ahead");
    assert_eq!(
        says(State::Playing, 10.125, 2.0),
        (11.75, 1.5),
        "2 s late, and a while to come"
    );
    assert_eq!(
        says(State::Playing, 10.25, 2.5),
        (11.75, 1.5),
        "as late as can be"
    );
    assert_eq!(says(State::Playing, 10.5, 3.0), (10.5, 3.0), "fell behind");
    assert_eq!(says(State::Paused, 10.25, 3.5), (10.25, 3.5), "paused");
}

/// What the block asks between two rounds is done in one: seeks in a row
/// as the last of them.
#[gpui::test]
fn what_is_asked_between_rounds_is_done_in_one(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let mut link = linked(cx, &fake, &device, &Arc::default());
    // Within the clip's 2 s.
    for time in [0.5, 1.0, 1.5] {
        link.seek(Seconds(time));
    }
    link.pause();
    cx.run_until_parked();
    let told = &calls(&fake, &device)[1..];
    assert_eq!(told, [Call::Seek(1.5), Call::Pause]);
    assert_eq!(link.position(), 1.5);
    assert!(!link.is_playing());
}

/// A device that goes away ends the cast at the next poll, which is the
/// last: it's asked nothing more, nor stopped, and its cast is no longer
/// served.
#[gpui::test]
fn a_device_gone_ends_the_cast_at_the_next_poll(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let served = Arc::default();
    let link = linked(cx, &fake, &device, &served);
    cx.run_until_parked();
    assert!(
        matches!(link.phase(), Phase::On { .. }),
        "{:?}",
        link.phase()
    );
    fake.screen(&device).lock().gone = true;
    cx.run_until_parked();
    assert!(
        matches!(link.phase(), Phase::On { .. }),
        "not before the poll"
    );
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    assert_eq!(link.phase(), Phase::Over(Error::Gone));
    assert!(served.lock().casts().is_empty(), "still served");

    fake.screen(&device).lock().gone = false;
    let told = calls(&fake, &device);
    cx.executor().block_test(link.stop().expect("its task"));
    assert_eq!(calls(&fake, &device), told, "told more once gone");
}

/// A link's stream server listens while the link casts, and stops once it's
/// let go of.
#[gpui::test]
fn the_stream_server_listens_only_while_a_link_casts(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let served = Arc::default();
    let link = linked(cx, &fake, &device, &served);
    assert_eq!(listened_at(&served), [], "before its task runs");
    cx.run_until_parked();
    assert_eq!(loaded_from(&fake, &device), [0.0]);
    let [at] = listened_at(&served)[..] else {
        panic!("{:?}", listened_at(&served));
    };
    assert!(TcpStream::connect(at).is_ok(), "while it casts");
    cx.executor().block_test(link.stop().expect("its task"));
    assert!(TcpStream::connect(at).is_err(), "once it's let go of");
    assert!(served.lock().casts().is_empty());
}

/// Links that cast at once each serve their own device: one that ends takes
/// its cast alone with it, and the other's goes on where it was.
#[gpui::test]
fn a_link_that_ends_leaves_the_casts_of_the_others(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let served = Arc::default();
    let links = ["Den", "Attic"].map(|name| {
        let device = fake.add(name, Shows::Video);
        let link = linked(cx, &fake, &device, &served);
        cx.run_until_parked();
        link
    });
    let both = listened_at(&served);
    assert_eq!(both.len(), 2);
    assert_ne!(both[0], both[1], "each has a port of its own");
    let [ended, going] = links;
    cx.executor().block_test(ended.stop().expect("its task"));
    let [left] = listened_at(&served)[..] else {
        panic!("{:?}", listened_at(&served));
    };
    assert!(both.contains(&left));
    for at in both {
        assert_eq!(TcpStream::connect(at).is_ok(), at == left, "{at}");
    }
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    assert!(matches!(going.phase(), Phase::On { .. }), "it goes on");
    cx.executor().block_test(going.stop().expect("its task"));
    assert_eq!(served.lock().load(), stream_server::Load::default());
}

/// A link let go of before its task has made its cast has the device play
/// nothing, and serves nothing.
#[gpui::test]
fn a_link_let_go_of_before_its_cast_is_made_has_the_device_play_nothing(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let served = Arc::default();
    drop(linked(cx, &fake, &device, &served));
    cx.run_until_parked();
    assert!(loaded_from(&fake, &device).is_empty(), "told to play it");
    assert!(served.lock().casts().is_empty(), "served");
}

/// Media far away, read to cast it, isn't read on once the link goes: it
/// was told to stop, and didn't give up on its own.
#[test]
fn a_link_let_go_of_while_its_media_is_read_stops_reading_it() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    // A host that takes the request and sends nothing back.
    let host = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/recording.ts", host.local_addr().unwrap());
    let request = Request {
        source: Source::Stream {
            url,
            certificate: None,
            live: false,
        },
        ..request()
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let reading = {
        let served = (server_of(&Arc::default()), Arc::clone(&cancel));
        thread::spawn(
            move || match Worker::made(&fake, &device, served, request, connecting()) {
                Ok(_) => panic!("made with nothing read"),
                Err(err) => err,
            },
        )
    };
    let _held = host.accept().unwrap();
    cancel.store(true, Ordering::Relaxed);
    let Error::Failed(why) = reading.join().unwrap() else {
        panic!("not a failure")
    };
    assert!(why.contains("Immediate exit requested"), "{why}");
}

/// Where each time `device` was told to load the media had it start.
pub(super) fn loaded_from(fake: &FakeTarget, device: &Device) -> Vec<f64> {
    let screen = fake.screen(device);
    let calls = &screen.lock().calls;
    calls
        .iter()
        .filter_map(|call| match call {
            Call::Load(load) => Some(load.start),
            _ => None,
        })
        .collect()
}

/// The block asking for `changes`, from 1 s, playing.
pub(super) fn changes(changes: Changes) -> Command {
    Command::Changes {
        changes,
        start: 1.0,
        autoplay: true,
    }
}

/// A device that plays the media itself is sent the file as it is, told
/// which tracks, subtitles and changes to play it with, and told of each
/// other one as it comes: nothing is served again, and what's as it was
/// isn't told.
#[test]
fn a_player_is_told_how_to_play_the_file_as_it_is_and_of_each_change() {
    let fake = FakeTarget::default();
    let device = fake.add("Plays", Shows::Video);
    fake.screen(&device).lock().profile = Profile {
        video: vec![VideoCodec::H264],
        ..Profile::player()
    };
    let delayed = Changes {
        audio_delay: 0.5,
        ..Changes::default()
    };
    let request = Request {
        source: Source::File(fixture("clip-subs.mkv")),
        audio: Pick::Stream(1),
        changes: delayed,
        ..request()
    };
    let served = Arc::default();
    let (mut worker, shared) = worker_in(&served, &fake, &device, request);
    let mut played = Played {
        video: Pick::Best,
        audio: Pick::Stream(1),
        subtitles: None,
        changes: delayed,
        speed: 1.0,
    };
    let told = |fake: &FakeTarget| calls(fake, &device);
    let Call::Load(load) = &told(&fake)[0] else {
        panic!("{:?}", told(&fake));
    };
    assert_eq!(load.played.as_deref(), Some(&played));
    assert_eq!(load.subtitles, None);
    assert_eq!(load.url, worker.item.cast.url());
    assert_eq!(worker.item.cast.plan().delivery, Delivery::File);
    assert!(matches!(
        &shared.lock().phase,
        Phase::On {
            serves,
            draws_subtitles: true,
            adjusts_picture: true,
            deblocks: true,
            debands: true,
            delays_sound: true,
            changes_sound: true,
            skips_silence: true,
        } if serves == "as is"
    ));

    let reload = |video, audio| Command::Reload {
        video,
        audio,
        loudness: None,
        start: 1.0,
        autoplay: true,
    };
    worker.apply(reload(Pick::Off, Pick::Stream(1))).unwrap();
    played.video = Pick::Off;
    assert_eq!(
        told(&fake).last(),
        Some(&Call::Played(Box::new(played.clone())))
    );
    worker.apply(changes(delayed)).unwrap();
    worker.apply(reload(Pick::Off, Pick::Stream(1))).unwrap();
    assert_eq!(told(&fake).len(), 2, "told what's as it was");

    let other = Changes {
        subtitle_delay: -1.0,
        effects: Effects {
            night_mode: true,
            skip_silence: true,
            ..Effects::default()
        },
        loudness: as_loud_as(-20.0),
        ..delayed
    };
    worker.apply(changes(other)).unwrap();
    played.changes = other;
    assert_eq!(
        told(&fake).last(),
        Some(&Call::Played(Box::new(played.clone())))
    );

    let track = SubtitleChoice {
        source: SubtitleSource::Track(2),
        language: None,
        name: "Track 1".into(),
        style: SubtitleStyle::default(),
        text: None,
    };
    worker
        .apply(Command::Subtitles {
            subtitles: Some(Box::new(track)),
            start: 1.0,
            autoplay: true,
        })
        .unwrap();
    played.subtitles = Some(PlayedSubtitles::Stream {
        index: 2,
        forced: false,
    });
    assert_eq!(told(&fake).last(), Some(&Call::Played(Box::new(played))));
    assert_eq!(loaded_from(&fake, &device), [0.0], "loaded again");
    assert_eq!(served.lock().casts().len(), 1, "served again");
}

/// A subtitle file beside the video goes to a device that plays the media
/// itself as it is, served beside it, and so do a VobSub's pictures and
/// a forced picture subtitle's.
#[test]
fn a_subtitle_file_goes_to_a_player_as_it_is() {
    let fake = FakeTarget::default();
    let device = fake.add("Plays", Shows::Video);
    fake.screen(&device).lock().profile = Profile::player();
    let srt = fixture("clip.srt");
    let request = Request {
        subtitles: Some(SubtitleChoice {
            source: SubtitleSource::File {
                path: srt.clone(),
                stream: 0,
                encoding: None,
                class: Some("ENCC".into()),
            },
            language: None,
            name: "clip.srt".into(),
            style: SubtitleStyle::default(),
            text: None,
        }),
        ..request()
    };
    let (mut worker, _) = worker_for(&fake, &device, request);
    let Some(Played {
        subtitles:
            Some(PlayedSubtitles::File {
                url,
                certificate,
                stream: 0,
                forced: false,
                class: Some(class),
            }),
        ..
    }) = worker.item.load.played.as_deref().cloned()
    else {
        panic!("{:?}", worker.item.load.played);
    };
    assert_eq!(class, "ENCC");
    assert!(url.ends_with(".srt"), "{url}");
    // It shows the file itself: none are served for it.
    assert!(
        worker.item.load.subtitles.is_none(),
        "{:?}",
        worker.item.load.subtitles
    );
    let body = crate::cast::tests::get_proven(&url, certificate.as_deref());
    assert_eq!(body, std::fs::read(&srt).unwrap());

    let pictures = SubtitleChoice {
        source: SubtitleSource::Bitmaps {
            path: srt.clone(),
            stream: 0,
            forced: true,
        },
        language: None,
        name: "Pictures".into(),
        style: SubtitleStyle::default(),
        text: None,
    };
    worker
        .apply(Command::Subtitles {
            subtitles: Some(Box::new(pictures)),
            start: 0.0,
            autoplay: true,
        })
        .unwrap();
    let shown = worker.item.load.played.as_ref().unwrap().subtitles.clone();
    let again = Some(PlayedSubtitles::File {
        url,
        certificate,
        stream: 0,
        forced: true,
        class: None,
    });
    assert_eq!(shown, again);
    for (source, forced) in [
        (SubtitleSource::Forced(2), true),
        (SubtitleSource::Track(2), false),
    ] {
        let stream = SubtitleChoice {
            source,
            language: None,
            name: "Track 1".into(),
            style: SubtitleStyle::default(),
            text: None,
        };
        worker
            .apply(Command::Subtitles {
                subtitles: Some(Box::new(stream)),
                start: 0.0,
                autoplay: true,
            })
            .unwrap();
        let shown = worker.item.load.played.as_ref().unwrap().subtitles.clone();
        assert_eq!(shown, Some(PlayedSubtitles::Stream { index: 2, forced }));
    }
    worker
        .apply(Command::Subtitles {
            subtitles: None,
            start: 0.0,
            autoplay: true,
        })
        .unwrap();
    assert_eq!(worker.item.load.played.unwrap().subtitles, None);
}

/// The clip, sent as it is, is served again from where it was to delay
/// its sound or subtitles; asked for what it's served with already, it's
/// left as it is.
#[test]
fn serves_the_media_again_for_other_delays() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, shared) = worker(&fake, &device);
    worker.apply(changes(Changes::default())).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0], "as it was");

    let delayed = Changes {
        audio_delay: 0.5,
        ..Changes::default()
    };
    worker.apply(changes(delayed)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0]);
    assert_eq!(worker.item.cast.plan().audio_delay, 0.5);
    assert!(matches!(
        shared.lock().phase,
        Phase::On {
            delays_sound: true,
            adjusts_picture: false,
            ..
        }
    ));
    worker.apply(changes(delayed)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0], "delayed already");

    worker
        .apply(changes(Changes {
            subtitle_delay: -2.0,
            ..delayed
        }))
        .unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0, 1.0]);
    assert_eq!(worker.item.cast.request().subtitle_delay, -2.0);

    // Subtitles sped up are served again so.
    let sped = Changes {
        subtitle_delay: -2.0,
        subtitle_speed: 25.0 / (24000.0 / 1001.0),
        ..delayed
    };
    worker.apply(changes(sped)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0, 1.0, 1.0]);
    assert_eq!(
        worker.item.cast.request().subtitle_speed,
        sped.subtitle_speed
    );
    worker.apply(changes(sped)).unwrap();
    assert_eq!(
        loaded_from(&fake, &device),
        [0.0, 1.0, 1.0, 1.0],
        "sped already"
    );
}

fn night_mode() -> Effects {
    Effects {
        night_mode: true,
        ..Effects::default()
    }
}

fn as_loud_as(loudness: f32) -> Option<Measured> {
    Some(Measured { track: 1, loudness })
}

/// The media is served again to change its sound, but not for an effect that
/// changes nothing in it, or that the server can't do.
#[test]
fn serves_the_media_again_for_other_sound_effects() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, shared) = worker(&fake, &device);
    let changed = |shared: &Mutex<Shared>| match shared.lock().phase {
        Phase::On {
            changes_sound,
            skips_silence,
            ..
        } => (changes_sound, skips_silence),
        _ => panic!("not on"),
    };
    assert_eq!(changed(&shared), (false, false));
    let as_loud = Effects {
        same_loudness: true,
        skip_silence: true,
        ..Effects::default()
    };
    let mut asked = Changes {
        effects: as_loud,
        ..Changes::default()
    };
    let mut loads = 1;
    for (effects, loudness, again) in [
        (as_loud, None, false),
        // As loud as all others are.
        (as_loud, as_loud_as(-18.0), false),
        (as_loud, as_loud_as(-10.0), true),
        (as_loud, as_loud_as(-10.0), false),
        (night_mode(), as_loud_as(-10.0), true),
        // It matters no more.
        (night_mode(), as_loud_as(-20.0), false),
    ] {
        asked = Changes {
            effects,
            loudness,
            ..asked
        };
        worker.apply(changes(asked)).unwrap();
        loads += usize::from(again);
        let from = loaded_from(&fake, &device);
        assert_eq!(from.len(), loads, "{effects:?} at {loudness:?}");
        assert_eq!(worker.item.request.effects, effects);
        let plan = worker.item.cast.plan();
        assert_eq!(changed(&shared), (plan.effects.is_some(), false));
        assert_eq!(plan.effects.is_some(), loads > 1);
    }
    worker.apply(changes(Changes::default())).unwrap();
    assert_eq!(loaded_from(&fake, &device).len(), loads + 1);
    assert_eq!(changed(&shared), (false, false));
}

/// Another track is as loud as that one is, from the first.
#[test]
fn another_track_goes_with_its_own_loudness() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let request = Request {
        changes: Changes {
            effects: Effects {
                same_loudness: true,
                ..Effects::default()
            },
            loudness: as_loud_as(-10.0),
            ..Changes::default()
        },
        ..request()
    };
    let (mut worker, _) = worker_for(&fake, &device, request);
    let gain = |worker: &Worker| {
        let effects = worker.item.cast.plan().effects;
        effects.map(|effects| 20.0 * effects.shape.loudness.log10())
    };
    assert!((gain(&worker).unwrap() + 8.0).abs() < 0.01);
    for (loudness, turned) in [(as_loud_as(-24.0), Some(6.0)), (None, None)] {
        let reload = Command::Reload {
            video: Pick::Best,
            audio: Pick::Best,
            loudness,
            start: 1.0,
            autoplay: true,
        };
        worker.apply(reload).unwrap();
        match (gain(&worker), turned) {
            (Some(gain), Some(turned)) => assert!((gain - turned).abs() < 0.01, "{gain} dB"),
            (gain, turned) => assert_eq!(gain, turned),
        }
    }
    assert_eq!(loaded_from(&fake, &device), [0.0, 1.0, 1.0]);
}

/// A device that plays the media itself is told how loud the track is with
/// the track.
#[test]
fn a_player_is_told_the_loudness_of_another_track() {
    let fake = FakeTarget::default();
    let device = fake.add("Plays", Shows::Video);
    fake.screen(&device).lock().profile = Profile::player();
    let (mut worker, _) = worker(&fake, &device);
    let reload = Command::Reload {
        video: Pick::Best,
        audio: Pick::Stream(1),
        loudness: as_loud_as(-24.0),
        start: 1.0,
        autoplay: true,
    };
    worker.apply(reload).unwrap();
    let calls = calls(&fake, &device);
    let [Call::Load(_), Call::Played(played)] = &calls[..] else {
        panic!("{calls:?}");
    };
    assert_eq!(played.audio, Pick::Stream(1));
    assert_eq!(played.changes.loudness, as_loud_as(-24.0));
}

/// An Apple TV 4K, as AirPlay says: Dolby Vision profiles 5 and 8, in
/// fragmented MP4.
pub(super) fn apple_tv_4k() -> Profile {
    Profile {
        files: Vec::new(),
        hls: Some(Segments::Fmp4),
        video: vec![VideoCodec::H264, VideoCodec::Hevc],
        max_size: Some(UHD),
        max_bit_depth: 10,
        hdr: vec![Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision],
        dolby_vision: Some(vec![5, 8]),
        ..Profile::default()
    }
}

/// The block's HDR gamma alone, for a device to do.
pub(super) fn gamma_alone() -> Changes {
    Changes {
        adjustments: Some(Adjustments {
            gamma: 1.15,
            ..Adjustments::default()
        }),
        ..Changes::default()
    }
}

/// `video` cast to `device`, an Apple TV 4K, the block's HDR gamma alone
/// asked of it.
pub(super) fn cast_bent(
    fake: &FakeTarget,
    device: &Device,
    video: PathBuf,
) -> (Worker, Arc<Mutex<Shared>>) {
    fake.screen(device).lock().profile = apple_tv_4k();
    let request = Request {
        source: Source::File(video),
        changes: gamma_alone(),
        ..request()
    };
    worker_for(fake, device, request)
}

/// A device that takes only files gets the media as it is: asked to
/// adjust its picture or delay its sound, it's left so, what was asked
/// kept for when it's served again.
#[test]
fn leaves_media_it_cant_change_as_it_is() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    fake.screen(&device).lock().profile = Profile {
        hls: None,
        ..Profile::default()
    };
    let (mut worker, shared) = worker(&fake, &device);
    let asked = Changes {
        audio_delay: 0.5,
        subtitle_delay: 0.0,
        subtitle_speed: 1.0,
        adjustments: Some(Adjustments {
            turns: 1,
            ..Adjustments::default()
        }),
        picture: Default::default(),
        tone: ToneMapping::default(),
        filters: filters::Filters {
            deinterlace: true,
            deblock: filters::Deblock::Light,
            deband: filters::Deband::Light,
        },
        effects: night_mode(),
        loudness: as_loud_as(-20.0),
    };
    worker.apply(changes(asked)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0]);
    assert!(matches!(
        shared.lock().phase,
        Phase::On {
            delays_sound: false,
            adjusts_picture: false,
            deblocks: false,
            debands: false,
            changes_sound: false,
            skips_silence: false,
            ..
        }
    ));
    assert_eq!(worker.item.request.audio_delay, 0.5);
    assert_eq!(worker.item.request.effects, asked.effects);
    assert_eq!(worker.item.request.loudness, Some(-20.0));
    assert_eq!(worker.item.request.adjustments, asked.adjustments);
    assert_eq!(worker.item.request.filters, asked.filters);
    assert_eq!(worker.item.cast.plan().filters, filters::Filters::default());
}

/// Media with no HDR fitted to SDR has nothing to tone map: asked to by
/// another curve, it's left as it is, what was asked kept.
#[test]
fn leaves_media_without_hdr_to_fit_as_it_is_for_another_tone_curve() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, _) = worker(&fake, &device);
    let asked = Changes {
        tone: ToneMapping {
            own: false,
            curve: ToneCurve::Reinhard,
        },
        ..Changes::default()
    };
    worker.apply(changes(asked)).unwrap();
    assert_eq!(loaded_from(&fake, &device), [0.0]);
    assert_eq!(worker.item.request.tone, asked.tone);
}

#[test]
fn a_player_shows_hdr_only_where_its_screen_does() {
    let video = |hdr| VideoInfo {
        codec: VideoCodec::Hevc,
        width: 3840,
        height: 2160,
        bit_depth: 10,
        frame_rate: None,
        hdr,
        base_hdr: hdr,
        ipt: false,
        dolby_vision: None,
        picture: false,
        layer_only: false,
        enhanced: false,
        own: stream_server::Adjustments::default(),
        container_aspect: false,
        interlaced: false,
        in_band: false,
    };
    let screen = |hdr: &[Hdr]| Profile {
        hdr: hdr.to_vec(),
        ..Profile::player()
    };
    assert!(shows_hdr(&video(None), &screen(&[])));
    for (hdr, shown) in [
        (Hdr::Hlg, Hdr::Hlg),
        (Hdr::Hdr10, Hdr::Hdr10),
        (Hdr::DolbyVision, Hdr::Hdr10),
    ] {
        assert!(shows_hdr(&video(Some(hdr)), &screen(&[shown])), "{hdr:?}");
        assert!(!shows_hdr(&video(Some(hdr)), &screen(&[])), "{hdr:?}");
    }
    assert!(!shows_hdr(&video(Some(Hdr::Hlg)), &screen(&[Hdr::Hdr10])));
    assert!(!shows_hdr(&video(Some(Hdr::Hdr10)), &screen(&[Hdr::Hlg])));
}

/// Of speeds asked for in a row, only the last is told, as it says all
/// there is to it; each frame step is told, as each steps a frame.
#[test]
fn keeps_only_the_last_speed_asked_for_and_every_step() {
    let step = |forward| Command::Step { forward };
    let kept = coalesce(vec![
        Command::Speed(1.5),
        step(true),
        Command::Speed(2.0),
        step(true),
        step(false),
    ]);
    let said: Vec<String> = kept
        .iter()
        .map(|command| match command {
            Command::Speed(speed) => format!("speed {speed}"),
            Command::Step { forward } => format!("step {forward}"),
            _ => "other".into(),
        })
        .collect();
    assert_eq!(said, ["step true", "speed 2", "step true", "step false"]);
}

/// A device that plays the media itself is loaded at the block's speed
/// and told each other speed, but not the one it plays at already. Told
/// to step through frames, it does, and is paused.
#[test]
fn a_player_is_told_its_speed_and_each_frame_step() {
    let fake = FakeTarget::default();
    let device = fake.add("Plays", Shows::Video);
    fake.screen(&device).lock().profile = Profile {
        video: vec![VideoCodec::H264],
        ..Profile::player()
    };
    let request = Request {
        speed: 1.5,
        ..request()
    };
    let (mut worker, _shared) = worker_for(&fake, &device, request);
    let told = |fake: &FakeTarget| calls(fake, &device);
    let Call::Load(load) = &told(&fake)[0] else {
        panic!("{:?}", told(&fake));
    };
    let mut played = load.played.as_deref().cloned().expect("how to play it");
    assert_eq!(played.speed, 1.5);

    worker.apply(Command::Speed(2.0)).unwrap();
    played.speed = 2.0;
    assert_eq!(told(&fake).last(), Some(&Call::Played(Box::new(played))));
    worker.apply(Command::Speed(2.0)).unwrap();
    assert_eq!(told(&fake).len(), 2, "told the speed it plays at");

    worker.state = State::Playing;
    worker.apply(Command::Step { forward: false }).unwrap();
    assert_eq!(told(&fake).last(), Some(&Call::Step(false)));
    assert_eq!(worker.state, State::Paused);
}

/// A device that plays only what it's served plays at its own speed and
/// can't step through frames: it's told neither, and goes on as it was.
#[test]
fn other_devices_are_told_no_speed_and_no_frame_step() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let request = Request {
        speed: 2.0,
        ..request()
    };
    let (mut worker, _shared) = worker_for(&fake, &device, request);
    let Call::Load(load) = &calls(&fake, &device)[0] else {
        panic!("{:?}", calls(&fake, &device));
    };
    assert_eq!(load.played, None, "no speed with it");
    worker.state = State::Playing;
    worker.apply(Command::Speed(0.5)).unwrap();
    worker.apply(Command::Step { forward: true }).unwrap();
    assert_eq!(
        calls(&fake, &device).len(),
        1,
        "{:?}",
        calls(&fake, &device)
    );
    assert_eq!(worker.state, State::Playing);
}

/// A device that says it plays at twice its own speed is shown moving on
/// twice as fast between polls.
#[gpui::test]
fn a_device_playing_faster_is_shown_moving_on_as_fast(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let mut link = linked(cx, &fake, &device, &Arc::default());
    cx.run_until_parked();
    link.seek(Seconds(0.25));
    cx.run_until_parked();
    {
        let screen = fake.screen(&device);
        let mut screen = screen.lock();
        screen.status.position = Seconds(0.5);
        screen.status.speed = 2.0;
    }
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
    assert_eq!(link.position(), 0.5);
    cx.executor().advance_clock(STATUS_POLL / 4);
    cx.run_until_parked();
    assert_eq!(link.position(), 0.75, "a quarter of a poll on, twice over");
    cx.executor().block_test(link.stop().expect("its task"));
}

/// At twice its own speed, a device playing on is taken to be where it
/// was shown moving on twice as fast from, while it says it's behind that
/// by no more than twice `LATE` of the media.
#[test]
fn a_device_playing_faster_is_taken_to_be_late_by_as_much_more() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut worker, shared) = worker(&fake, &device);
    let start = Instant::now();
    let mut says = |position: f64, after: f64| {
        fake.screen(&device).lock().status = Status {
            state: State::Playing,
            position: Seconds(position),
            at: None,
            duration: Some(Seconds(3600.0)),
            loaded: None,
            speed: 2.0,
        };
        let heard = start + Duration::from_secs_f64(after);
        worker.serve_once(Vec::new(), move || heard);
        let (status, at) = shared.lock().status.expect("heard");
        (status.position.0, at.duration_since(start).as_secs_f64())
    };
    assert_eq!(says(10.0, 0.0), (10.0, 0.0));
    assert_eq!(says(10.5, 0.25), (10.5, 0.25), "moving");
    // Shown at 11.5 by 0.75 s.
    assert_eq!(says(11.25, 0.75), (10.5, 0.25), "late");
    // Shown at 16.5 by 3.25 s: 5 s of it behind.
    assert_eq!(says(11.5, 3.25), (10.5, 0.25), "as late as can be");
    // Shown at 17 by 3.5 s: 5.25 s of it behind.
    assert_eq!(says(11.75, 3.5), (11.75, 3.5), "fell behind");
}

/// The tone, to play after the clip.
fn tone() -> Request {
    Request {
        source: Source::File(fixture("tone.m4a")),
        tags: Tags::titled("Tone"),
        ..request()
    }
}

/// A link casting the clip to `device`, which goes on to what it's given
/// next, once it's known to.
fn linked_on(
    cx: &mut TestAppContext,
    device: &Device,
    fake: &FakeTarget,
) -> (Link, Arc<Mutex<Served>>) {
    fake.screen(device).lock().takes_next = true;
    let served = Arc::default();
    let link = linked(cx, fake, device, &served);
    assert!(!link.takes_next(), "not known before it's connected");
    poll(cx);
    assert!(link.takes_next());
    (link, served)
}

/// The link asks its device what it does.
fn poll(cx: &mut TestAppContext) {
    cx.executor().advance_clock(STATUS_POLL);
    cx.run_until_parked();
}

/// What `device` was last given to play next.
fn given_next(fake: &FakeTarget, device: &Device) -> Option<Load> {
    match calls(fake, device).pop() {
        Some(Call::Next(next)) => next.map(|next| *next),
        other => panic!("given nothing, not even that: {other:?}"),
    }
}

/// A device is given what to play next, served beside what it plays, while
/// that plays on. Once it went on to it, the link says so, once, and all it
/// says is of that; the one before is served no more, and changes are made
/// to the new one, as loud as the block.
#[gpui::test]
fn a_device_goes_on_to_the_file_its_given_next(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut link, table) = linked_on(cx, &device, &fake);
    link.set_volume(0.5, false);
    link.seek(Seconds(1.0));
    cx.run_until_parked();
    let clip = table.lock().casts()[0].url();
    link.set_next(Some(tone()));
    assert_eq!(link.position(), 1.0, "not waited for");
    assert!(link.phase() != Phase::Connecting);
    cx.run_until_parked();
    let next = given_next(&fake, &device).expect("the tone");
    // What's asked after it is waited for.
    link.seek(Seconds(1.5));
    assert_eq!(link.position(), 1.5);
    link.set_volume(0.5, true);
    cx.run_until_parked();
    assert_eq!(
        (next.tags.title.as_deref(), next.start),
        (Some("Tone"), 0.0)
    );
    assert!(next.autoplay && next.sound);
    assert_eq!(get(&next.url).0, 200);
    assert_eq!(link.take_went_on(), None);

    fake.screen(&device).lock().go_on();
    poll(cx);
    let tone = Source::File(fixture("tone.m4a"));
    assert_eq!(link.take_went_on(), Some(tone));
    assert_eq!(link.take_went_on(), None, "once");
    assert_eq!((link.position(), link.is_playing()), (0.0, true));
    assert_eq!(link.duration(), next.duration);
    fake.screen(&device).lock().status.duration = None;
    poll(cx);
    assert_eq!(link.duration(), next.duration, "the TV doesn't say");
    let served: Vec<String> = table.lock().casts().iter().map(Cast::url).collect();
    assert_eq!(served, std::slice::from_ref(&next.url), "not {clip}");

    link.reload(Pick::Best, Pick::Best, None);
    cx.run_until_parked();
    match calls(&fake, &device).pop() {
        Some(Call::Load(load)) => {
            assert_eq!(load.tags, next.tags);
            assert_eq!((load.volume, load.muted), (0.5, true));
        }
        other => panic!("not loaded again: {other:?}"),
    }
    cx.executor().block_test(link.stop().expect("its task"));
    assert!(table.lock().casts().is_empty());
}

/// What the block asks of the file the device went on from, before it knows
/// that, isn't done to the next one; but it's paused, and as loud, as asked,
/// whichever it plays.
#[gpui::test]
fn what_is_asked_of_the_file_before_isnt_done_to_the_next(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (mut link, _table) = linked_on(cx, &device, &fake);
    link.set_next(Some(tone()));
    cx.run_until_parked();
    let asked = |link: &mut Link| {
        link.seek(Seconds(0.5));
        link.set_subtitles(None);
        link.set_changes(Changes {
            audio_delay: 0.5,
            ..Changes::default()
        });
        link.reload(Pick::Best, Pick::Best, None);
        link.step(true);
        link.set_next(Some(tone()));
        link.pause();
        link.set_volume(0.5, false);
    };
    let done = [Call::Pause, Call::Volume(0.5, false)];
    // As it went on, and once its thread knows, though not the block.
    fake.screen(&device).lock().go_on();
    for when in ["as it went on", "known there"] {
        fake.screen(&device).lock().calls.clear();
        asked(&mut link);
        cx.run_until_parked();
        assert_eq!(calls(&fake, &device), done, "{when}");
        assert!(!link.is_playing(), "{when}: done, not waited for");
    }
    assert!(link.take_went_on().is_some());
    link.seek(Seconds(0.5));
    cx.run_until_parked();
    assert_eq!(calls(&fake, &device).last(), Some(&Call::Seek(0.5)));
    cx.executor().block_test(link.stop().expect("its task"));
}

/// Played as it went on from the end, before that's heard, a device plays
/// on: it isn't sent back to the start.
#[test]
fn a_device_that_went_on_from_the_end_isnt_played_from_the_start() {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    fake.screen(&device).lock().takes_next = true;
    let (mut worker, _) = worker(&fake, &device);
    worker.serve_once(
        vec![(0, Command::Next(Some(Box::new(tone()))))],
        Instant::now,
    );
    fake.screen(&device).lock().status.state = State::Ended;
    worker.serve_once(Vec::new(), Instant::now);
    fake.screen(&device).lock().go_on();
    worker.serve_once(vec![(0, Command::Play)], Instant::now);
    assert_eq!(calls(&fake, &device).pop(), Some(Call::Play));
    assert!(!calls(&fake, &device).contains(&Call::Seek(0.0)));
    worker.stop();
}

/// What was next is served no more once another is, or nothing. What can't
/// be served isn't next, and the device plays on, with nothing said to have
/// gone wrong; nor is anything served to one that goes on to nothing.
#[gpui::test]
fn what_isnt_next_any_more_isnt_served(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let (link, table) = linked_on(cx, &device, &fake);
    let mut give = |next: Option<Request>| {
        link.set_next(next);
        cx.run_until_parked();
        let given = given_next(&fake, &device).map(|next| next.url);
        let mut served: Vec<String> = table.lock().casts().iter().map(Cast::url).collect();
        served.retain(|url| Some(url) == given.as_ref());
        assert_eq!(served.len(), usize::from(given.is_some()));
        assert_eq!(table.lock().casts().len(), 1 + served.len());
        given
    };
    let first = give(Some(tone())).expect("the tone");
    let again = give(Some(tone())).expect("again");
    assert_ne!(first, again);
    assert_eq!(give(None), None);
    give(Some(tone())).expect("once more");
    let nowhere = Request {
        source: Source::File(PathBuf::from("/nowhere/clip.mp4")),
        ..request()
    };
    assert_eq!(give(Some(nowhere)), None);
    fake.screen(&device).lock().takes_next = false;
    assert_eq!(give(Some(tone())), None);
    assert_eq!(link.take_failure(), None);
    assert!(matches!(link.phase(), Phase::On { .. }));
    cx.executor().block_test(link.stop().expect("its task"));
}

/// However a cast ends, what was next is served no more either.
#[gpui::test]
fn what_is_next_goes_with_the_cast(cx: &mut TestAppContext) {
    for how in ["stopped", "passed on", "gone"] {
        let fake = FakeTarget::default();
        let device = fake.add("TV", Shows::Video);
        let (link, table) = linked_on(cx, &device, &fake);
        link.set_next(Some(tone()));
        cx.run_until_parked();
        assert_eq!(table.lock().casts().len(), 2);
        match how {
            "stopped" => {}
            "passed on" => link.pass_on(),
            _ => {
                fake.remove(&device);
                poll(cx);
                assert_eq!(link.phase(), Phase::Over(Error::Gone));
            }
        }
        cx.executor().block_test(link.stop().expect("its task"));
        assert!(table.lock().casts().is_empty(), "{how}");
    }
}

/// A device cast to again as its link is let go of stops what it played
/// before it's given anything, whichever link's task runs first: else it would
/// stop what it was just given.
#[gpui::test]
fn a_device_stops_for_the_link_before_ahead_of_what_the_next_gives_it(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let device = fake.add("TV", Shows::Video);
    let served = Arc::default();
    let mut ends = Ends::default();
    let mut link = linked_after(&mut ends, cx, &fake, &device, &served);
    for again in 0..10 {
        cx.run_until_parked();
        assert!(matches!(link.phase(), Phase::On { .. }));
        if again % 2 == 0 {
            link.pass_on();
        }
        drop(link);
        link = linked_after(&mut ends, cx, &fake, &device, &served);
    }
    cx.run_until_parked();
    let calls = calls(&fake, &device);
    assert_eq!(calls.len(), 21, "{calls:?}");
    for told in calls.chunks(2) {
        assert!(
            matches!(told, [Call::Load(_), Call::Stop] | [Call::Load(_)]),
            "{calls:?}"
        );
    }
    assert_eq!(ends.0.len(), 1, "those over are forgotten");
}

/// A link waits only for one that was let go of, and only on its own device.
/// Let go of as it waits, it has the device play nothing.
#[gpui::test]
fn a_link_waits_only_for_one_let_go_of_on_its_device(cx: &mut TestAppContext) {
    let fake = FakeTarget::default();
    let [tv, other] = ["TV", "Another TV"].map(|name| fake.add(name, Shows::Video));
    let served = Arc::default();
    let mut ends = Ends::default();
    let (ending, ended) = oneshot::channel();
    let stop = Arc::new(AtomicBool::new(false));
    ends.0.push(End {
        device: tv.clone(),
        stop: Arc::clone(&stop),
        ended,
    });

    // Another block casts there: this one takes its place at once.
    let taking = linked_after(&mut ends, cx, &fake, &tv, &served);
    cx.run_until_parked();
    assert_eq!(loaded_from(&fake, &tv).len(), 1);

    stop.store(true, Ordering::Relaxed);
    let elsewhere = linked_after(&mut ends, cx, &fake, &other, &served);
    let waiting = linked_after(&mut ends, cx, &fake, &tv, &served);
    cx.run_until_parked();
    assert_eq!(loaded_from(&fake, &other).len(), 1);
    assert_eq!(loaded_from(&fake, &tv).len(), 1, "not yet");
    assert_eq!(waiting.phase(), Phase::Connecting);

    drop(waiting);
    let last = linked_after(&mut ends, cx, &fake, &tv, &served);
    cx.run_until_parked();
    assert_eq!(last.phase(), Phase::Connecting, "that one waits too");
    drop(ending);
    cx.run_until_parked();
    assert_eq!(loaded_from(&fake, &tv).len(), 2, "only the last");
    assert!(matches!(last.phase(), Phase::On { .. }));
    drop((taking, elsewhere));
}

/// Of what's next asked for at once, only the last is served.
#[test]
fn keeps_only_the_last_file_asked_for_next() {
    let kept = coalesce(vec![
        Command::Next(Some(Box::new(tone()))),
        Command::Pause,
        Command::Next(None),
        Command::Next(Some(Box::new(request()))),
    ]);
    match &kept[..] {
        [Command::Pause, Command::Next(Some(next))] => {
            assert_eq!(next.tags, request().tags);
        }
        _ => panic!("{} kept", kept.len()),
    }
}
