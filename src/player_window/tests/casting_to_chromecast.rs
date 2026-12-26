//! Casting a block to the Chromecast crate's fake device, as someone at the
//! screen would. The stream server is the real one, serving this computer
//! only.

use std::sync::Arc;

use chromecast::Fingerprint;
use chromecast::fake::{FakeDevice, Kind};
use gpui::{TestAppContext, VisualTestContext};
use serde_json::Value;

use super::casting::{block, get, wait};
use super::open;
use crate::cast::chromecast::ChromecastTarget;
use crate::cast::{Casting, Certificates, Holds, Shows};
use crate::files::Folder;
use crate::player_window::PlayerWindowHandle;
use crate::settings::{Rgb, Settings, SubtitleEdge};
use crate::testing::{self, click, press, shows};
use crate::time::Seconds;
use media::tracks::TrackKind;

const MEDIA: &str = "urn:x-cast:com.google.cast.media";
const RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";

/// The app with a Chromecast target that has found `device`, and `file`
/// open in its window, playing or paused.
pub(super) fn start(
    cx: &mut TestAppContext,
    device: &FakeDevice,
    file: &str,
    playing: bool,
) -> (PlayerWindowHandle, VisualTestContext) {
    let certificates = Arc::new(Certificates::load(&Folder::default()));
    start_knowing(cx, device, certificates, file, playing)
}

/// As `start`, devices known by the certificates `certificates` keep.
fn start_knowing(
    cx: &mut TestAppContext,
    device: &FakeDevice,
    certificates: Arc<Certificates>,
    file: &str,
    playing: bool,
) -> (PlayerWindowHandle, VisualTestContext) {
    let (window, mut cx) = testing::start(cx);
    let target = ChromecastTarget::with(vec![device.device()], certificates);
    cx.update(|_, cx| cx.set_global(Casting::local(vec![Arc::new(target)])));
    open(window, &mut cx, &[file], playing);
    if !playing {
        block(window, &cx).update(&mut cx, |view, cx| {
            view.pause();
            cx.notify();
        });
    }
    (window, cx)
}

/// What it was sent on the media channel of `kind`, in order.
fn sent(device: &FakeDevice, kind: &str) -> Vec<Value> {
    device
        .state()
        .received(MEDIA, kind)
        .into_iter()
        .map(|message| message.payload.clone())
        .collect()
}

/// The last of those.
pub(super) fn last(device: &FakeDevice, kind: &str) -> Value {
    sent(device, kind).pop().unwrap_or_default()
}

/// The block's cast to the device, from its menu, and wait for it to be
/// given the media.
pub(super) fn cast(cx: &mut VisualTestContext, device: &FakeDevice) {
    click(cx, "cast");
    click(cx, "cast-0");
    wait(cx, "the device to be given it", |_| {
        !sent(device, "LOAD").is_empty()
    });
}

#[gpui::test]
fn picking_a_tv_casts_the_front_block_there_from_where_it_is_with_styled_subtitles(
    cx: &mut TestAppContext,
) {
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, "clip-subs.mkv", true);
    cx.update(|_, cx| {
        let subtitles = &mut cx.global_mut::<Settings>().subtitles;
        subtitles.size = 1.5;
        subtitles.color = Rgb(0xffcc00);
        subtitles.edge = SubtitleEdge::Shadow;
        subtitles.background_opacity = 0.5;
    });
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx);
        view.seek(Seconds(1.0));
    });

    cast(&mut cx, &tv);
    let load = last(&tv, "LOAD");
    // It played on a little before it was cast.
    let here = view.read_with(&cx, |view, _| view.player().position());
    let start = load["currentTime"].as_f64().unwrap();
    assert!(
        start >= 1.0 && (start - here).abs() < 0.01,
        "from where the block was: {start} against {here}"
    );
    assert_eq!(load["autoplay"], true);
    assert_eq!(
        view.read_with(&cx, |view, _| view
            .casting()
            .map(|device| device.name.clone())),
        Some("Fake TV".to_owned())
    );

    let media = &load["media"];
    let url = media["contentId"].as_str().unwrap().to_owned();
    assert!(url.ends_with("master.m3u8"), "Matroska goes as HLS: {url}");
    assert_eq!(media["hlsSegmentFormat"], "ts", "{media}");
    assert_eq!(media["hlsVideoSegmentFormat"], "mpeg2_ts");
    assert_eq!(media["streamType"], "BUFFERED");
    let (status, master) = get(&url);
    assert_eq!(status, 200);
    let master = String::from_utf8(master).unwrap();
    assert!(
        !master.contains("SUBTITLES"),
        "they go beside it, not in it too: {master}"
    );

    let track = &media["tracks"][0];
    assert_eq!(track["trackContentType"], "text/vtt");
    assert_eq!(track["language"], "en", "as BCP 47 has it");
    assert_eq!(track["name"], "English");
    assert_eq!(load["activeTrackIds"], serde_json::json!([1]));
    let (status, vtt) = get(track["trackContentId"].as_str().unwrap());
    assert_eq!(status, 200);
    let vtt = String::from_utf8(vtt).unwrap();
    assert!(
        vtt.starts_with("WEBVTT") && vtt.contains("First"),
        "the file's cues: {vtt}"
    );

    let style = &media["textTrackStyle"];
    assert_eq!(style["fontScale"], 1.5, "{style}");
    assert_eq!(style["foregroundColor"], "#FFCC00FF");
    assert_eq!(style["edgeType"], "DROP_SHADOW");
    assert_eq!(style["backgroundColor"], "#00000080");

    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });
}

#[gpui::test]
fn a_speaker_is_offered_for_anything_with_sound_and_gets_a_file_of_it(cx: &mut TestAppContext) {
    let speaker = FakeDevice::start(Kind::Speaker);
    let (_, mut cx) = start(cx, &speaker, "tone.m4a", false);
    let offered = |cx: &mut VisualTestContext, holds| {
        cx.update(|_, cx| Casting::devices_for(cx, holds).len())
    };
    assert_eq!(offered(&mut cx, Holds::Any), 1);
    assert_eq!(offered(&mut cx, Holds::Music), 1);
    assert_eq!(offered(&mut cx, Holds::Picture), 0);
    let shown = cx.update(|_, cx| Casting::devices(cx)[0].shows);
    assert_eq!(shown, Shows::Sound);

    cast(&mut cx, &speaker);
    let load = last(&speaker, "LOAD");
    assert_eq!(load["media"]["contentType"], "audio/mp4");
    assert_eq!(load["autoplay"], true, "it plays there, paused here or not");
    assert!(load["media"].get("hlsSegmentFormat").is_none());
    let (status, body) = get(load["media"]["contentId"].as_str().unwrap());
    assert_eq!(status, 200);
    assert_eq!(body, std::fs::read(testing::fixture("tone.m4a")).unwrap());
}

#[gpui::test]
fn a_videos_sound_goes_to_a_speaker_as_hls_of_the_sound_alone(cx: &mut TestAppContext) {
    let speaker = FakeDevice::start(Kind::Speaker);
    let (window, mut cx) = start(cx, &speaker, "clip.mp4", false);
    cast(&mut cx, &speaker);
    let media = last(&speaker, "LOAD")["media"].clone();
    let url = media["contentId"].as_str().unwrap().to_owned();
    assert!(url.ends_with("master.m3u8"), "{url}");
    let (status, master) = get(&url);
    assert_eq!(status, 200);
    let master = String::from_utf8(master).unwrap();
    assert!(
        master.contains("mp4a.40.2") && !master.contains("avc1"),
        "the sound alone: {master}"
    );
    assert!(
        block(window, &cx).read_with(&cx, |view, _| view.player().is_sound_elsewhere()),
        "the picture stays here"
    );
}

#[gpui::test]
fn the_blocks_controls_reach_it_and_its_status_moves_the_bar(cx: &mut TestAppContext) {
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, "clip.mp4", false);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    let load = last(&tv, "LOAD");
    assert_eq!(load["media"]["contentType"], "video/mp4");
    let (_, body) = get(load["media"]["contentId"].as_str().unwrap());
    assert_eq!(
        body,
        std::fs::read(testing::fixture("clip.mp4")).unwrap(),
        "an MP4 file goes as it is"
    );
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });

    press(&mut cx, "space");
    wait(&mut cx, "it to pause", |_| !sent(&tv, "PAUSE").is_empty());
    press(&mut cx, "space");
    wait(&mut cx, "it to play", |_| !sent(&tv, "PLAY").is_empty());
    press(&mut cx, "right");
    wait(&mut cx, "it to seek", |_| !sent(&tv, "SEEK").is_empty());
    press(&mut cx, "m");
    wait(&mut cx, "what it plays to mute", |_| {
        tv.state()
            .playing
            .as_ref()
            .is_some_and(|playing| playing.muted)
    });
    press(&mut cx, "down");
    wait(&mut cx, "what it plays to turn down", |_| {
        tv.state()
            .playing
            .as_ref()
            .is_some_and(|playing| playing.volume < 1.0)
    });
    {
        let state = tv.state();
        assert_eq!(state.volume, 0.5, "the device's own volume stays");
        assert!(!state.muted);
        assert!(state.received(RECEIVER, "SET_VOLUME").is_empty());
    }
    press(&mut cx, "space");
    wait(&mut cx, "it to pause", |_| sent(&tv, "PAUSE").len() == 2);
    assert!(
        !view.read_with(&cx, |view, _| view.player().is_playing()),
        "the shortcuts drive it, not the block's own playback"
    );

    tv.state().playing.as_mut().unwrap().position = 1.0;
    wait(&mut cx, "the bar to follow it", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.0).abs() < 1e-9)
    });
    assert!(!view.read_with(&cx, |view, _| view.is_playing()));

    tv.finish();
    wait(&mut cx, "the bar to show the end", |cx| {
        view.read_with(cx, |view, _| {
            !view.is_playing() && (view.position() - 2.0).abs() < 1e-9
        })
    });
    assert!(
        view.read_with(&cx, |view, _| view.casting().is_some()),
        "the cast goes on at the end"
    );
    // Sent back from the end, it plays from there once told to.
    view.update(&mut cx, |view, _| view.seek(Seconds(1.0)));
    wait(&mut cx, "the bar to go there", |cx| {
        view.read_with(cx, |view, _| (view.position() - 1.0).abs() < 1e-9)
    });
    assert_eq!(sent(&tv, "LOAD").len(), 1, "not till it plays");
    press(&mut cx, "space");
    wait(&mut cx, "it to be given it again", |_| {
        sent(&tv, "LOAD").len() == 2
    });
    let again = last(&tv, "LOAD");
    assert_eq!(again["currentTime"], 1.0, "from where it was sent");
    assert_eq!(again["autoplay"], true);
    wait(&mut cx, "the stream to be turned down again", |_| {
        sent(&tv, "SET_VOLUME").last().is_some_and(|set| {
            set["mediaSessionId"] == tv.state().playing.as_ref().unwrap().media_session
        })
    });

    tv.finish();
    wait(&mut cx, "the bar to show the end", |cx| {
        view.read_with(cx, |view, _| (view.position() - 2.0).abs() < 1e-9)
    });
    press(&mut cx, "space");
    wait(&mut cx, "it to be given it again", |_| {
        sent(&tv, "LOAD").len() == 3
    });
    assert_eq!(last(&tv, "LOAD")["currentTime"], 0.0, "from the start");
}

#[gpui::test]
fn subtitles_picked_on_the_block_load_it_again_then_turn_off_and_on(cx: &mut TestAppContext) {
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, "clip-subs.mkv", true);
    let view = block(window, &cx);
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx);
    });
    cast(&mut cx, &tv);
    assert!(last(&tv, "LOAD")["media"].get("tracks").is_none());
    tv.state().playing.as_mut().unwrap().position = 1.0;
    wait(&mut cx, "the bar to follow it", |cx| {
        view.read_with(cx, |view, _| view.position() >= 1.0)
    });

    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx);
    });
    wait(&mut cx, "it to be given it again with them", |_| {
        sent(&tv, "LOAD").len() == 2
    });
    let load = last(&tv, "LOAD");
    assert_eq!(load["currentTime"], 1.0, "from where it was");
    assert_eq!(load["autoplay"], true, "playing on");
    assert_eq!(load["activeTrackIds"], serde_json::json!([1]));
    let url = load["media"]["tracks"][0]["trackContentId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        url.ends_with("subs.vtt?1"),
        "at a URL it hasn't fetched: {url}"
    );
    let (status, vtt) = get(&url);
    assert_eq!(status, 200);
    assert!(String::from_utf8(vtt).unwrap().contains("First"));

    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, None, cx);
    });
    wait(&mut cx, "the track to be turned off", |_| {
        !sent(&tv, "EDIT_TRACKS_INFO").is_empty()
    });
    assert_eq!(
        last(&tv, "EDIT_TRACKS_INFO")["activeTrackIds"],
        serde_json::json!([])
    );
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx);
    });
    wait(&mut cx, "the track to be turned on", |_| {
        sent(&tv, "EDIT_TRACKS_INFO").len() == 2
    });
    let edit = last(&tv, "EDIT_TRACKS_INFO");
    assert_eq!(edit["activeTrackIds"], serde_json::json!([1]));
    assert!(edit["textTrackStyle"]["fontScale"].is_number(), "{edit}");
    assert_eq!(
        sent(&tv, "LOAD").len(),
        2,
        "the same subtitles turn off and on without loading again"
    );
}

#[gpui::test]
fn other_subtitles_load_it_again_with_them(cx: &mut TestAppContext) {
    // The Matroska file with a French SRT beside it.
    let dir = crate::files::test_folder("chromecast");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("clip-subs.mkv");
    std::fs::copy(testing::fixture("clip-subs.mkv"), &file).unwrap();
    std::fs::write(
        dir.join("clip-subs.fr.srt"),
        "1\n00:00:00,200 --> 00:00:01,000\nPremier\n",
    )
    .unwrap();
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, file.to_str().unwrap(), true);
    let view = block(window, &cx);
    let beside = view.read_with(&cx, |view, _| {
        let info = view.player().info().unwrap();
        info.tracks(TrackKind::Subtitle)
            .find(|track| track.file.is_some())
            .map(|track| track.index)
            .expect("the SRT beside it")
    });
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(2), cx);
    });
    cast(&mut cx, &tv);
    let track = |load: &Value| load["media"]["tracks"][0].clone();
    assert_eq!(track(&last(&tv, "LOAD"))["language"], "en");

    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(beside), cx);
    });
    wait(&mut cx, "it to be given it again with them", |_| {
        sent(&tv, "LOAD").len() == 2
    });
    let french = track(&last(&tv, "LOAD"));
    assert_eq!(french["language"], "fr");
    let (_, vtt) = get(french["trackContentId"].as_str().unwrap());
    assert!(
        String::from_utf8(vtt).unwrap().contains("Premier"),
        "the file's cues, not the track's"
    );
    assert!(sent(&tv, "EDIT_TRACKS_INFO").is_empty());
}

#[gpui::test]
fn a_sami_files_language_is_cast_alone(cx: &mut TestAppContext) {
    let dir = crate::files::test_folder("chromecast-sami");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("clip-subs.mkv");
    std::fs::copy(testing::fixture("clip-subs.mkv"), &file).unwrap();
    std::fs::write(
        dir.join("clip-subs.smi"),
        "<SAMI>\n<HEAD>\n<STYLE TYPE=\"text/css\">\n<!--\n\
         .KRCC { Name: Korean; lang: ko-KR; }\n\
         .ENCC { Name: English; lang: en-US; }\n\
         -->\n</STYLE>\n</HEAD>\n<BODY>\n\
         <SYNC Start=200><P Class=KRCC>안녕<P Class=ENCC>Hello\n\
         <SYNC Start=1000><P Class=KRCC>&nbsp;<P Class=ENCC>&nbsp;\n\
         </BODY>\n</SAMI>\n",
    )
    .unwrap();
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, file.to_str().unwrap(), true);
    let view = block(window, &cx);
    let english = view.read_with(&cx, |view, _| {
        let info = view.player().info().unwrap();
        info.tracks(TrackKind::Subtitle)
            .find(|track| track.class.as_deref() == Some("ENCC"))
            .map(|track| track.index)
            .expect("English beside it")
    });
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(english), cx);
    });
    cast(&mut cx, &tv);
    let track = last(&tv, "LOAD")["media"]["tracks"][0].clone();
    assert_eq!(track["language"], "en-US");
    let (_, vtt) = get(track["trackContentId"].as_str().unwrap());
    let vtt = String::from_utf8(vtt).unwrap();
    assert!(vtt.contains("Hello") && !vtt.contains("안녕"), "{vtt}");
}

#[gpui::test]
fn a_subtitle_files_second_stream_is_cast_as_itself(cx: &mut TestAppContext) {
    let srt = |text| format!("1\n00:00:00,200 --> 00:00:01,000\n{text}\n");
    let (english, french) = (srt("Hello"), srt("Bonjour"));
    let mks = media::testing::made::made_from(
        "ffmpeg",
        "cast/two-languages.mks",
        &[("en.srt", &english), ("fr.srt", &french)],
        &[
            "-i", "en.srt", "-i", "fr.srt", "-map", "0", "-map", "1", "-c:s", "srt", "-f",
            "matroska",
        ],
    );
    let dir = crate::files::test_folder("chromecast-mks");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("clip-subs.mkv");
    std::fs::copy(testing::fixture("clip-subs.mkv"), &file).unwrap();
    std::fs::copy(mks, dir.join("clip-subs.mks")).unwrap();
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, file.to_str().unwrap(), true);
    let view = block(window, &cx);
    let second = view.read_with(&cx, |view, _| {
        let info = view.player().info().unwrap();
        info.tracks(TrackKind::Subtitle)
            .find(|track| track.file.as_ref().is_some_and(|file| file.stream == 1))
            .map(|track| track.index)
            .expect("its second stream beside it")
    });
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, Some(second), cx);
    });
    cast(&mut cx, &tv);
    let track = last(&tv, "LOAD")["media"]["tracks"][0].clone();
    let (_, vtt) = get(track["trackContentId"].as_str().unwrap());
    let vtt = String::from_utf8(vtt).unwrap();
    assert!(vtt.contains("Bonjour") && !vtt.contains("Hello"), "{vtt}");
}

#[gpui::test]
fn captions_the_videos_packets_carry_are_cast_beside_it(cx: &mut TestAppContext) {
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, "clip-eia608.mp4", true);
    let view = block(window, &cx);
    let captions = |cx: &VisualTestContext| {
        view.read_with(cx, |view, _| {
            let info = view.player().info()?;
            info.tracks(TrackKind::Subtitle)
                .find(|track| track.captions.is_some())
                .map(|track| track.index)
        })
    };
    wait(&mut cx, "the captions' track", |cx| captions(cx).is_some());
    let index = captions(&cx);
    view.update(&mut cx, |view, cx| {
        view.select_track(TrackKind::Subtitle, index, cx);
    });
    cast(&mut cx, &tv);
    let track = last(&tv, "LOAD")["media"]["tracks"][0].clone();
    let (_, vtt) = get(track["trackContentId"].as_str().unwrap());
    let vtt = String::from_utf8(vtt).unwrap();
    assert!(
        vtt.contains("00:00:00.520 --> 00:00:01.000") && vtt.contains("HI"),
        "{vtt}"
    );
}

/// Cast `clip.mp4` to a TV and end it there as `end` does: the block's
/// cast ends too, leaving what plays there as it is.
fn ends_the_cast(cx: &mut TestAppContext, end: impl FnOnce(&FakeDevice)) {
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, "clip.mp4", true);
    let view = block(window, &cx);
    cast(&mut cx, &tv);
    wait(&mut cx, "the block to say where it plays", |cx| {
        shows(cx, "play-here")
    });

    end(&tv);
    wait(&mut cx, "the cast to end", |cx| {
        view.read_with(cx, |view, _| view.casting().is_none())
    });
    assert!(
        tv.state().received(RECEIVER, "STOP").is_empty(),
        "what's there now is left to play"
    );
}

#[gpui::test]
fn something_else_cast_there_ends_the_cast(cx: &mut TestAppContext) {
    ends_the_cast(cx, FakeDevice::replace);
}

#[gpui::test]
fn the_app_closing_there_ends_the_cast(cx: &mut TestAppContext) {
    ends_the_cast(cx, FakeDevice::close_app);
}

#[gpui::test]
fn another_app_launched_there_ends_the_cast(cx: &mut TestAppContext) {
    ends_the_cast(cx, FakeDevice::launch_another_app);
}

#[gpui::test]
fn the_device_going_away_ends_the_cast(cx: &mut TestAppContext) {
    ends_the_cast(cx, FakeDevice::go_away);
}

/// What it plays goes idle, for `reason`.
fn idle(tv: &FakeDevice, reason: &'static str) {
    let mut state = tv.state();
    let playing = state.playing.as_mut().unwrap();
    playing.state = "IDLE";
    playing.idle_reason = Some(reason);
}

#[gpui::test]
fn it_stopped_there_ends_the_cast(cx: &mut TestAppContext) {
    ends_the_cast(cx, |tv| idle(tv, "CANCELLED"));
}

#[gpui::test]
fn it_failing_to_play_it_ends_the_cast(cx: &mut TestAppContext) {
    ends_the_cast(cx, |tv| idle(tv, "ERROR"));
}

/// The first cast to a TV keeps the certificate it showed, which it's
/// known by from then on.
#[gpui::test]
fn the_first_cast_to_a_tv_keeps_the_certificate_it_shows(cx: &mut TestAppContext) {
    let tv = FakeDevice::start(Kind::Tv);
    let id = tv.device().id;
    let certificates = Arc::new(Certificates::load(&Folder::default()));
    let (_window, mut cx) = start_knowing(cx, &tv, Arc::clone(&certificates), "clip.mp4", false);
    assert_eq!(certificates.known(&id), None);
    cast(&mut cx, &tv);
    let known = certificates.known(&id).expect("kept");
    let again = chromecast::Session::connect(&tv.device(), Some(known));
    assert!(again.is_ok(), "the TV's own");
}

/// A TV that shows another certificate than the one kept for it may be
/// something posing as it: it's sent nothing, and the user is asked
/// whether to trust it. Not trusted, it's left be; trusted, it's cast to,
/// and known by the one it showed.
#[gpui::test]
fn a_tv_showing_another_certificate_is_cast_to_only_once_trusted(cx: &mut TestAppContext) {
    let tv = FakeDevice::start(Kind::Tv);
    let id = tv.device().id;
    let certificates = Arc::new(Certificates::load(&Folder::default()));
    let before = Fingerprint([7; 32]);
    certificates.keep(&id, "Fake TV", before);
    let (window, mut cx) = start_knowing(cx, &tv, Arc::clone(&certificates), "clip.mp4", false);
    let view = block(window, &cx);
    let casting =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.casting().cloned());

    click(&mut cx, "cast");
    click(&mut cx, "cast-0");
    wait(&mut cx, "the user to be asked", |cx| {
        cx.has_pending_prompt()
    });
    let (question, detail) = cx.pending_prompt().unwrap();
    assert_eq!(question, "Trust Fake TV?");
    assert!(detail.contains("another certificate"), "{detail}");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(casting(&mut cx), None);
    assert!(tv.state().received.is_empty(), "sent nothing");
    assert_eq!(certificates.known(&id), Some(before));

    click(&mut cx, "cast");
    click(&mut cx, "cast-0");
    wait(&mut cx, "the user to be asked again", |cx| {
        cx.has_pending_prompt()
    });
    cx.simulate_prompt_answer("Trust");
    wait(&mut cx, "the TV to be given it", |_| {
        !sent(&tv, "LOAD").is_empty()
    });
    assert_eq!(casting(&mut cx).map(|device| device.id), Some(id.clone()));
    let known = certificates.known(&id).expect("kept");
    assert_ne!(known, before, "the one it showed");
}

/// A TV that proves it's the one Plays knows is cast to unasked as it shows
/// another certificate, as each does every few days.
#[gpui::test]
fn a_tv_that_makes_another_certificate_is_still_the_same(cx: &mut TestAppContext) {
    let before = FakeDevice::proven(Kind::Tv);
    let id = before.device().id;
    let (session, _events) = chromecast::Session::connect(&before.device(), None).unwrap();
    let known = session.identity();
    drop((session, before));
    let certificates = Arc::new(Certificates::load(&Folder::default()));
    certificates.keep(&id, "Fake TV", known);

    let tv = FakeDevice::proven(Kind::Tv);
    let (_window, mut cx) = start_knowing(cx, &tv, Arc::clone(&certificates), "clip.mp4", false);
    cast(&mut cx, &tv);
    assert!(!cx.has_pending_prompt(), "nothing to ask");
    assert_eq!(certificates.known(&id), Some(known));
}

/// A playlist cast to a TV goes on with it: the TV has the next file before
/// the one it plays ends, goes on to that by itself, and the block with it,
/// loaded once.
#[gpui::test]
fn a_playlist_goes_on_with_the_tv(cx: &mut TestAppContext) {
    let tv = FakeDevice::start(Kind::Tv);
    let (window, mut cx) = start(cx, &tv, "clip.mp4", true);
    let view = block(window, &cx);
    let next = testing::fixture("clip-one-key.mp4");
    let added = view.update(&mut cx, |view, cx| {
        view.add_to_playlist(vec![media::Source::File(next.clone())], None, cx)
    });
    cx.run_until_parked();
    drop(added);
    cast(&mut cx, &tv);
    wait(&mut cx, "the TV to be given the next", |_| {
        !sent(&tv, "QUEUE_INSERT").is_empty()
    });
    let item = &last(&tv, "QUEUE_INSERT")["items"][0];
    assert_eq!(item["media"]["metadata"]["title"], "clip-one-key.mp4");
    let url = item["media"]["contentId"].as_str().unwrap();
    let (status, body) = get(url);
    assert_eq!((status, body), (200, std::fs::read(&next).unwrap()));

    tv.go_on();
    wait(&mut cx, "the block to go on", |cx| {
        view.read_with(cx, |view, _| view.file() == Some(&next))
    });
    wait(&mut cx, "the block to hear it", |cx| {
        view.read_with(cx, |view, _| view.is_playing())
    });
    assert_eq!(sent(&tv, "LOAD").len(), 1);
    assert!(sent(&tv, "STOP").is_empty());
    let state = tv.state();
    assert_eq!(state.playing.as_ref().unwrap().media["contentId"], url);
}
