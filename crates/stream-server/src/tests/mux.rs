use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;

use ffmpeg::media::Type;

use super::*;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

/// Counts the fresh allocations each thread makes, to see what is
/// copied: growing what was allocated isn't counted.
struct Counted;

// SAFETY: allocating is left to the system's allocator.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATED.try_with(|allocated| allocated.set(allocated.get() + layout.size()));
        // SAFETY: as the caller asked.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as the caller asked.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as the caller asked.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;

fn allocated() -> usize {
    ALLOCATED.with(Cell::get)
}

#[test]
fn the_sink_goes_back_to_put_things_right_but_not_into_what_it_handed_over() {
    let mut sink = Sink::default();
    assert!(sink.write(b"size....box"));
    assert_eq!(sink.seek(0, SEEK_SET), 0);
    assert!(sink.write(b"SIZE"));
    assert_eq!(sink.seek(0, SEEK_END), 11);
    assert!(sink.write(b"!"));
    assert_eq!(sink.seek(0, ffi::AVSEEK_SIZE), 12);
    assert_eq!(sink.take(), b"SIZE....box!");
    assert!(sink.write(b"next"));
    assert_eq!(sink.seek(-2, SEEK_CUR), 14);
    assert!(sink.write(b"XT"));
    // Before what was handed over.
    assert!(sink.seek(4, SEEK_SET) < 0);
    assert_eq!(sink.seek(18, SEEK_SET | ffi::AVSEEK_FORCE), 18);
    assert!(sink.write(b"."));
    assert_eq!(sink.take(), b"neXT\0\0.");
    assert_eq!(sink.seek(0, ffi::AVSEEK_SIZE), 19);
}

#[test]
fn the_sink_hands_over_no_room_to_spare_and_makes_room_for_as_much_again() {
    let mut sink = Sink::default();
    for _ in 0..100 {
        assert!(sink.write(&[7; 10]));
    }
    let first = sink.take();
    assert_eq!(
        (first.len(), first.capacity()),
        (1000, 1000),
        "not the room it grew to"
    );
    assert!(sink.write(b"x"));
    assert!(sink.bytes.capacity() >= 1000, "{}", sink.bytes.capacity());
    for _ in 0..10 {
        assert!(sink.write(&[7; 10]));
    }
    let shorter = sink.take();
    assert_eq!((shorter.len(), shorter.capacity()), (101, 101));
    // Nothing written, nothing handed over, and no room made for it.
    assert!(sink.take().is_empty());
    assert!(sink.write(b"y"));
    assert!(sink.bytes.capacity() < 101, "{}", sink.bytes.capacity());
}

#[test]
fn hands_over_what_it_wrote_without_copying_it() {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip-ip.mkv");
    let input = ffmpeg_safe::input_file(&path).expect("the fixture");
    let stream = input.streams().best(Type::Video).expect("video");
    let time_base = Rational::new(1, 25);
    let mut muxer = Muxer::new(
        Format::Fmp4,
        &[OutStream {
            parameters: stream.parameters(),
            time_base,
            dolby_vision: false,
        }],
    )
    .expect("a muxer");
    muxer.write_header().expect("the header");
    // Eight megabytes of picture, as copied video's segments can be.
    let picture = vec![0_u8; 512 * 1024];
    for frame in 0..16 {
        let mut packet = Packet::copy(&picture);
        packet.set_pts(Some(frame));
        packet.set_dts(Some(frame));
        packet.set_duration(1);
        if frame == 0 {
            packet.set_flags(ffmpeg::packet::Flags::KEY);
        }
        muxer.write(packet, 0).expect("a packet");
    }
    let before = allocated();
    let segment = muxer.cut().expect("the segment");
    let copied = allocated() - before;
    assert!(segment.len() >= 16 * picture.len(), "{}", segment.len());
    assert!(
        copied < segment.len() / 8,
        "{copied} bytes allocated to hand over {}",
        segment.len()
    );
}

#[test]
fn a_packet_of_a_stream_it_hasnt_isnt_written() {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip-ip.mkv");
    let input = ffmpeg_safe::input_file(&path).expect("the fixture");
    let stream = input.streams().best(Type::Video).expect("video");
    let mut muxer = Muxer::new(
        Format::Fmp4,
        &[OutStream {
            parameters: stream.parameters(),
            time_base: Rational::new(1, 25),
            dolby_vision: false,
        }],
    )
    .expect("a muxer");
    muxer.write_header().expect("the header");
    assert!(muxer.time_base(0).is_some());
    assert_eq!(muxer.time_base(1), None);
    let mut packet = Packet::copy(&[0; 16]);
    packet.set_pts(Some(0));
    packet.set_dts(Some(0));
    let err = muxer.write(packet, 1).expect_err("no stream 1");
    assert!(err.to_string().contains("no stream 1"), "{err}");
}

/// When the packets of MPEG-TS `segment` show and are decoded, in ticks of
/// 90 kHz less the muxer's offset.
fn times_in(segment: &[u8], name: &str) -> Vec<(i64, i64)> {
    let path = std::env::temp_dir().join(format!("mux-{name}-{}.ts", std::process::id()));
    std::fs::write(&path, segment).unwrap();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let offset = (OFFSET * 90_000.0).round() as i64;
    let times = (input.packets())
        .map(|(_, packet)| {
            let pts = packet.pts().unwrap();
            (pts - offset, packet.dts().unwrap_or(pts) - offset)
        })
        .collect();
    std::fs::remove_file(&path).ok();
    times
}

/// A muxer of clip-ip.mkv's video in MPEG-TS, given each packet's times in
/// ticks of 90 kHz, and the segment it makes of them.
fn written(times: &[(i64, i64)]) -> Result<Vec<u8>, Error> {
    crate::init();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip-ip.mkv");
    let mut input = ffmpeg_safe::input_file(&path).expect("the fixture");
    let stream = input.streams().best(Type::Video).expect("video");
    let (index, parameters) = (stream.index(), stream.parameters().clone());
    let mut muxer = Muxer::new(
        Format::Ts,
        &[OutStream {
            parameters,
            time_base: Rational::new(1, 90_000),
            dolby_vision: false,
        }],
    )?;
    muxer.write_header()?;
    let packets = (input.packets()).filter(|(stream, _)| stream.index() == index);
    for ((_, mut packet), (pts, dts)) in packets.zip(times) {
        packet.set_pts(Some(*pts));
        packet.set_dts(Some(*dts));
        muxer.write(packet, 0)?;
    }
    muxer.cut()
}

/// Frames said to show before they're decoded, as every other one of some
/// old streams is, are written, each after the one before; the others' times
/// are left as they are.
#[test]
fn frames_said_to_show_before_theyre_decoded_are_written() {
    let times = [
        (0, -3000),
        (6000, 3000),
        (3000, 6000),
        (12_000, 9000),
        (9000, 12_000),
        // Far off, and with no room before the next one.
        (12_001, 15_000),
        (18_000, 15_001),
        (15_000, 15_002),
    ];
    let segment = written(&times).expect("each written");
    let expected = [
        (0, -3000),
        (6000, 3000),
        (3001, 3001),
        (12_000, 9000),
        (9001, 9001),
        (12_001, 12_001),
        (18_000, 15_001),
        (15_002, 15_002),
    ];
    assert_eq!(times_in(&segment, "before"), expected);
}

/// Fragmented MP4 keeps Dolby Vision's configuration where asked, profile
/// 20's in a `dvwC` box, its sample entry `dvh1` as its base layer shows
/// nothing alone; else it's plain HEVC, `hvc1`, with none.
#[test]
fn writes_dolby_visions_configuration_only_where_its_kept() {
    crate::init();
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip-dv-ipt.mp4");
    let has = |bytes: &[u8], name: &[u8; 4]| bytes.windows(4).any(|at| at == name);
    for kept in [true, false] {
        let mut input = ffmpeg_safe::input_file(&path).expect("the fixture");
        let stream = input.streams().best(Type::Video).expect("video");
        let (index, time_base) = (stream.index(), stream.time_base());
        let mut muxer = Muxer::new(
            Format::Fmp4,
            &[OutStream {
                parameters: stream.parameters(),
                time_base,
                dolby_vision: kept,
            }],
        )
        .expect("a muxer");
        muxer.write_header().expect("the header");
        for (stream, packet) in input.packets() {
            if stream.index() == index {
                muxer.write(packet, 0).expect("a packet");
            }
        }
        muxer.cut().expect("the segment");
        let init = muxer.take_init().expect("the init segment");
        assert_eq!(has(&init, b"dvh1"), kept);
        assert_eq!(has(&init, b"dvwC"), kept);
        assert_eq!(has(&init, b"hvc1"), !kept);
        assert!(!has(&init, b"dvcC") && !has(&init, b"dvvC"));
    }
}
