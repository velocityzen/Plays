use std::fs;

use futures::channel::oneshot;
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::*;
use crate::api::{self, Answer, Error, Invocation};
use crate::block::LoopPoint;
use crate::files::test_folder;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture};
use media::framing::ASPECT_RATIOS;
use media::testing::made::media;
use media::tracks::TrackKind;

impl Block {
    /// Begin a clip with `done` of it written, which only a test goes on
    /// with.
    pub(in crate::block) fn begin_clip_at(&mut self, done: f64, cx: &mut Context<Self>) {
        let stop = Arc::new(AtomicBool::new(false));
        self.clip = Some(Saving {
            stop: Arc::clone(&stop),
            step: Step::Waiting,
        });
        self.clip_goes_on(&stop, done, cx);
    }
}

/// A block that plays `source`, paused, once it's known, in a window of its
/// own.
pub(super) fn playing(
    source: Source,
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, Entity<Block>, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_sources(vec![source], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| testing::tick_and_check_started(window, 1, cx));
    let block = window
        .read_with(&cx, |player_window, _| {
            player_window.all_blocks()[0].clone()
        })
        .unwrap();
    block.update(&mut cx, |block, _| block.pause());
    (window, block, cx)
}

/// `playing`, with `file` and the points at `a` and `b`.
fn marked(
    file: &str,
    (a, b): (f64, f64),
    cx: &mut TestAppContext,
) -> (PlayerWindowHandle, Entity<Block>, VisualTestContext) {
    let (window, block, cx) = playing(Source::File(fixture(file)), cx);
    for (point, time) in [("set_a", a), ("set_b", b)] {
        let set = Invocation::new(format!("block.playback.ab_loop.{point}"))
            .with_args(json!({"time": time}));
        TestAppContext::update(&cx, |cx| api::run(set, cx)).unwrap();
    }
    (window, block, cx)
}

/// What a command answers later.
pub(super) struct Answering(oneshot::Receiver<Result<Value, Error>>);

impl Answering {
    /// The answer, which there is by now.
    pub(super) fn answered(mut self) -> Result<Value, String> {
        let answer = self.0.try_recv().ok().flatten().expect("an answer by now");
        answer.map_err(|err| match err {
            Error::Failed { message } => message,
            other => panic!("{other:?}"),
        })
    }
}

/// Save the clip of the block in front, as `args` say, which begins.
pub(super) fn begin(args: Value, cx: &VisualTestContext) -> Answering {
    let save = Invocation::new("block.playback.save_clip").with_args(args);
    let (send, answered) = oneshot::channel();
    TestAppContext::update(cx, |cx| match api::run_answered(save, cx) {
        Answer::Now(now) => drop(send.send(now)),
        Answer::Later(later) => cx
            .spawn(async move |_| drop(send.send(later.await)))
            .detach(),
    });
    Answering(answered)
}

/// Save the clip of the block in front, as `args` say, which ask nothing.
pub(super) fn saved(args: Value, cx: &mut VisualTestContext) -> Result<Value, String> {
    let answering = begin(args, cx);
    cx.run_until_parked();
    answering.answered()
}

pub(super) fn noted(block: &Entity<Block>, cx: &VisualTestContext) -> Option<String> {
    block.read_with(cx, |block, _| block.noted())
}

/// A folder of a test's own, there and empty.
pub(super) fn made_folder(name: &str) -> PathBuf {
    let folder = test_folder(name);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// The names of the files in `folder`, hidden ones too.
pub(super) fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// How long the clip at `path` is, once `block` plays it, in seconds.
pub(super) fn duration(block: &Entity<Block>, path: &Path, cx: &mut VisualTestContext) -> f64 {
    block.update(cx, |block, cx| block.play_instead(path.to_owned(), cx));
    testing::wait_until(cx, |cx| {
        block.read_with(cx, |block, _| {
            block.file() == Some(path) && block.player().is_known()
        })
    });
    block.read_with(cx, |block, _| {
        assert!(block.player().info().expect("it opens").has_video);
        block.duration().unwrap()
    })
}

#[gpui::test]
fn saves_the_part_between_the_points_as_a_file(cx: &mut TestAppContext) {
    let (_, block, mut cx) = marked("clip.mp4", (0.5, 1.5), cx);
    let folder = made_folder("clip-saved");
    let path = folder.join("part.mp4");
    let answer = saved(json!({"path": path}), &mut cx).unwrap();
    let (from, to) = (&answer["from"], &answer["to"]);
    assert_eq!(answer["path"], json!(path));
    assert_eq!(answer["left_out"], json!(0));
    let (from, to) = (from.as_f64().unwrap(), to.as_f64().unwrap());
    assert!(from <= 0.5 && to >= 1.5, "{from} to {to}");
    assert_eq!(names_in(&folder), ["part.mp4"], "and nothing beside it");
    let note = noted(&block, &cx).unwrap();
    assert!(note.starts_with("Clip saved to clip-saved"), "{note}");
    assert_eq!(block.read_with(&cx, |block, _| block.clip_done()), None);
    let length = duration(&block, &path, &mut cx);
    assert!((length - (to - from)).abs() < 0.1, "{length}");
}

/// Set, but not repeating.
#[gpui::test]
fn saves_with_the_loop_off_and_no_extension(cx: &mut TestAppContext) {
    let (_, _, mut cx) = marked("clip.mp4", (0.5, 1.5), cx);
    let off = Invocation::new("block.playback.ab_loop.off");
    TestAppContext::update(&cx, |cx| api::run(off, cx)).unwrap();
    let folder = made_folder("clip-no-extension");
    saved(json!({"path": folder.join("part")}), &mut cx).unwrap();
    assert_eq!(names_in(&folder), ["part.mp4"]);
}

/// A song's part is exact as it is, so nothing is asked but where it goes.
#[gpui::test]
fn sound_is_saved_with_no_question(cx: &mut TestAppContext) {
    let (_, _, cx) = marked("tone.m4a", (0.5, 1.0), cx);
    let folder = made_folder("clip-sound");
    let answering = begin(Value::Null, &cx);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    cx.simulate_new_path_selection(|_| Some(folder.join("part")));
    cx.run_until_parked();
    let answer = answering.answered().unwrap();
    let from = answer["from"].as_f64().unwrap();
    assert!((from - 0.5).abs() < 0.05, "{from}");
    assert_eq!(names_in(&folder), ["part.m4a"]);
}

#[gpui::test]
fn an_exact_clip_starts_at_a(cx: &mut TestAppContext) {
    let (_, _, mut cx) = marked("clip-one-key.mp4", (0.5, 1.5), cx);
    let folder = made_folder("clip-exact");
    let path = |name: &str| json!({"path": folder.join(name), "exact": name == "exact.mp4"});
    let copied = saved(path("copy.mp4"), &mut cx).unwrap();
    assert_eq!(copied["from"], json!(0.0), "its one keyframe");
    match saved(path("exact.mp4"), &mut cx) {
        Ok(exact) => {
            let from = exact["from"].as_f64().unwrap();
            assert!((0.45..=0.5).contains(&from), "{from}");
        }
        Err(why) => {
            assert_eq!(why, "this computer can't encode its video");
            test_skipped::skip(test_skipped::Need::Encoder, "no exact clip here");
        }
    }
}

#[gpui::test]
fn says_what_is_missing_to_save_a_clip(cx: &mut TestAppContext) {
    let (_, block, mut cx) = playing(Source::File(fixture("clip.mp4")), cx);
    let path = json!({"path": made_folder("clip-missing").join("part.mp4")});
    let unset = saved(path.clone(), &mut cx).unwrap_err();
    assert!(unset.starts_with("Set A with "), "{unset}");
    assert_eq!(noted(&block, &cx), Some(unset));
    let set = Invocation::new("block.playback.ab_loop.set_a").with_args(json!({"time": 0.5}));
    TestAppContext::update(&cx, |cx| api::run(set, cx)).unwrap();
    let unset = saved(path, &mut cx).unwrap_err();
    assert!(unset.starts_with("Set B with "), "{unset}");
    let stop = Invocation::new("block.playback.stop_clip");
    let stopped = TestAppContext::update(&cx, |cx| api::run(stop, cx));
    assert_eq!(stopped, Err(Error::failed("no clip is being saved")));
}

#[gpui::test]
fn a_file_there_already_is_never_lost(cx: &mut TestAppContext) {
    let (_, block, mut cx) = marked("clip.mp4", (0.5, 1.5), cx);
    let folder = made_folder("clip-there");
    let path = folder.join("part.mp4");
    fs::write(&path, "theirs").unwrap();
    let why = saved(json!({"path": path}), &mut cx).unwrap_err();
    assert!(why.ends_with("part.mp4 is there already"), "{why}");
    assert_eq!(
        noted(&block, &cx),
        Some(format!("Can't save the clip: {why}"))
    );
    // With the extension added, it's one that no one was asked about.
    let why = picked(Some(folder.join("part")), &mut cx).unwrap_err();
    assert!(why.ends_with("part.mp4 is there already"), "{why}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");
    // The dialog asked.
    picked(Some(path.clone()), &mut cx).unwrap();
    assert_eq!(names_in(&folder), ["part.mp4"]);
    assert!(duration(&block, &path, &mut cx) >= 1.0);
}

#[gpui::test]
fn a_clip_never_replaces_the_file_it_is_from(cx: &mut TestAppContext) {
    let folder = made_folder("clip-itself");
    let file = folder.join("film.mp4");
    fs::copy(fixture("clip.mp4"), &file).unwrap();
    let (_, block, mut cx) = playing(Source::File(file.clone()), cx);
    block.update(&mut cx, |block, cx| {
        for (point, at) in [(LoopPoint::A, 0.5), (LoopPoint::B, 1.5)] {
            block.set_loop_point(point, Some(Seconds(at)), cx).unwrap();
        }
    });
    let why = picked(Some(file.clone()), &mut cx).unwrap_err();
    assert_eq!(why, "it can't replace the file that it is a part of");
    let (now, before) = (
        fs::read(&file).unwrap(),
        fs::read(fixture("clip.mp4")).unwrap(),
    );
    assert!(now == before, "as it was");
}

#[gpui::test]
fn a_clip_is_only_what_its_extension_can_hold(cx: &mut TestAppContext) {
    let (_, _, mut cx) = marked("clip.mp4", (0.5, 1.5), cx);
    let folder = made_folder("clip-extension");
    let why = saved(json!({"path": folder.join("part.gif")}), &mut cx).unwrap_err();
    assert_eq!(why, "a clip is an MP4, MOV or MKV file");
    let why = saved(json!({"path": folder.join("none/part.mp4")}), &mut cx).unwrap_err();
    assert!(why.starts_with("No such file or directory"), "{why}");
    let relative = begin(json!({"path": "part.mp4"}), &cx).0.try_recv();
    let refused = matches!(relative, Ok(Some(Err(Error::BadArgs { .. }))));
    assert!(refused, "{relative:?}");
    assert_eq!(names_in(&folder), Vec::<String>::new());
}

#[gpui::test]
fn a_format_that_cannot_hold_the_video_names_one_that_can(cx: &mut TestAppContext) {
    let args = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=160x120:rate=25:duration=1",
        "-c:v",
        "huffyuv",
    ];
    let file = media("clip-huffyuv.mkv", &args);
    let (_, block, mut cx) = marked(file.to_str().unwrap(), (0.0, 0.2), cx);
    let folder = made_folder("clip-format");
    let why = saved(json!({"path": folder.join("part.mp4")}), &mut cx).unwrap_err();
    assert_eq!(why, "MP4 can't hold it, but MKV can");
    assert_eq!(
        noted(&block, &cx).unwrap(),
        "Can't save the clip: MP4 can't hold it, but MKV can"
    );
    saved(json!({"path": folder.join("part")}), &mut cx).unwrap();
    assert_eq!(names_in(&folder), ["part.mkv"]);
}

/// Save the clip of the block in front as it is, to the `path` picked in the
/// dialog, or to none.
fn picked(path: Option<PathBuf>, cx: &mut VisualTestContext) -> Result<Value, String> {
    let answering = begin(json!({"exact": false}), cx);
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| path);
    cx.run_until_parked();
    answering.answered()
}

/// Whether this computer encodes the video of `block`'s clip, which is asked
/// about only then.
fn encodes_here(block: &Entity<Block>, cx: &mut VisualTestContext) -> bool {
    let request = block
        .update(cx, |block, cx| block.clip_request(cx))
        .unwrap();
    let encodes = Clip::open(request, Arc::default(), |_| {})
        .unwrap()
        .can_be_exact();
    if !encodes {
        test_skipped::skip(test_skipped::Need::Encoder, "the user is asked nothing");
    }
    encodes
}

#[gpui::test]
fn asks_how_and_where_to_save_it(cx: &mut TestAppContext) {
    let (_, block, mut cx) = marked("clip-one-key.mp4", (0.5, 1.5), cx);
    if !encodes_here(&block, &mut cx) {
        return;
    }
    let folder = made_folder("clip-asked");
    for (answer, name) in [("As It Is", "copy.mp4"), ("Exact", "exact.mp4")] {
        let answering = begin(Value::Null, &cx);
        cx.run_until_parked();
        let (question, detail) = cx.pending_prompt().expect("a question");
        assert_eq!(question, "How should 0:00–0:01 be saved?");
        assert!(detail.contains("starts 0.5 seconds before A"), "{detail}");
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
        cx.simulate_new_path_selection(|from| {
            assert_eq!(from, fixture("clip.mp4").parent().unwrap(), "its folder");
            Some(folder.join(name))
        });
        cx.run_until_parked();
        let from = answering.answered().unwrap()["from"].as_f64().unwrap();
        assert_eq!(from == 0.0, answer == "As It Is", "{from}");
    }
    assert_eq!(names_in(&folder), ["copy.mp4", "exact.mp4"]);
}

#[gpui::test]
fn nothing_is_saved_once_the_user_cancels(cx: &mut TestAppContext) {
    let (_, block, mut cx) = marked("clip-one-key.mp4", (0.5, 1.5), cx);
    let before = noted(&block, &cx);
    assert_eq!(picked(None, &mut cx), Ok(Value::Null), "no file");
    if encodes_here(&block, &mut cx) {
        let answering = begin(Value::Null, &cx);
        cx.run_until_parked();
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_new_path());
        assert_eq!(answering.answered(), Ok(Value::Null));
    }
    assert_eq!(noted(&block, &cx), before, "and nothing is said");
    // Another can be saved.
    assert_eq!(picked(None, &mut cx), Ok(Value::Null));
}

#[gpui::test]
fn one_clip_is_saved_at_a_time_until_it_is_stopped(cx: &mut TestAppContext) {
    let (_, block, cx) = marked("clip.mp4", (0.5, 1.5), cx);
    let folder = made_folder("clip-stopped");
    let first = begin(json!({"path": folder.join("first.mp4")}), &cx);
    let second = begin(json!({"path": folder.join("second.mp4")}), &cx);
    assert_eq!(second.answered(), Err("Already saving a clip".to_owned()));
    let stop = Invocation::new("block.playback.stop_clip");
    TestAppContext::update(&cx, |cx| api::run(stop, cx)).unwrap();
    // One begun at once isn't stopped, nor let go of, with the first.
    let third = begin(json!({"path": folder.join("third.mp4")}), &cx);
    cx.run_until_parked();
    assert_eq!(first.answered(), Err("it was stopped".to_owned()));
    third.answered().unwrap();
    assert_eq!(names_in(&folder), ["third.mp4"]);
    let note = noted(&block, &cx).unwrap();
    assert!(note.starts_with("Clip saved"), "{note}");
}

#[gpui::test]
fn a_clip_stopped_as_its_place_is_picked_is_not_written(cx: &mut TestAppContext) {
    let (_, block, mut cx) = marked("clip.mp4", (0.5, 1.5), cx);
    let folder = made_folder("clip-stopped-asking");
    let answering = begin(json!({"exact": false}), &cx);
    cx.run_until_parked();
    assert!(block.update(&mut cx, |block, cx| block.stop_clip(cx)));
    cx.simulate_new_path_selection(|_| Some(folder.join("part.mp4")));
    cx.run_until_parked();
    assert_eq!(answering.answered(), Err("it was stopped".to_owned()));
    assert_eq!(noted(&block, &cx).unwrap(), "Stopped saving the clip");
    assert_eq!(names_in(&folder), Vec::<String>::new());
}

#[gpui::test]
fn a_clip_stops_with_its_block_and_goes_on_with_its_next_file(cx: &mut TestAppContext) {
    let (window, block, mut cx) = marked("clip.mp4", (0.5, 1.5), cx);
    let folder = made_folder("clip-block");
    let on = begin(json!({"path": folder.join("on.mp4")}), &cx);
    block.update(&mut cx, |block, cx| {
        block.play_instead(fixture("clip-subs.mkv"), cx)
    });
    cx.run_until_parked();
    assert_eq!(on.answered().unwrap()["path"], json!(folder.join("on.mp4")));

    block.update(&mut cx, |block, cx| {
        for (point, at) in [(LoopPoint::A, 0.5), (LoopPoint::B, 1.5)] {
            block.set_loop_point(point, Some(Seconds(at)), cx).unwrap();
        }
    });
    let gone = begin(json!({"path": folder.join("gone.mkv")}), &cx);
    drop(block);
    window
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(gone.answered(), Err("it was stopped".to_owned()));
    assert_eq!(names_in(&folder), ["on.mp4"]);
}

/// The delay of a track in another file is for that one, which isn't in a
/// clip.
#[gpui::test]
fn a_clip_has_what_the_user_changed(cx: &mut TestAppContext) {
    let (_, block, mut cx) = marked("clip-subs.mkv", (0.5, 1.5), cx);
    let request = |cx: &mut VisualTestContext| {
        block
            .update(cx, |block, cx| block.clip_request(cx))
            .unwrap()
    };
    // The gamma is this screen's, and not the video's.
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.sdr_gamma = 1.4));
    let plain = request(&mut cx);
    assert_eq!((plain.from, plain.to), (0.5, 1.5));
    assert!(plain.adjustments.is_none());
    block.update(&mut cx, |block, cx| {
        block.select_track_number(TrackKind::Subtitle, Some(1), cx);
        block.set_audio_delay(Seconds(0.2), cx);
        block.set_subtitle_delay(Seconds(-0.3), cx);
        block.set_aspect_ratio(Some(ASPECT_RATIOS[0]), cx);
    });
    let changed = request(&mut cx);
    assert!((changed.audio_delay - 0.2).abs() < 1e-6);
    assert_eq!(changed.subtitle_delay, -0.3);
    let adjustments = changed.adjustments.unwrap();
    assert_eq!(adjustments.gamma, 1.0);
    assert_eq!(adjustments.aspect, Some(f64::from(ASPECT_RATIOS[0].value)));

    block.update(&mut cx, |block, cx| {
        block.add_file(fixture("clip.srt"), TrackKind::Subtitle, cx);
    });
    testing::wait_until(&mut cx, |cx| {
        block.read_with(cx, |block, _| {
            let info = block.player().info().unwrap();
            let shown = info.subtitle_track;
            let track = info.tracks.iter().find(|it| Some(it.index) == shown);
            track.is_some_and(|track| track.file.is_some())
        })
    });
    block.update(&mut cx, |block, cx| {
        block.set_subtitle_delay(Seconds(-0.3), cx);
    });
    let theirs = request(&mut cx);
    assert_eq!(theirs.audio_delay, changed.audio_delay);
    assert_eq!(theirs.subtitle_delay, 0.0);
}

/// What a clip of the file or the URL `address` is a part of.
fn whole(address: &str, live: Option<SystemTime>) -> Whole {
    let source = match Source::parse_url(address) {
        Ok(url) => url,
        Err(_) => Source::File(address.into()),
    };
    Whole { source, live }
}

#[test]
fn the_question_says_what_each_way_costs() {
    let film = whole("/films/a.mp4", None);
    let (question, early) = question(&film, (62.0, 3700.5), 57.8, false);
    assert_eq!(question, "How should 1:02–1:01:40 be saved?");
    assert!(early.contains("starts 4.2 seconds before A"), "{early}");
    assert!(!early.contains("changes"), "{early}");
    let (_, on_time) = super::question(&film, (62.0, 70.0), 61.99, true);
    assert!(on_time.contains("a few frames after B"), "{on_time}");
    assert!(on_time.ends_with("Only Exact has your changes to the picture."));
    for starts in [57.8, 62.0] {
        let (_, of_file) = super::question(&film, (62.0, 70.0), starts, false);
        assert!(of_file.contains("the quality of the file,"), "{of_file}");
        let stream = whole("https://tv.example/show.m3u8", None);
        let (_, of_stream) = super::question(&stream, (62.0, 70.0), starts, false);
        assert!(
            of_stream.contains("the quality of the stream,"),
            "{of_stream}"
        );
    }
    // Its times say nothing to anyone.
    let live = whole("https://tv.example/show.m3u8", Some(SystemTime::now()));
    let (question, _) = super::question(&live, (-4.0, 70.0), -4.0, false);
    assert_eq!(question, "How should the 74 seconds from A to B be saved?");
}

#[test]
fn a_time_is_said_as_people_say_it() {
    for (seconds, said) in [
        (0.06, "0.1 seconds"),
        (0.96, "1 second"),
        (4.24, "4.2 seconds"),
        (9.96, "10 seconds"),
        (12.4, "12 seconds"),
    ] {
        assert_eq!(length(seconds), said);
    }
}

#[test]
fn a_name_says_which_part_it_is() {
    let name = |address: &str, part| whole(address, None).suggested_name(part, "mkv");
    assert_eq!(name("/films/A.B.mp4", (62.0, 75.9)), "A.B 1.02-1.15.mkv");
    assert_eq!(name("/films/a", (0.0, 3700.0)), "a 0.00-1.01.40.mkv");
    let stream = "https://tv.example/news/A%3FB:C.m3u8?key=secret";
    let named = name(stream, (62.0, 75.9));
    assert!(named.ends_with(" 1.02-1.15.mkv"), "{named}");
    assert!(!named.contains([':', '/', '?']), "{named}");
    assert!(!named.contains("secret"), "{named}");
    assert_eq!(
        name("https://tv.example", (0.0, 1.0)),
        "tv 0.00-0.01.mkv",
        "of its host"
    );
}

#[test]
fn a_part_of_a_live_stream_is_named_by_the_time_of_day() {
    // A minute that no time zone starts another day or hour in.
    let opened = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + 7);
    let clock = |seconds: u64| {
        let Clock {
            hours,
            minutes,
            seconds,
            ..
        } = clock_of_day(SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds));
        format!("{hours:02}.{minutes:02}.{seconds:02}")
    };
    let live = whole("https://tv.example/news.m3u8", Some(opened));
    let name = live.suggested_name((-5.0, 65.0), "mp4");
    assert_eq!(name, format!("news {}-{}.mp4", clock(2), clock(72)));
    // As far off as no clock can go.
    let name = live.suggested_name((-1e300, f64::MAX), "mp4");
    assert_eq!(name, format!("news {}-{}.mp4", clock(7), clock(7)));
}

#[test]
fn a_clip_goes_beside_its_file_or_with_the_videos() {
    let folder = |address: &str| whole(address, None).folder();
    assert_eq!(folder("/films/a.mp4"), Path::new("/films"));
    assert_eq!(folder("/"), Path::new("/"));
    let videos = dirs::video_dir().or_else(dirs::home_dir).unwrap();
    assert_eq!(folder("https://tv.example/a.m3u8"), videos);
}

#[test]
fn a_note_says_where_a_clip_is_and_what_it_lacks() {
    let clip = |from, left_out| SavedClip {
        path: PathBuf::from("/films/cuts/a.mp4"),
        from,
        to: 9.0,
        left_out,
    };
    assert_eq!(note(&clip(5.0, 0), 5.02), "Clip saved to cuts");
    assert_eq!(
        note(&clip(3.0, 1), 5.0),
        "Clip saved to cuts, from 2 seconds before A, without 1 track that it can't hold"
    );
    assert_eq!(
        note(&clip(5.0, 2), 5.0),
        "Clip saved to cuts, without 2 tracks that it can't hold"
    );
    let root = SavedClip {
        path: PathBuf::from("/a.mp4"),
        ..clip(5.0, 0)
    };
    assert_eq!(note(&root, 5.0), "Clip saved");
}
