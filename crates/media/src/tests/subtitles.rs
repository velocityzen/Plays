use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use subtitles::ass::{self, Moment};
use subtitles::mov_text::{SCROLL_IN, SCROLL_OUT};
use subtitles::testing::{
    mov_text_entry, mov_text_mp4, mov_text_mp4_on, mov_text_sample, pgs, pgs_cropped, pgs_shown,
};
use subtitles::webvtt::{CueBox, Region};
use subtitles::{Align, Cue, Fonts, Marquee, Placement, ScrollDirection, Span, Text};

use super::SubtitleDecoder;
use crate::external::{Due, SubtitleFile, Video};
use crate::testing::made;
use crate::testing::test_folder;

/// The one cue `due` gives, if any.
pub fn cue_of(due: Due<'_>, decoder: &mut SubtitleDecoder, offset: f64) -> Option<Cue> {
    let mut given = None;
    due.cues(decoder, offset, |cue| given = Some(cue));
    given
}

/// The cues of a subtitle file named `name`, made of `contents`.
fn cues(name: &str, contents: &str) -> Vec<Cue> {
    let folder = test_folder(name);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    fs::write(&path, contents).unwrap();
    cues_of(&path, &Video::default())
}

/// The cues of the subtitle file at `path`, beside `video`.
fn cues_of(path: &Path, video: &Video) -> Vec<Cue> {
    let (mut decoder, mut file) =
        SubtitleFile::open((path, 0), 0, video, &AtomicBool::new(false)).unwrap();
    let mut cues = Vec::new();
    while let Some(due) = file.next(f64::INFINITY) {
        due.cues(&mut decoder, 0.0, |cue| cues.push(cue));
    }
    cues
}

/// The words and times of `cues`, one shown till the next, or for as long
/// as its file doesn't say, ended as a cast ends it: as the next starts,
/// or after 4 seconds.
fn as_cast(cues: &[Cue]) -> Vec<(f64, f64, Vec<Text>)> {
    let next = |at: usize| cues.get(at + 1).map(|next| next.start);
    (cues.iter().enumerate())
        .filter_map(|(at, cue)| {
            let end = cue.end.or_else(|| next(at)).unwrap_or(cue.start + 4.0);
            Some((cue.start, end, cue.content.as_ref()?.texts.clone()))
        })
        .collect()
}

#[test]
fn each_formats_cues_are_the_same_in_a_cast() {
    let folder = test_folder("cues-in-a-cast");
    fs::create_dir_all(&folder).unwrap();
    let ass = "[Script Info]\nPlayResX: 640\nPlayResY: 360\n\n[V4+ Styles]\n\
        Format: Name, Fontname, Fontsize, PrimaryColour, Bold, Alignment\n\
        Style: Default,Arial,20,&H000000FF,-1,8\n\n[Events]\n\
        Format: Layer, Start, End, Style, Text\n\
        Dialogue: 0,0:00:01.00,0:00:02.50,Default,{\\pos(9,9)\\i1}One\\Ntwo\n\
        Dialogue: 0,0:00:03.00,0:00:04.00,Default,{\\k20}Three\n";
    let files = [
        (
            "one.srt",
            "1\n00:00:01,000 --> 00:00:02,500\n<i>One</i> <font color=red>two</font>\n\n\
             2\n00:00:03,000 --> 00:00:04,000\n{\\an8}Three\n\n\
             3\n00:00:05,000 --> 00:00:05,000\nOf no length\n",
        ),
        ("one.ass", ass),
        ("one.ssa", ass),
        (
            "one.vtt",
            "WEBVTT\n\nSTYLE\n::cue(.loud) { color: red }\n\n\
             00:01.000 --> 00:02.500 line:0 position:10%\n<c.loud>One</c> <b>two</b>\n\n\
             00:03.000 --> 00:04.000\nThree\n",
        ),
        (
            "one.smi",
            "<SAMI><BODY>\n<SYNC Start=1000><P Class=ENCC>One<BR>two\n\
             <SYNC Start=2500><P Class=ENCC>&nbsp;\n\
             <SYNC Start=3000><P Class=ENCC>Three\n</BODY></SAMI>\n",
        ),
        (
            "one.sub",
            "{0}{0}{Y:b}{c:$0000FF}\n{25}{60}{y:i}One|two\n{75}{100}Three\n",
        ),
        (
            "one.ttml",
            "<tt xmlns='http://www.w3.org/ns/ttml'><body><div>\
             <p begin='1s' end='2.5s'>One<br/>two</p><p begin='3s' end='4s'>Three</p>\
             </div></body></tt>",
        ),
    ];
    for (name, contents) in files {
        let path = folder.join(name);
        fs::write(&path, contents).unwrap();
        let here = as_cast(&cues_of(&path, &Video::default()));
        assert_eq!(here.len(), 2, "{name}");
        assert_eq!(here, stream_server::testing::cues(&path), "{name}");
    }
    let mp4 = mov_text(&folder, 7, [0xFF, 0, 0, 0xFF], [0, 0]);
    let here = as_cast(&cues_of(&mp4, &Video::default()));
    assert_eq!(here.len(), 1, "MP4 timed text");
    assert_eq!(here, stream_server::testing::cues(&mp4));
}

/// Where the bitmaps of `cues` go, and the shape of the canvas they're
/// fitted to, if they are.
fn bitmaps(cues: &[Cue]) -> Vec<([f32; 4], Option<f32>)> {
    cues.iter()
        .flat_map(|cue| cue.content.iter().flat_map(|content| &content.bitmaps))
        .map(|bitmap| (bitmap.rect, bitmap.fitted))
        .collect()
}

#[track_caller]
fn near(seen: &[([f32; 4], Option<f32>)], expected: ([f32; 4], Option<f32>)) {
    let [(rect, fitted)] = seen else {
        panic!("{seen:?}, not one bitmap");
    };
    assert!(
        rect.iter()
            .zip(expected.0)
            .all(|(a, b)| (a - b).abs() < 1e-4)
            && *fitted == expected.1,
        "{seen:?}, not {expected:?}"
    );
}

#[test]
fn a_pgs_canvas_is_fitted_to_the_pictures_height_and_on_sd_video_its_pixels_are_the_videos() {
    let folder = test_folder("pgs-canvas");
    fs::create_dir_all(&folder).unwrap();
    let on = |name: &str, sup: Vec<u8>, video: (u32, u32)| {
        let path = folder.join(name);
        fs::write(&path, sup).unwrap();
        let video = Video {
            canvas: Some(video),
            ..Video::default()
        };
        bitmaps(&cues_of(&path, &video))
    };
    // A line across the middle half of a 1920×1080 canvas, low.
    let line = || pgs((1920, 1080), (480, 960), (960, 54));
    let placed = [0.25, 960.0 / 1080.0, 0.5, 0.05];
    // On a 1920×800 encode, fitted as it shows.
    near(
        &on("hd.sup", line(), (1920, 800)),
        (placed, Some(16.0 / 9.0)),
    );
    // On 720×576, its pixels the video's: 1.42 times as wide as the video,
    // its middle half from 0.14.
    let sd = [0.144_44, 960.0 / 1080.0, 0.711_11, 0.05];
    near(&on("sd.sup", line(), (720, 576)), (sd, None));
    // An SD canvas on SD video: over all of it, as it's decoded.
    let own = on(
        "own.sup",
        pgs((720, 480), (180, 432), (360, 24)),
        (720, 480),
    );
    near(&own, ([0.25, 0.9, 0.5, 0.05], None));
}

#[test]
fn a_pgs_objects_crop_shows_that_part_where_the_object_goes() {
    let folder = test_folder("pgs-crop");
    fs::create_dir_all(&folder).unwrap();
    let shown = |name: &str, crop| {
        let path = folder.join(name);
        fs::write(
            &path,
            pgs_cropped((720, 480), ((100, 400), (200, 20)), crop),
        )
        .unwrap();
        bitmaps(&cues_of(&path, &Video::default()))
    };
    // 50×8 of a 200×20 box, at (100, 400) of 720×480.
    let part = [100.0 / 720.0, 400.0 / 480.0, 50.0 / 720.0, 8.0 / 480.0];
    near(&shown("part.sup", [10, 5, 50, 8]), (part, Some(1.5)));
    // As much of it as is in the box.
    let edge = [100.0 / 720.0, 400.0 / 480.0, 10.0 / 720.0, 5.0 / 480.0];
    near(&shown("edge.sup", [190, 15, 50, 8]), (edge, Some(1.5)));
    // Read of PGS tracks alone.
    let open = |path: &Path| {
        let stop = AtomicBool::new(false);
        SubtitleFile::open((path, 0), 0, &Video::default(), &stop)
            .unwrap()
            .0
    };
    let dvd = boxes_sub(&folder);
    assert!(open(&dvd).pgs.is_none());
}

#[test]
fn dvb_without_a_display_definition_is_placed_on_720_by_576() {
    // `clip-dvdsub.mkv`'s bars, 80×16 at (40, 96) of 160×120, through a
    // VobSub of no size, so drawn as DVB that says none.
    let dvd = crate::testing::fixture("clip-dvdsub.mkv");
    let sizeless = made::media(
        "subtitles/sizeless.sub",
        &[
            "-i",
            dvd.to_str().unwrap(),
            "-map",
            "0:s",
            "-c:s",
            "copy",
            "-f",
            "vob",
        ],
    );
    let dvb = made::media(
        "subtitles/no-display.ts",
        &[
            "-i",
            sizeless.to_str().unwrap(),
            "-map",
            "0:s",
            "-c:s",
            "dvbsub",
            "-f",
            "mpegts",
        ],
    );
    let video = Video {
        canvas: Some((160, 120)),
        ..Video::default()
    };
    let first = bitmaps(&cues_of(&dvb, &video))[..1].to_vec();
    near(
        &first,
        (
            [40.0 / 720.0, 96.0 / 576.0, 80.0 / 720.0, 16.0 / 576.0],
            None,
        ),
    );
}

/// Two boxes 200×20 at (100, 400) of 720×480, the second forced, shown
/// at 1 and 3, as a VobSub's DVD subpictures, a pack each: its `.sub`.
fn boxes_sub(folder: &Path) -> PathBuf {
    let shape = ((100, 400), (200, 20));
    let sup = folder.join("boxes.sup");
    let boxes = [
        pgs_shown((720, 480), shape, false, (1.0, 2.0)),
        pgs_shown((720, 480), shape, true, (3.0, 4.0)),
    ];
    fs::write(&sup, boxes.concat()).unwrap();
    let to_dvd = ["-c:s", "dvdsub", "-f", "vob"];
    let args: Vec<&str> = ["-i", sup.to_str().unwrap()]
        .into_iter()
        .chain(to_dvd)
        .collect();
    made::media("subtitles/boxes.sub", &args)
}

#[test]
fn a_vobsub_index_shows_forced_subpictures_alone_moved_and_in_its_own_colors() {
    let folder = test_folder("vobsub-index");
    fs::create_dir_all(&folder).unwrap();
    let sub = boxes_sub(&folder);
    let shown = |name: &str, header: &str| {
        let index = folder.join(format!("{name}.idx"));
        fs::copy(&sub, index.with_extension("sub")).unwrap();
        let head = "# VobSub index file, v7 (do not modify this line!)\nsize: 720x480\n";
        let packs = "id: en, index: 0\n\
                     timestamp: 00:00:01:000, filepos: 000000000\n\
                     timestamp: 00:00:03:000, filepos: 000000800\n";
        fs::write(&index, format!("{head}{header}{packs}")).unwrap();
        let cues = cues_of(&index, &Video::default());
        cues.into_iter()
            .filter(|cue| {
                cue.content
                    .iter()
                    .any(|content| !content.bitmaps.is_empty())
            })
            .collect::<Vec<_>>()
    };
    let starts = |cues: &[Cue]| cues.iter().map(|cue| cue.start).collect::<Vec<_>>();
    let boxed = [100.0 / 720.0, 400.0 / 480.0, 200.0 / 720.0, 20.0 / 480.0];
    // Both, where it says nothing of them.
    let plain = shown("plain", "");
    assert_eq!(starts(&plain), [1.0, 3.0]);
    near(&bitmaps(&plain[..1]), (boxed, None));
    // The forced alone, moved, every pixel the index's red.
    let header = "org: 10, -20\n\
                  custom colors: ON, tridx: 0000, colors: ff0000, ff0000, ff0000, ff0000\n\
                  forced subs: ON\n";
    let forced = shown("forced", header);
    assert_eq!(starts(&forced), [3.0]);
    let moved = [110.0 / 720.0, 380.0 / 480.0, boxed[2], boxed[3]];
    near(&bitmaps(&forced), (moved, None));
    let image = &forced[0].content.as_ref().unwrap().bitmaps[0].image;
    assert!(
        image
            .bgra()
            .chunks(4)
            .all(|pixel| pixel == [0, 0, 255, 255])
    );
}

#[test]
fn bitmap_subtitles_forced_alone_show_their_forced_events_alone() {
    let folder = test_folder("forced-alone");
    fs::create_dir_all(&folder).unwrap();
    // Two boxes, the second forced, shown at 1 and 3.
    let shape = ((100, 400), (200, 20));
    let sup = folder.join("boxes.sup");
    let boxes = [
        pgs_shown((720, 480), shape, false, (1.0, 2.0)),
        pgs_shown((720, 480), shape, true, (3.0, 4.0)),
    ];
    fs::write(&sup, boxes.concat()).unwrap();
    let starts = |path: &Path, alone: bool| {
        let (decoder, mut file) =
            SubtitleFile::open((path, 0), 0, &Video::default(), &AtomicBool::new(false)).unwrap();
        let mut decoder = decoder.forced_alone(alone);
        let mut starts = Vec::new();
        while let Some(due) = file.next(f64::INFINITY) {
            due.cues(&mut decoder, 0.0, |cue| {
                if cue
                    .content
                    .iter()
                    .any(|content| !content.bitmaps.is_empty())
                {
                    starts.push(cue.start);
                }
            });
        }
        starts
    };
    assert_eq!(starts(&sup, false), [1.0, 3.0]);
    assert_eq!(starts(&sup, true), [3.0]);
    // A VobSub index's own forced subs stay alone, though not asked to.
    let index = folder.join("forced.idx");
    fs::copy(boxes_sub(&folder), index.with_extension("sub")).unwrap();
    let header = "# VobSub index file, v7 (do not modify this line!)\n\
                  size: 720x480\nforced subs: ON\nid: en, index: 0\n\
                  timestamp: 00:00:01:000, filepos: 000000000\n\
                  timestamp: 00:00:03:000, filepos: 000000800\n";
    fs::write(&index, header).unwrap();
    assert_eq!(starts(&index, false), [3.0]);
    assert_eq!(starts(&index, true), [3.0]);
}

/// The texts of the cues in a subtitle file named `name`, made of
/// `contents`.
fn decoded(name: &str, contents: &str) -> Vec<Text> {
    cues(name, contents)
        .iter()
        .flat_map(|cue| cue.content.iter().flat_map(|content| content.texts.clone()))
        .collect()
}

#[test]
fn a_webvtt_cues_settings_place_its_box() {
    let vtt = "WEBVTT\n\n\
               00:00.000 --> 00:01.000 line:12 position:10%,line-left size:50% align:start\n\
               Up\nhere\n\n\
               00:01.000 --> 00:02.000\nDown\n\n\
               00:02.000 --> 00:03.000 vertical:rl\nPassed over\n\n";
    let placed: Vec<_> = decoded("placed.vtt", vtt)
        .iter()
        .map(|text| (text.text.clone(), text.cue_box))
        .collect();
    let cue_box = CueBox::parse("line:12 position:10%,line-left size:50% align:start");
    assert!(cue_box.is_some());
    assert_eq!(
        placed,
        [
            ("Up\nhere".to_owned(), cue_box),
            ("Down".to_owned(), None),
            ("Passed over".to_owned(), None),
        ]
    );
}

#[test]
fn a_webvtt_cues_classes_colour_its_words_and_a_rubys_text_follows_its_base() {
    let vtt = "WEBVTT\n\n\
               00:00.000 --> 00:01.000 line:0\n\
               <c.yellow.bg_blue>Hi</c> <v Bo><b>there</b></v>\n\n\
               00:01.000 --> 00:02.000\n\
               <ruby>漢字<rt>かんじ</rt></ruby> <00:01.500>now &amp; then\n\n";
    let texts = decoded("classes.vtt", vtt);
    let hi = Span {
        background: Some(0x00_00_FF_FF),
        ..plain(false, false, false, Some(0xFF_FF_00))
    };
    assert_eq!(
        looks(&texts),
        [
            (
                "Hi there",
                Placement::Bottom,
                Align::Center,
                vec![
                    hi,
                    plain(false, false, false, None),
                    plain(true, false, false, None)
                ]
            ),
            (
                "漢字(かんじ) now & then",
                Placement::Bottom,
                Align::Center,
                vec![plain(false, false, false, None)]
            ),
        ]
    );
    // Its settings still place it.
    assert_eq!(texts[0].cue_box, CueBox::parse("line:0"));
}

#[test]
fn a_webvtt_files_style_blocks_style_its_cues() {
    let vtt = "WEBVTT\n\n\
               STYLE\n::cue(.loud) { color: #f00; font-weight: bold }\n\
               ::cue(#intro) { background: rgba(0, 0, 0, 0.5) }\n\n\
               intro\n00:00.000 --> 00:01.000\n<c.loud>Hi</c> there\n\n\
               00:01.000 --> 00:02.000\n<c.loud>Bye</c>\n\n";
    let texts = decoded("styled.vtt", vtt);
    let behind = |span: Span| Span {
        background: Some(0x00_00_00_80),
        ..span
    };
    let loud = plain(true, false, false, Some(0xFF_00_00));
    assert_eq!(
        looks(&texts),
        [
            (
                "Hi there",
                Placement::Bottom,
                Align::Center,
                vec![behind(loud), behind(plain(false, false, false, None))]
            ),
            ("Bye", Placement::Bottom, Align::Center, vec![loud]),
        ]
    );
}

#[test]
fn a_webvtt_files_regions_place_its_cues() {
    let vtt = "WEBVTT\n\n\
               REGION\nid:low width:40% lines:2 viewportanchor:10%,90%\n\n\
               00:00.000 --> 00:01.000 region:low\nHi\n\n\
               00:01.000 --> 00:02.000 region:high\nBye\n\n";
    let texts = decoded("regions.vtt", vtt);
    let low = Region {
        width: 0.4,
        lines: 2,
        anchor: (0.0, 1.0),
        viewport: (0.1, 0.9),
    };
    let regions: Vec<_> = texts
        .iter()
        .map(|text| text.cue_box.and_then(|cue_box| cue_box.region))
        .collect();
    assert_eq!(regions, [Some(low), None]);
}

#[test]
fn a_caption_shows_from_when_its_shown_till_the_next() {
    // Loaded and shown at a second, wiped at three.
    let scc = "Scenarist_SCC V1.0\n\n00:00:01:00\t9420 9470 c849 942f\n\n00:00:03:00\t942c\n";
    let cues: Vec<_> = cues("captions.scc", scc)
        .iter()
        .map(|cue| {
            let texts = cue.content.iter().flat_map(|content| &content.texts);
            let text: Vec<_> = texts.map(|text| text.text.clone()).collect();
            (cue.start, cue.end, text)
        })
        .collect();
    assert_eq!(
        cues,
        [(1.0, None, vec!["HI".to_owned()]), (3.0, None, Vec::new())]
    );
}

#[test]
fn an_ass_files_lines_keep_how_its_script_draws_them() {
    let script = "[Script Info]\nScriptType: v4.00+\nPlayResX: 640\nPlayResY: 360\n\n\
                  [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Alignment, \
                  MarginL, MarginR, MarginV\n\
                  Style: Default,Georgia,24,&H0000FFFF,2,10,10,10\n\
                  Style: Sign,Courier,30,&H00FF0000,8,10,10,25\n\n\
                  [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, \
                  Effect, Text\n\
                  Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hello {\\c&H0000FF&}red\n\
                  Dialogue: 0,0:00:03.00,0:00:04.00,Sign,,0,0,40,,{\\pos(320,40)}Sign\n\
                  Dialogue: 0,0:00:05.00,0:00:06.00,Sign,,0,0,40,,{\\move(0,0,100,0)}Moving\n";
    let texts = decoded("styled.ass", script);
    assert_eq!(texts.len(), 3, "{texts:?}");
    let fills: Vec<u32> = texts[0]
        .spans
        .iter()
        .map(|span| span.look.unwrap().fill)
        .collect();
    assert_eq!(texts[0].text, "Hello red");
    assert_eq!(fills, [0xffff_00ff, 0xff00_00ff]);
    let styled = texts[0].styled.as_ref().unwrap();
    assert_eq!(
        (styled.canvas, &*styled.font, styled.size, styled.alignment),
        ((640.0, 360.0), "Georgia", 24.0, 2)
    );
    let styled = texts[1].styled.as_ref().unwrap();
    assert_eq!(
        (
            &*styled.font,
            styled.alignment,
            styled.margins,
            styled.position
        ),
        ("Courier", 8, [10.0, 10.0, 40.0], Some((320.0, 40.0)))
    );
    // A line that moves is read again in its style, with its margins.
    let moment = Moment {
        since: 500,
        duration: 1000,
    };
    let moving = ass::at(texts[2].timed.as_ref().unwrap(), moment).unwrap();
    let styled = moving.styled.unwrap();
    assert_eq!(
        (&*styled.font, styled.margins, styled.position),
        ("Courier", [10.0, 10.0, 40.0], Some((50.0, 0.0)))
    );

    // Another format's header is FFmpeg's own, so its lines are as the
    // settings style them.
    let srt = "1\n00:00:01,000 --> 00:00:02,000\n<font color=\"red\">Hi</font> <i>there</i>\n";
    let texts = decoded("plain.srt", srt);
    assert_eq!(texts[0].text, "Hi there");
    assert_eq!(texts[0].styled, None);
    assert!(texts[0].spans.iter().all(|span| span.look.is_none()));
    assert!(texts[0].spans.last().unwrap().italic);
}

/// A mov_text track of one cue, "Up", in an MP4 as FFmpeg writes one but
/// for its sample description's default style: `face` (1 bold, 2 italic,
/// 4 underlined), in `color` (RGBA), justified as `justified` says across
/// then down (0 at the start, 1 the middle, 0xFF the end). Written into
/// `folder`.
fn mov_text(folder: &Path, face: u8, color: [u8; 4], justified: [u8; 2]) -> PathBuf {
    let srt = "1\n00:00:00,200 --> 00:00:01,000\nUp\n";
    let args = ["-i", "up.srt", "-c:s", "mov_text"];
    let made = made::made_from("ffmpeg", "subtitles/up.mp4", &[("up.srt", srt)], &args);
    let mut bytes = fs::read(made).unwrap();
    // Past its type, reserved bytes and reference: its display flags, its
    // justification, background and box, then its style record's start,
    // end and font before its face, size and color.
    let at = bytes.windows(4).position(|bytes| bytes == b"tx3g").unwrap() + 12;
    assert_eq!(bytes[at + 4..at + 6], [1, 0xFF], "centred, at the bottom");
    assert_eq!(bytes[at + 24], 0, "neither bold, italic nor underlined");
    assert_eq!(bytes[at + 26..at + 30], [0xFF; 4], "white");
    bytes[at + 4..at + 6].copy_from_slice(&justified);
    bytes[at + 24] = face;
    bytes[at + 26..at + 30].copy_from_slice(&color);
    let path = folder.join(format!("up-{face}.mp4"));
    fs::write(&path, bytes).unwrap();
    path
}

/// Each text's words, where it goes, and how each span looks.
fn looks(texts: &[Text]) -> Vec<(&str, Placement, Align, Vec<Span>)> {
    let span = |span: &Span| Span { len: 0, ..*span };
    texts
        .iter()
        .map(|text| {
            let spans = text.spans.iter().map(span).collect();
            (text.text.as_str(), text.placement, text.align, spans)
        })
        .collect()
}

/// A span of a line without a script, all but its length.
fn plain(bold: bool, italic: bool, underline: bool, color: Option<u32>) -> Span {
    Span {
        len: 0,
        italic,
        bold,
        underline,
        strikeout: false,
        color,
        background: None,
        look: None,
        font: 0,
    }
}

#[test]
fn a_mov_text_tracks_default_style_starts_its_lines() {
    let folder = test_folder("mov-text-defaults");
    fs::create_dir_all(&folder).unwrap();
    let texts = |path: &Path| -> Vec<Text> {
        let cues = cues_of(path, &Video::default());
        let contents = cues.iter().flat_map(|cue| cue.content.clone());
        contents.flat_map(|content| content.texts.clone()).collect()
    };
    let written = texts(&mov_text(&folder, 0, [0xFF; 4], [1, 0xFF]));
    assert_eq!(
        looks(&written),
        [(
            "Up",
            Placement::Bottom,
            Align::Center,
            vec![plain(false, false, false, None)]
        )]
    );
    let styled = texts(&mov_text(&folder, 7, [0xFF, 0, 0, 0xFF], [0, 0]));
    assert_eq!(
        looks(&styled),
        [(
            "Up",
            Placement::Top,
            Align::Left,
            vec![plain(true, true, true, Some(0xFF_0000))]
        )]
    );
    // In Settings' size and font.
    assert!(styled[0].styled.is_none());
}

#[test]
fn a_mov_text_tracks_karaoke_links_and_blinking_show_as_they_change() {
    let folder = test_folder("mov-text-boxes");
    fs::create_dir_all(&folder).unwrap();
    // "Hi" sung for half a second, "go" linked, "now" blinking.
    let krok = [
        &0u32.to_be_bytes()[..],
        &[0, 1],
        &500u32.to_be_bytes(),
        &[0, 0, 0, 2],
    ]
    .concat();
    let boxes = [
        (b"krok", krok),
        (b"href", vec![0, 3, 0, 5, 0, 0]),
        (b"blnk", vec![0, 6, 0, 9]),
    ];
    let sample = mov_text_sample("Hi go now", &boxes);
    let path = folder.join("boxes.mp4");
    let entry = mov_text_entry(0, [1, -1]);
    fs::write(&path, mov_text_mp4(&entry, &[(1000, sample)])).unwrap();
    let shown: Vec<_> = cues_of(&path, &Video::default())
        .iter()
        .map(|cue| {
            let text = &cue.content.as_ref().unwrap().texts[0];
            let looks = text
                .spans
                .iter()
                .map(|span| (span.underline, span.color, span.background));
            (
                cue.start,
                cue.end,
                text.text.clone(),
                looks.collect::<Vec<_>>(),
            )
        })
        .collect();
    let plain = (false, None, None);
    let link = (true, Some(subtitles::mov_text::LINK), None);
    assert_eq!(
        shown,
        [
            (
                0.0,
                Some(0.5),
                "Hi go now".to_owned(),
                vec![(false, Some(0), Some(0xFFFF_FFFF)), plain, link, plain]
            ),
            (0.5, Some(1.0), "Hi go".to_owned(), vec![plain, link]),
        ]
    );
}

#[test]
fn a_mov_text_tracks_text_box_is_on_its_picture_and_its_text_scrolls_through_it() {
    let folder = test_folder("mov-text-text-box");
    fs::create_dir_all(&folder).unwrap();
    // Its box a tenth in from each side of the lower half of 640 by 480,
    // its text in from the right and out to the left, still a quarter of
    // its second.
    let text_box = [0i16, 64, 120, 576].map(i16::to_be_bytes).concat();
    let delay = 250u32.to_be_bytes().to_vec();
    let sample = mov_text_sample("Go", &[(b"tbox", text_box), (b"dlay", delay)]);
    let flags = SCROLL_IN | SCROLL_OUT | 0x80;
    let entry = mov_text_entry(flags, [0, 0]);
    let path = folder.join("marquee.mp4");
    let placed = ((640, 480), [0, 240, 640, 240]);
    fs::write(&path, mov_text_mp4_on(&entry, &[(1000, sample)], placed)).unwrap();
    let cues = cues_of(&path, &Video::default());
    let text = &cues[0].content.as_ref().unwrap().texts[0];
    assert!(text.cue_box.is_some());
    let text_box = text.text_box.as_ref().unwrap();
    assert_eq!(text_box.rect, [0.1, 0.5, 0.9, 0.75]);
    assert_eq!(
        text_box.marquee,
        Some(Marquee {
            direction: ScrollDirection::Left,
            scrolls: (true, true),
            delay: 0.25,
            length: 1.0,
            from: 0.0,
            at: 0.0,
        })
    );
    // Beside a movie that doesn't say where it goes, where FFmpeg puts it.
    let unplaced = folder.join("unplaced.mp4");
    let sample = mov_text_sample("Go", &[]);
    fs::write(&unplaced, mov_text_mp4(&entry, &[(1000, sample)])).unwrap();
    let cues = cues_of(&unplaced, &Video::default());
    let text = &cues[0].content.as_ref().unwrap().texts[0];
    assert_eq!((text.cue_box, &text.text_box), (None, &None));
}

#[test]
fn a_microdvd_files_default_line_starts_its_lines() {
    // A line's own tags over them.
    let sub =
        "{1}{1}25\n{DEFAULT}{}{Y:b,u}{C:$0000FF}{P:1}\n{25}{50}Up\n{75}{100}{c:$FFFFFF}Here\n";
    let texts = decoded("defaulted.sub", sub);
    let (top, red) = (Placement::Top, Some(0xFF_0000));
    assert_eq!(
        looks(&texts),
        [
            (
                "Up",
                top,
                Align::Center,
                vec![plain(true, false, true, red)]
            ),
            (
                "Here",
                top,
                Align::Center,
                vec![plain(true, false, true, None)]
            ),
        ]
    );
}

#[test]
fn a_subrip_files_markup_is_read_as_its_written() {
    let srt = "1\n00:00:01,000 --> 00:00:02,000\n\
               {\\an8}{\\i1}Tom &amp; Jerry{\\i0} &lt;3\n\n\
               2\n00:00:02,000 --> 00:00:03,000 X1:0 X2:100 Y1:0 Y2:50\n\
               <font color=\"red\">red</font>&nbsp;{sic}\n";
    let texts = decoded("markup.srt", srt);
    let parts = |text: &Text| {
        let mut at = 0;
        text.spans
            .iter()
            .map(|span| {
                let part = text.text[at..at + span.len].to_owned();
                at += span.len;
                (part, span.italic, span.color)
            })
            .collect::<Vec<_>>()
    };
    // Its override blocks, which FFmpeg strips, and its entities.
    assert_eq!(texts[0].placement, Placement::Top);
    assert_eq!(
        parts(&texts[0]),
        [
            ("Tom & Jerry".to_owned(), true, None),
            (" <3".to_owned(), false, None)
        ]
    );
    // Its coordinates, its tags and braces that aren't.
    assert_eq!(
        (texts[1].placement, texts[1].align),
        (Placement::Top, Align::Left)
    );
    assert_eq!(
        parts(&texts[1]),
        [
            ("red".to_owned(), false, Some(0xFF_00_00)),
            ("\u{a0}{sic}".to_owned(), false, None)
        ]
    );
}

/// An EBML element: its id, how long its data is in 8 bytes, and its data.
fn element(id: &[u8], data: &[u8]) -> Vec<u8> {
    let mut element = id.to_vec();
    element.push(0x01);
    element.extend_from_slice(&(data.len() as u64).to_be_bytes()[1..]);
    element.extend_from_slice(data);
    element
}

/// A Matroska file at `path` holding `attachments`, each a name, a media
/// type and its bytes, and a text track of a line, if it's given: its
/// codec, the header it's of (ASS's script) and the line; written by hand,
/// as FFmpeg here writes no Matroska.
fn matroska(path: &Path, track: Option<(&str, &str, &[u8])>, attachments: &[(&str, &str, &[u8])]) {
    let header = [
        element(&[0x42, 0x86], &[1]),
        element(&[0x42, 0xf7], &[1]),
        element(&[0x42, 0xf2], &[4]),
        element(&[0x42, 0xf3], &[8]),
        element(&[0x42, 0x82], b"matroska"),
        element(&[0x42, 0x87], &[4]),
        element(&[0x42, 0x85], &[2]),
    ]
    .concat();
    let info = [
        element(&[0x2a, 0xd7, 0xb1], &1_000_000_u32.to_be_bytes()),
        element(&[0x4d, 0x80], b"plays"),
        element(&[0x57, 0x41], b"plays"),
    ]
    .concat();
    let files: Vec<u8> = attachments
        .iter()
        .zip(1_u8..)
        .flat_map(|(&(name, kind, bytes), uid)| {
            let file = [
                element(&[0x46, 0x6e], name.as_bytes()),
                element(&[0x46, 0x60], kind.as_bytes()),
                element(&[0x46, 0x5c], bytes),
                element(&[0x46, 0xae], &[uid]),
            ]
            .concat();
            element(&[0x61, 0xa7], &file)
        })
        .collect();
    // A cluster, empty without a track, which FFmpeg reads the header up
    // to.
    let mut cluster = element(&[0xe7], &[0]);
    let mut segment = element(&[0x15, 0x49, 0xa9, 0x66], &info);
    if let Some((codec, header, line)) = track {
        let mut track = [
            element(&[0xd7], &[1]),
            element(&[0x73, 0xc5], &[1]),
            element(&[0x83], &[0x11]),
            element(&[0x86], codec.as_bytes()),
        ]
        .concat();
        if !header.is_empty() {
            track.extend(element(&[0x63, 0xa2], header.as_bytes()));
        }
        segment.extend(element(
            &[0x16, 0x54, 0xae, 0x6b],
            &element(&[0xae], &track),
        ));
        // Track 1, at 0, of no flags; a second long.
        let block = [&[0x81, 0, 0, 0], line].concat();
        let group = [element(&[0xa1], &block), element(&[0x9b], &[0x03, 0xe8])].concat();
        cluster.extend(element(&[0xa0], &group));
    }
    segment.extend(element(&[0x19, 0x41, 0xa4, 0x69], &files));
    segment.extend(element(&[0x1f, 0x43, 0xb6, 0x75], &cluster));
    let file = [
        element(&[0x1a, 0x45, 0xdf, 0xa3], &header),
        element(&[0x18, 0x53, 0x80, 0x67], &segment),
    ]
    .concat();
    fs::write(path, file).unwrap();
}

#[test]
fn an_embedded_tracks_text_in_an_old_encoding_is_read_as_it_looks() {
    let folder = test_folder("embedded encoding");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("windows-1251.mkv");
    // "Привет, как дела?" in Windows-1251, in a track that says it's UTF-8.
    let line = b"\xcf\xf0\xe8\xe2\xe5\xf2, \xea\xe0\xea \xe4\xe5\xeb\xe0?";
    matroska(&path, Some(("S_TEXT/UTF8", "", line)), &[]);
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let stream = input.streams().next().unwrap();
    let (index, parameters, time_base) = (stream.index(), stream.parameters(), stream.time_base());
    // As the player opens a video's own tracks: told no encoding.
    let mut decoder =
        SubtitleDecoder::new(index, &parameters, time_base, None, None, None, None).unwrap();
    let texts: Vec<String> = input
        .packets()
        .filter_map(|(_, packet)| cue_of(Due::Packet(&packet), &mut decoder, 0.0))
        .flat_map(|cue| {
            cue.content
                .into_iter()
                .flat_map(|content| content.texts.clone())
        })
        .map(|text| text.text)
        .collect();
    assert_eq!(texts, ["Привет, как дела?"]);
}

#[test]
fn an_ass_files_lines_are_drawn_with_its_fonts_then_the_videos() {
    let folder = test_folder("fonts.ass");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("fonts.ass");
    // "own", uuencoded as libass reads it.
    let script = "[Script Info]\nScriptType: v4.00+\n\n[Fonts]\nfontname: own.ttf\n<X>O\n\n\
                  [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, \
                  Effect, Text\n\
                  Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hello\n";
    fs::write(&path, script).unwrap();
    let (fonts, _) = Fonts::new(&[b"video's".to_vec()], None);
    let video = Video {
        fonts: fonts.clone(),
        ..Video::default()
    };
    let (mut decoder, mut file) =
        SubtitleFile::open((&path, 0), 0, &video, &AtomicBool::new(false)).unwrap();
    let due = file.next(f64::INFINITY).unwrap();
    let content = cue_of(due, &mut decoder, 0.0).unwrap().content.unwrap();
    assert_eq!(decoder.take_font_files(), Some(vec![b"own".to_vec()]));
    assert_eq!(decoder.take_font_files(), Some(vec![]), "kept no longer");
    let styled = content.texts[0].styled.as_ref().unwrap();
    assert!(
        styled.fonts.is_some() && styled.fonts != fonts,
        "its own first"
    );
}

#[test]
fn a_subtitle_files_lines_are_drawn_with_its_attachments_then_the_videos() {
    let folder = test_folder("fonts.mks");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("fonts.mks");
    let script = "[Script Info]\nScriptType: v4.00+\n\n[Events]\n\
                  Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n";
    let line = "1,0,Default,,0,0,0,,Hello";
    matroska(
        &path,
        Some(("S_TEXT/ASS", script, line.as_bytes())),
        &[("own.ttf", "font/ttf", b"own")],
    );
    let (fonts, _) = Fonts::new(&[b"video's".to_vec()], None);
    let video = Video {
        fonts: fonts.clone(),
        ..Video::default()
    };
    let (mut decoder, mut file) =
        SubtitleFile::open((&path, 0), 0, &video, &AtomicBool::new(false)).unwrap();
    let due = file.next(f64::INFINITY).unwrap();
    let content = cue_of(due, &mut decoder, 0.0).unwrap().content.unwrap();
    assert_eq!(content.texts[0].text, "Hello");
    assert_eq!(decoder.take_font_files(), Some(vec![b"own".to_vec()]));
    assert_eq!(decoder.take_font_files(), Some(vec![]), "kept no longer");
    let styled = content.texts[0].styled.as_ref().unwrap();
    assert!(
        styled.fonts.is_some() && styled.fonts != fonts,
        "its own first"
    );
}

/// What `decoder`, CEA-708's, gives of a packet of a picture shown at
/// `pts` holding a DTVCC packet of service 1's `block`: when its cue
/// starts and ends, and its words.
fn dtvcc(
    decoder: &mut SubtitleDecoder,
    block: &[u8],
    pts: i64,
) -> Option<(f64, Option<f64>, Vec<String>)> {
    let mut data = vec![0, 1 << 5 | u8::try_from(block.len()).unwrap()];
    data.extend(block);
    data.resize(data.len().next_multiple_of(2), 0);
    data[0] = u8::try_from(data.len() / 2).unwrap();
    let pairs: Vec<u8> = data
        .chunks(2)
        .enumerate()
        .flat_map(|(at, pair)| [if at == 0 { 0xFF } else { 0xFE }, pair[0], pair[1]])
        .collect();
    let mut made = ffmpeg_safe::CaptionPacket::default();
    let cue = cue_of(Due::Packet(made.of(&pairs, pts)), decoder, 0.5)?;
    let words = cue.content.iter().flat_map(|content| &content.texts);
    Some((
        cue.start,
        cue.end,
        words.map(|text| text.text.clone()).collect(),
    ))
}

#[test]
fn cea708s_captions_give_a_cue_as_what_shows_changes() {
    let parameters = ffmpeg_safe::caption_parameters();
    let time_base = ffmpeg_next::Rational::new(1, 10);
    let mut decoder = SubtitleDecoder::new(0, &parameters, time_base, None, None, None, None)
        .unwrap()
        .cea708(true);
    let window = [0x98, 0x20, 74, 105, 0x70, 31, 0x09];
    let hi = [&window[..], b"Hi"].concat();
    assert_eq!(
        dtvcc(&mut decoder, &hi, 10),
        Some((0.5, None, vec!["Hi".into()]))
    );
    // A window cleared that isn't there changes nothing.
    assert_eq!(dtvcc(&mut decoder, &[0x88, 0x02], 12), None);
    assert_eq!(
        dtvcc(&mut decoder, &[0x8C, 0xFF], 20),
        Some((1.5, None, vec![]))
    );
    assert_eq!(dtvcc(&mut decoder, &[0x88, 0x02], 22), None);
    // After a seek, nothing written shows, nor goes.
    assert!(dtvcc(&mut decoder, &hi, 30).is_some());
    decoder.reset();
    assert_eq!(dtvcc(&mut decoder, b"x", 40), None);
}
