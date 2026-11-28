use ffmpeg_next::codec::subtitle::Rect;
use ffmpeg_next::{Rational, Subtitle};

use super::*;
use crate::{ass_line, subtitle_decoder};

/// A pop-on caption of "HI", pair by pair, with their parity bits: its
/// loading resumed, its letters, and its end, which shows it.
const HI: [[u8; 3]; 3] = [[0xFC, 0x94, 0x20], [0xFC, 0xC8, 0x49], [0xFC, 0x94, 0x2F]];

#[test]
fn the_eia_608_decoder_reads_a_pictures_pairs() {
    crate::init().unwrap();
    let time_base = Rational::new(1, 90_000);
    let mut decoder = subtitle_decoder(&caption_parameters(), time_base, None, None).unwrap();
    let mut packet = CaptionPacket::default();
    let mut shown = Vec::new();
    for (at, pair) in HI.iter().enumerate() {
        let mut subtitle = Subtitle::new();
        let pts = 3003 * i64::try_from(at).unwrap();
        if decoder.decode(packet.of(pair, pts), &mut subtitle).unwrap() {
            for rect in subtitle.rects() {
                if let Rect::Ass(ass) = rect {
                    shown.push((at, ass_line(&ass).into_owned()));
                }
            }
        }
        // SAFETY: frees what the decoder allocated for this subtitle.
        unsafe { ffi::avsubtitle_free(subtitle.as_mut_ptr()) };
    }
    // Shown at its end's picture.
    let (at, line) = shown.last().expect("a caption");
    assert!(line.ends_with("HI"), "{line}");
    assert_eq!(*at, 2);
}

#[test]
fn a_packet_holds_a_pictures_pairs_and_zeros_after() {
    let mut packet = CaptionPacket::default();
    let all = HI.concat();
    assert_eq!(&packet.of(&all, 1).data().unwrap()[..9], &all[..]);
    let made = packet.of(&HI[1], 2);
    assert_eq!(made.pts(), Some(2));
    assert_eq!(made.data().unwrap().len(), 96);
    assert_eq!(&made.data().unwrap()[..3], &HI[1]);
    assert!(made.data().unwrap()[3..].iter().all(|byte| *byte == 0));
    // Its first 32 pairs, of more.
    let many: Vec<u8> = (0..120).map(|byte| byte as u8 | 1).collect();
    assert_eq!(packet.of(&many, 3).data().unwrap(), &many[..96]);
}
