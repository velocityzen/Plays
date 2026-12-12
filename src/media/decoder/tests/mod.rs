use std::sync::Arc;

use ffmpeg::Rational;
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use super::captions::tests::captioned;
use super::decoders::Decoders;
use super::decoders::tests::{frame_at, playing};
use super::demux::{Demuxer, FILE_READ_AHEAD, Packets};
use super::video::VideoDecoder;
use super::{
    DecodeOptions, MediaInfo, Rest, Seek, SeekMode, Session, Shared, StreamInfo, decode_video,
    waits,
};
use crate::media::source::Source;
use crate::testing::fixture;

const OPTIONS: DecodeOptions = DecodeOptions {
    max_short_side: None,
    hardware: false,
    live_recording: 0,
};

#[test]
fn a_video_is_wide_by_its_size_and_its_pixels_shape_or_where_unknown() {
    let input = ffmpeg_safe::input_file(&captioned()).unwrap();
    let mut stream = StreamInfo::of(&input.stream(0).unwrap());
    // 160×120.
    assert!(!stream.wide());
    stream.aspect = Some(Rational::new(16, 9));
    assert!(stream.wide());
    stream.aspect = None;
    stream.parameters = ffmpeg::codec::Parameters::new();
    assert!(stream.wide());
}

/// A scrub while the one before is decoding its way to its frame waits
/// for that frame, taking its number for it and for what's read: so a drag
/// faster than frames decode shows some. Not one a little ahead of where
/// decoding is, which decodes on; nor once that frame is there, the end
/// reached, for a seek's decoding, before the scrub's landed, while the
/// demuxer seeks, or with no picture.
#[test]
fn a_scrub_waits_for_the_one_decoding_to_its_frame() {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(&input, OPTIONS, &Source::File(clip));
    let picture = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    decoders.video = Some(VideoDecoder::new(&picture, None, false).unwrap());
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.reset_queues(shared.serial());
    let demuxer = Demuxer {
        packets: Mutex::new(Packets::new(shared.serial())),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: shared.clone(),
        publishes: false,
    };
    // Decoding its way to 19 s.
    let mut session = Session {
        shared: &shared,
        name: "clip.mp4",
        serial: shared.serial(),
        seek_target: Some(19.0),
        settled: true,
        scrub: true,
        start_offset: None,
        captions_wait: false,
    };

    for time in [25.0, 3.0] {
        let serial = shared.new_serial();
        assert!(shared.frames().is_none(), "queued for the scrub before");
        assert!(
            waits(&mut session, &decoders, &demuxer, time, serial),
            "{time}"
        );
        assert_eq!(session.serial, serial);
        assert_eq!(demuxer.packets.lock().serial, serial);
        assert!(
            shared.frames().is_some(),
            "{time}: its frame is the new one's"
        );
    }

    let serial = shared.new_serial();
    let none_waits = |session: &mut Session, decoders: &Decoders, why: &str| {
        assert!(!waits(session, decoders, &demuxer, 25.0, serial), "{why}");
        assert_ne!(session.serial, serial, "{why}");
        assert_ne!(demuxer.packets.lock().serial, serial, "{why}");
    };
    assert!(!waits(&mut session, &decoders, &demuxer, 20.0, serial));
    let video = decoders.video.as_mut().unwrap();
    video.reached = true;
    none_waits(&mut session, &decoders, "its frame there");
    let video = decoders.video.as_mut().unwrap();
    video.reached = false;
    video.finished = true;
    none_waits(&mut session, &decoders, "the end reached");
    decoders.video.as_mut().unwrap().finished = false;
    session.scrub = false;
    none_waits(&mut session, &decoders, "a seek's decoding");
    session.scrub = true;
    session.settled = false;
    none_waits(&mut session, &decoders, "not landed");
    session.settled = true;
    demuxer.packets.lock().seek = Some(Seek {
        target: 0,
        serial: session.serial,
        mode: SeekMode::Scrub,
    });
    none_waits(&mut session, &decoders, "the demuxer seeking");
    demuxer.packets.lock().seek = None;
    decoders.video = None;
    none_waits(&mut session, &decoders, "no picture");
    decoders.video = Some(VideoDecoder::new(&picture, None, false).unwrap());
    assert!(
        waits(&mut session, &decoders, &demuxer, 25.0, serial),
        "and again"
    );
}

/// The session of a player `playing` set up, landed, its media known,
/// its packets read for the seek it's at.
fn landed<'a>(shared: &'a Shared, demuxer: &Demuxer) -> Session<'a> {
    shared.set_info(MediaInfo::default());
    demuxer.packets.lock().serial = shared.serial();
    Session {
        shared,
        name: "clip.mp4",
        serial: shared.serial(),
        seek_target: None,
        settled: true,
        scrub: false,
        start_offset: None,
        captions_wait: false,
    }
}

#[test]
fn woken_on_it_decodes_past_the_frames_queued_however_full_the_queue_then_waits_for_room() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let most = decoders.video.as_ref().unwrap().max_queued_frames();
    shared.queue((2..most).map(|frame| frame_at(frame as f64 * 0.04)));
    assert_eq!(shared.queued_frames(), most);
    let mut session = landed(&shared, &demuxer);
    assert!(
        !decode_video(&mut session, &mut decoders, &demuxer),
        "no room"
    );

    // Woken on, paused, as the pointer reaches the controls.
    decoders.video.as_mut().unwrap().skip_to = Some(0.12);
    let mut decoded = 0;
    while decoders.video.as_ref().unwrap().skip_to.is_some() {
        assert!(
            decode_video(&mut session, &mut decoders, &demuxer),
            "waits for room after {decoded} packets"
        );
        decoded += 1;
    }
    assert_eq!(shared.queued_frames(), most + 1, "the frame after them");
    assert!(
        !decode_video(&mut session, &mut decoders, &demuxer),
        "past them"
    );
}

#[test]
fn it_never_rests_while_its_clock_runs() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let mut session = landed(&shared, &demuxer);
    shared.queue(std::iter::empty());
    while decode_video(&mut session, &mut decoders, &demuxer) {}
    assert!(shared.queued_until().is_some_and(|until| until > 0.2));
    shared.rest_after(
        std::time::Duration::ZERO,
        std::time::Duration::from_secs(60),
    );
    let mut rest = Rest::default();
    let rests = |rest: &mut Rest, decoders: &mut Decoders| {
        (0..5).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            rest.note(false, decoders, &demuxer, &shared);
            decoders.rests()
        })
    };
    shared.clock().start();
    assert!(!rests(&mut rest, &mut decoders), "rested playing");
    shared.clock().pause();
    assert!(rests(&mut rest, &mut decoders), "paused, it rests");
}
