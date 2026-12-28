use super::*;
use crate::testing::fixture;
use crate::testing::made::media;

/// What's heard of stream `stream` of the fixture `name` in `layout`: how many
/// frames, and where each piece starts.
fn heard(name: &str, stream: usize, layout: ChannelLayout) -> Result<(usize, Vec<Option<f64>>)> {
    let mut listening = Listening::open(&fixture(name), stream, layout, None)?;
    let (mut frames, mut starts) = (0, Vec::new());
    let ended = listening.hear(&AtomicBool::new(false), |at, sound| {
        frames += sound.len() / layout.channels() as usize;
        starts.push(at);
        ControlFlow::Continue(())
    })?;
    assert!(ended);
    Ok((frames, starts))
}

#[test]
fn a_whole_sound_is_heard_from_its_start_to_its_end() {
    for layout in [ChannelLayout::MONO, ChannelLayout::STEREO] {
        let (frames, starts) = heard("tone.m4a", 0, layout).unwrap();
        let listening = Listening::open(&fixture("tone.m4a"), 0, layout, None).unwrap();
        let seconds = frames as f64 / f64::from(listening.rate());
        assert!((seconds - 1.0).abs() < 0.05, "{seconds} s");
        assert!(
            starts
                .windows(2)
                .all(|pair| pair[0].unwrap() < pair[1].unwrap())
        );
    }
}

#[test]
fn the_sound_of_a_video_is_heard_without_its_picture() {
    let (frames, starts) = heard("clip.mp4", 1, ChannelLayout::STEREO).unwrap();
    assert!(frames > 0 && !starts.is_empty());
}

#[test]
fn it_goes_on_from_where_its_sent_and_stops_once_it_has_heard_enough() {
    let mut listening =
        Listening::open(&fixture("clip.mp4"), 1, ChannelLayout::STEREO, None).unwrap();
    let duration = listening.duration().unwrap();
    let stop = AtomicBool::new(false);
    let first = |listening: &mut Listening| {
        let mut starts = Vec::new();
        let ended = listening
            .hear(&stop, |at, _| {
                starts.push(at.unwrap());
                ControlFlow::Break(())
            })
            .unwrap();
        assert!(!ended);
        assert_eq!(starts.len(), 1, "no more than it wanted");
        starts[0]
    };
    let start = first(&mut listening);
    listening.seek(duration * 0.9).unwrap();
    let later = first(&mut listening);
    assert!(later > start, "{later} after {start}");
    listening.seek(0.0).unwrap();
    assert!(first(&mut listening) <= later);
}

#[test]
fn what_isnt_sound_or_isnt_there_isnt_heard() {
    let stereo = ChannelLayout::STEREO;
    assert!(heard("clip.mp4", 0, stereo).is_err(), "a picture");
    assert!(heard("clip.mp4", 9, stereo).is_err(), "no such stream");
    assert!(heard("clip.srt", 0, stereo).is_err(), "subtitles");
    assert!(heard("no-such-file.mp4", 0, stereo).is_err());
}

#[test]
fn told_to_stop_it_stops() {
    let mut listening =
        Listening::open(&fixture("tone.m4a"), 0, ChannelLayout::MONO, None).unwrap();
    let stop = AtomicBool::new(false);
    let mut pieces = 0;
    let done = listening.hear(&stop, |_, _| {
        pieces += 1;
        stop.store(true, Ordering::Relaxed);
        ControlFlow::Continue(())
    });
    assert!(done.is_err());
    assert_eq!(pieces, 1);
}

#[test]
fn damaged_packets_are_read_past_but_not_for_ever() {
    use ffmpeg::Error::{Eof, Exit, InvalidData};

    // How many reads it takes, and whether there's a packet.
    let read = |damaged, then: Result<(), ffmpeg::Error>| {
        let mut reads = 0;
        let has_packet = reads_past_damage(|| {
            reads += 1;
            if reads <= damaged {
                Err(InvalidData)
            } else {
                then
            }
        });
        (reads, has_packet)
    };
    assert_eq!(read(0, Ok(())), (1, true));
    assert_eq!(read(MAX_DAMAGED, Ok(())), (MAX_DAMAGED + 1, true));
    assert_eq!(read(u32::MAX, Ok(())), (MAX_DAMAGED + 1, false));
    assert_eq!(read(0, Err(Eof)), (1, false));
    assert_eq!(read(2, Err(Exit)), (3, false));
}

/// A file whose timestamps start late, as one of a TV recording does, goes on
/// from where in the sound it's sent, not where in the timestamps.
#[test]
fn a_seek_counts_from_where_the_sound_starts() {
    let sine = "sine=frequency=440:duration=4";
    let path = media(
        "late.ts",
        &["-f", "lavfi", "-i", sine, "-output_ts_offset", "100"],
    );
    let mut listening = Listening::open(&path, 0, ChannelLayout::MONO, None).unwrap();
    let start = listening.start;
    assert!(start > 100.0, "{start}");
    listening.seek(2.0).unwrap();
    let mut at = None;
    let heard = listening.hear(&AtomicBool::new(false), |start, _| {
        at = start;
        ControlFlow::Break(())
    });
    assert!(!heard.unwrap());
    let into = at.unwrap() - start;
    assert!((1.0..=2.1).contains(&into), "{into} s into it");
}

/// Of two sounds of one kind, only the one asked for is heard, also at the
/// start, where both were read as the file opened.
#[test]
fn another_sound_of_the_file_isnt_heard() {
    let tone = "aevalsrc=exprs='0.5*sin(2*PI*440*t)':s=48000:d=1";
    let silence = "anullsrc=r=48000:cl=mono:d=1";
    let mut args = vec!["-f", "lavfi", "-i", tone, "-f", "lavfi", "-i", silence];
    args.extend(["-map", "0", "-map", "1", "-c:a", "aac"]);
    let path = media("two-sounds.m4a", &args);
    let heard = |stream| {
        let mut listening = Listening::open(&path, stream, ChannelLayout::MONO, None).unwrap();
        let (mut frames, mut loudest) = (0, 0.0f32);
        listening
            .hear(&AtomicBool::new(false), |_, sound| {
                frames += sound.len();
                loudest = sound.iter().fold(loudest, |most, x| most.max(x.abs()));
                ControlFlow::Continue(())
            })
            .unwrap();
        (frames, loudest)
    };
    let ((tone, loud), (silence, quiet)) = (heard(0), heard(1));
    assert_eq!(tone, silence, "each as long as it is");
    assert!(loud > 0.4 && quiet < 0.001, "{loud} and {quiet}");
}
