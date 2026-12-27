//! Makes small subtitle tracks and files for tests.

/// Returns a PGS track with one opaque box, in the form of a `.sup` file.
///
/// The box is at `at` and has the size `size`, on a canvas of the size
/// `canvas`. It shows from second 1 to second 2.
pub fn pgs(canvas: (u16, u16), at: (u16, u16), size: (u16, u16)) -> Vec<u8> {
    pgs_shown(canvas, (at, size), false, (1.0, 2.0))
}

/// Returns a PGS track with one opaque box, with a choice of its times.
///
/// The box shows from `shown` to `cleared`, in seconds. `forced` marks it as a
/// forced subtitle. Several results can be joined to one track.
pub fn pgs_shown(
    canvas: (u16, u16),
    (at, size): ((u16, u16), (u16, u16)),
    forced: bool,
    (shown, cleared): (f64, f64),
) -> Vec<u8> {
    pgs_track(canvas, (at, size), (forced, None), (shown, cleared))
}

/// Returns a PGS track with one opaque box, of which only a part shows.
///
/// `crop` is the left, top, width and height of the part, and `at` is its
/// position on the canvas. It shows from second 1 to second 2.
pub fn pgs_cropped(
    canvas: (u16, u16),
    (at, size): ((u16, u16), (u16, u16)),
    crop: [u16; 4],
) -> Vec<u8> {
    pgs_track(canvas, (at, size), (false, Some(crop)), (1.0, 2.0))
}

/// A PGS track of an opaque box at `at` of `size` on a canvas of
/// `canvas`, `forced` or not, `cropped` or not, shown from `shown` till
/// `cleared`.
fn pgs_track(
    canvas: (u16, u16),
    (at, size): ((u16, u16), (u16, u16)),
    (forced, cropped): (bool, Option<[u16; 4]>),
    (shown, cleared): (f64, f64),
) -> Vec<u8> {
    fn segment(out: &mut Vec<u8>, time: f64, kind: u8, payload: &[u8]) {
        out.extend(b"PG");
        out.extend(((time * 90_000.0) as u32).to_be_bytes());
        out.extend(0u32.to_be_bytes());
        out.push(kind);
        out.extend(u16::try_from(payload.len()).unwrap().to_be_bytes());
        out.extend(payload);
    }
    let [cw, ch, x, y, w, h] =
        [canvas.0, canvas.1, at.0, at.1, size.0, size.1].map(u16::to_be_bytes);
    let window = [&[1, 0][..], &x, &y, &w, &h].concat();
    let mut out = Vec::new();
    // The composition of the box (object 0) at its place, starting an
    // epoch with palette 0, its window, the palette, the box, its end.
    let flags = if forced { 0x40 } else { 0 } | if cropped.is_some() { 0x80 } else { 0 };
    let crop = cropped.map_or(Vec::new(), |crop| crop.map(u16::to_be_bytes).concat());
    let composition = [
        &cw[..],
        &ch,
        &[0x10, 0, 0, 0x80, 0, 0, 1, 0, 0, 0, flags],
        &x,
        &y,
        &crop,
    ]
    .concat();
    segment(&mut out, shown, 0x16, &composition);
    segment(&mut out, shown, 0x17, &window);
    segment(&mut out, shown, 0x14, &[0, 0, 1, 235, 128, 128, 255]);
    let row = [0, 0xC0 | (size.0 >> 8) as u8, size.0 as u8, 1, 0, 0];
    let rows = row.repeat(usize::from(size.1));
    let length = u32::try_from(rows.len() + 4).unwrap().to_be_bytes();
    let object = [&[0, 0, 0, 0xC0][..], &length[1..], &w, &h, &rows].concat();
    segment(&mut out, shown, 0x15, &object);
    segment(&mut out, shown, 0x80, &[]);
    // A composition of nothing clears it.
    let nothing = [&cw[..], &ch, &[0x10, 0, 1, 0, 0, 0, 0]].concat();
    segment(&mut out, cleared, 0x16, &nothing);
    segment(&mut out, cleared, 0x17, &window);
    segment(&mut out, cleared, 0x80, &[]);
    out
}

/// Returns the `.IFO` file of a DVD, in which all 16 colors of the palette are
/// `ycrcb`.
pub fn ifo(ycrcb: [u8; 3]) -> Vec<u8> {
    // Its program chains a sector in, the first right after their table.
    const CHAINS: usize = 2048;
    const PALETTE: usize = CHAINS + 0x10 + 0xA4;
    let mut ifo = vec![0; PALETTE + 16 * 4];
    ifo[..12].copy_from_slice(b"DVDVIDEO-VTS");
    ifo[0xCC..0xD0].copy_from_slice(&1u32.to_be_bytes());
    ifo[CHAINS + 0x0C..CHAINS + 0x10].copy_from_slice(&0x10u32.to_be_bytes());
    for color in ifo[PALETTE..].as_chunks_mut::<4>().0 {
        color[1..].copy_from_slice(&ycrcb);
    }
    ifo
}

/// A WebVTT cue: its identifier, its settings and its text.
pub type VttCue<'a> = (Option<&'a str>, Option<&'a str>, &'a str);

/// Returns an MP4 file with one WebVTT track.
///
/// `header` is the WebVTT header of the track. The samples follow each other,
/// and each has its duration in milliseconds and its cues. A sample without
/// cues shows nothing.
pub fn webvtt_mp4(header: &str, samples: &[(u32, &[VttCue])]) -> Vec<u8> {
    let data: Vec<(u32, Vec<u8>)> = samples
        .iter()
        .map(|(length, cues)| (*length, vtt_sample(cues)))
        .collect();
    text_mp4((b"wvtt", &mp4_box(b"vttC", header.as_bytes())), &data, None)
}

/// Returns an MP4 file with one timed text track.
///
/// `entry` is the description of the track, for example from
/// [`mov_text_entry`]. The samples follow each other, and each has its
/// duration in milliseconds and its contents.
pub fn mov_text_mp4(entry: &[u8], samples: &[(u32, Vec<u8>)]) -> Vec<u8> {
    text_mp4((b"tx3g", entry), samples, None)
}

/// The place of a text track in a test file.
///
/// It has the width and height of the picture, and the left, top, width and
/// height of the track on it.
pub type Placed = ((u32, u32), [i32; 4]);

/// Returns the file of [`mov_text_mp4`], with its track at a place on a
/// picture.
pub fn mov_text_mp4_on(entry: &[u8], samples: &[(u32, Vec<u8>)], placed: Placed) -> Vec<u8> {
    text_mp4((b"tx3g", entry), samples, Some(placed))
}

/// Returns the description of a timed text track.
///
/// `flags` has the display flags. `justified` is the alignment across and
/// down: 0 for the start, 1 for the middle and -1 for the end. The text is
/// white on black, and there are no fonts.
pub fn mov_text_entry(flags: u32, justified: [i8; 2]) -> Vec<u8> {
    let style = [&[0; 4][..], &[0, 1, 0, 18], &[0xFF; 4]].concat();
    [
        &flags.to_be_bytes()[..],
        &justified.map(i8::cast_unsigned),
        &[0, 0, 0, 0xFF],
        &[0; 8],
        &style,
        &mp4_box(b"ftab", &[0, 0]),
    ]
    .concat()
}

/// Returns a timed text sample with `text`, followed by `boxes`.
///
/// Each box has a type and its contents.
///
/// # Panics
///
/// Panics if `text` is longer than 65,535 bytes.
pub fn mov_text_sample(text: &str, boxes: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let length = u16::try_from(text.len()).unwrap().to_be_bytes();
    let boxes = boxes.iter().map(|(kind, content)| mp4_box(kind, content));
    [&length[..], text.as_bytes()]
        .concat()
        .into_iter()
        .chain(boxes.flatten())
        .collect()
}

/// Returns the header of an MP4 track.
///
/// `version` is 1 for times with 64 bits, and any other value for times with
/// 32 bits. `at` is the position of the track and the last argument is its
/// size, both as 16.16 fixed-point numbers.
pub fn mp4_tkhd(
    version: u8,
    id: u32,
    duration: u32,
    at: (i32, i32),
    (width, height): (u32, u32),
) -> Vec<u8> {
    let wide = usize::from(version == 1) * 4;
    let duration = if version == 1 {
        u64::from(duration).to_be_bytes().to_vec()
    } else {
        duration.to_be_bytes().to_vec()
    };
    let size = [width << 16, height << 16].map(u32::to_be_bytes).concat();
    let content = [
        &[version, 0, 0, 3][..],
        &vec![0; 8 + 2 * wide],
        &id.to_be_bytes(),
        &[0; 4],
        &duration,
        &[0; 16],
        &matrix(at),
        &size,
    ];
    mp4_box(b"tkhd", &content.concat())
}

/// A matrix that moves what it's applied to to `(x, y)`, 16.16.
fn matrix((x, y): (i32, i32)) -> Vec<u8> {
    let matrix = [
        0x1_0000,
        0,
        0,
        0,
        0x1_0000,
        0,
        x << 16,
        y << 16,
        0x4000_0000,
    ];
    matrix.map(i32::to_be_bytes).concat()
}

/// An MP4 of a text track, its sample entry of `kind` holding `fields`
/// after its own, and `samples`, each its milliseconds and bytes: alone,
/// or `placed` on a picture.
fn text_mp4(
    (kind, fields): (&[u8; 4], &[u8]),
    samples: &[(u32, Vec<u8>)],
    placed: Option<Placed>,
) -> Vec<u8> {
    let data: Vec<&[u8]> = samples.iter().map(|(_, data)| &data[..]).collect();
    let length = samples.iter().map(|(length, _)| length).sum::<u32>();
    let duration = length.to_be_bytes();
    let count = u32::try_from(samples.len()).unwrap().to_be_bytes();
    let full = |kind: &[u8; 4], content: &[u8]| mp4_box(kind, &[&[0; 4][..], content].concat());
    let ((width, height), [x, y, wide, high]) = placed.unwrap_or_default();
    let thousand = 1000u32.to_be_bytes();
    let entry = [&[0; 6][..], &[0, 1], fields].concat();
    let times: Vec<u8> = samples
        .iter()
        .flat_map(|(length, _)| [1u32.to_be_bytes(), length.to_be_bytes()].concat())
        .collect();
    let sizes: Vec<u8> = data
        .iter()
        .flat_map(|sample| u32::try_from(sample.len()).unwrap().to_be_bytes())
        .collect();
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\x02\0isomiso6mp41");
    // Its samples in one chunk, after it.
    let moov = |chunk: u32| {
        let stbl = [
            full(
                b"stsd",
                &[&1u32.to_be_bytes()[..], &mp4_box(kind, &entry)].concat(),
            ),
            full(b"stts", &[&count[..], &times].concat()),
            full(
                b"stsc",
                &[1u32, 1, samples.len() as u32, 1]
                    .map(u32::to_be_bytes)
                    .concat(),
            ),
            full(b"stsz", &[&[0; 4][..], &count, &sizes].concat()),
            full(b"stco", &[1, chunk].map(u32::to_be_bytes).concat()),
        ];
        let dref = full(
            b"dref",
            &[&1u32.to_be_bytes()[..], &mp4_box(b"url ", &[0, 0, 0, 1])].concat(),
        );
        let minf = [
            full(b"nmhd", &[]),
            mp4_box(b"dinf", &dref),
            mp4_box(b"stbl", &stbl.concat()),
        ];
        // In English: its letters less 0x60, five bits each.
        let mdhd = full(
            b"mdhd",
            &[&[0; 8][..], &thousand, &duration, &[0x15, 0xC7, 0, 0]].concat(),
        );
        let mdia = [
            mdhd.clone(),
            full(b"hdlr", &[&[0; 4][..], b"text", &[0; 12], b"\0"].concat()),
            mp4_box(b"minf", &minf.concat()),
        ];
        let region = (wide.cast_unsigned(), high.cast_unsigned());
        let tkhd = mp4_tkhd(0, 1, length, (x, y), region);
        let trak = [tkhd, mp4_box(b"mdia", &mdia.concat())];
        // A picture's track, of no samples, after it.
        let picture = placed.map(|_| {
            let tkhd = mp4_tkhd(0, 2, length, (0, 0), (width, height));
            let trak = [tkhd, mp4_box(b"mdia", &mdhd)];
            mp4_box(b"trak", &trak.concat())
        });
        let mvhd = [
            &[0; 8][..],
            &thousand,
            &duration,
            &0x1_0000u32.to_be_bytes(),
            &[1, 0],
        ];
        let mvhd = [
            &mvhd.concat()[..],
            &[0; 10],
            &matrix((0, 0)),
            &[0; 24],
            &3u32.to_be_bytes(),
        ]
        .concat();
        let traks = [mp4_box(b"trak", &trak.concat())]
            .into_iter()
            .chain(picture);
        let traks: Vec<u8> = traks.flatten().collect();
        mp4_box(b"moov", &[full(b"mvhd", &mvhd), traks].concat())
    };
    let chunk = u32::try_from(ftyp.len() + moov(0).len() + 8).unwrap();
    [ftyp, moov(chunk), mp4_box(b"mdat", &data.concat())].concat()
}

/// A `wvtt` sample showing `cues`: an empty one (`vtte`) where it shows
/// none.
fn vtt_sample(cues: &[VttCue]) -> Vec<u8> {
    if cues.is_empty() {
        return mp4_box(b"vtte", &[]);
    }
    let cue = |(identifier, settings, payload): &VttCue| {
        let parts = [
            identifier.map(|identifier| mp4_box(b"iden", identifier.as_bytes())),
            settings.map(|settings| mp4_box(b"sttg", settings.as_bytes())),
            Some(mp4_box(b"payl", payload.as_bytes())),
        ];
        mp4_box(
            b"vttc",
            &parts.into_iter().flatten().collect::<Vec<_>>().concat(),
        )
    };
    cues.iter().flat_map(cue).collect()
}

/// Returns an MP4 box with the type `kind` and the given contents.
///
/// # Panics
///
/// Panics if the size of the box does not fit in 32 bits.
pub fn mp4_box(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = u32::try_from(content.len() + 8).unwrap();
    [&size.to_be_bytes()[..], kind, content].concat()
}

/// Returns a Matroska file with one WebVTT track.
///
/// `header` is the WebVTT header of the track. Each block has its start and
/// its duration in milliseconds, its text, and an optional addition. A
/// duration of 0 means that the block gives none. The addition has the
/// settings and the identifier of the cue, each on its own line.
pub fn webvtt_mkv(header: &str, blocks: &[(i16, u32, &str, Option<&str>)]) -> Vec<u8> {
    let end = blocks
        .iter()
        .map(|(start, length, ..)| f64::from(*start) + f64::from(*length))
        .fold(0.0, f64::max);
    let head = [
        ebml_uint(&[0x42, 0x86], 1),
        ebml_uint(&[0x42, 0xF7], 1),
        ebml_uint(&[0x42, 0xF2], 4),
        ebml_uint(&[0x42, 0xF3], 8),
        ebml(&[0x42, 0x82], b"matroska"),
        ebml_uint(&[0x42, 0x87], 4),
        ebml_uint(&[0x42, 0x85], 2),
    ];
    let info = [
        ebml_uint(&[0x2A, 0xD7, 0xB1], 1_000_000),
        ebml(&[0x44, 0x89], &end.to_be_bytes()),
        ebml(&[0x4D, 0x80], b"Plays"),
        ebml(&[0x57, 0x41], b"Plays"),
    ];
    let track = [
        ebml_uint(&[0xD7], 1),
        ebml_uint(&[0x73, 0xC5], 1),
        ebml_uint(&[0x83], 0x11),
        ebml_uint(&[0x9C], 0),
        ebml_uint(&[0x55, 0xEE], 1),
        ebml(&[0x86], b"S_TEXT/WEBVTT"),
        ebml(&[0x63, 0xA2], header.as_bytes()),
    ];
    let groups: Vec<Vec<u8>> = blocks
        .iter()
        .map(|(start, length, payload, addition)| {
            let block = [&[0x81][..], &start.to_be_bytes(), &[0], payload.as_bytes()].concat();
            let additions = addition.map(|addition| {
                let more = [ebml_uint(&[0xEE], 1), ebml(&[0xA5], addition.as_bytes())];
                ebml(&[0x75, 0xA1], &ebml(&[0xA6], &more.concat()))
            });
            let length = (*length > 0).then(|| ebml_uint(&[0x9B], u64::from(*length)));
            let group = [Some(ebml(&[0xA1], &block)), length, additions];
            ebml(
                &[0xA0],
                &group.into_iter().flatten().collect::<Vec<_>>().concat(),
            )
        })
        .collect();
    let cluster = [vec![ebml_uint(&[0xE7], 0)], groups].concat();
    let segment = [
        ebml(&[0x15, 0x49, 0xA9, 0x66], &info.concat()),
        ebml(&[0x16, 0x54, 0xAE, 0x6B], &ebml(&[0xAE], &track.concat())),
        ebml(&[0x1F, 0x43, 0xB6, 0x75], &cluster.concat()),
    ];
    [
        ebml(&[0x1A, 0x45, 0xDF, 0xA3], &head.concat()),
        ebml(&[0x18, 0x53, 0x80, 0x67], &segment.concat()),
    ]
    .concat()
}

/// An EBML element of `id` holding `content`, its size in eight bytes.
fn ebml(id: &[u8], content: &[u8]) -> Vec<u8> {
    let size = (content.len() as u64 | 1 << 56).to_be_bytes();
    [id, &size, content].concat()
}

/// An EBML element of `id` holding `value`, in as few bytes as it takes.
fn ebml_uint(id: &[u8], value: u64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let first = bytes.iter().position(|byte| *byte != 0).unwrap_or(7);
    ebml(id, &bytes[first..])
}

/// `whole` as a broken or a hostile file has it: a few times, some of it
/// left out, changed, there again elsewhere, more put in, or all after it
/// cut off, what's put there `any`'s.
#[cfg(test)]
pub(crate) fn broken<T: Clone>(
    tc: &hegel::TestCase,
    whole: &[T],
    any: impl Fn(&hegel::TestCase) -> T,
) -> Vec<T> {
    use hegel::generators as gs;
    let up_to = |most: usize| tc.draw(gs::integers::<usize>().max_value(most));
    let mut broken = whole.to_vec();
    for _ in 0..up_to(6) {
        let at = up_to(broken.len());
        let some = at..at + up_to((broken.len() - at).min(24));
        match up_to(4) {
            0 => {
                broken.drain(some);
            }
            1 => broken[some]
                .iter_mut()
                .take(4)
                .for_each(|one| *one = any(tc)),
            2 => {
                let again = broken[some].to_vec();
                let to = up_to(broken.len());
                broken.splice(to..to, again);
            }
            3 => {
                let more: Vec<T> = (0..up_to(4)).map(|_| any(tc)).collect();
                broken.splice(at..at, more);
            }
            _ => broken.truncate(at),
        }
    }
    broken
}

/// `whole`'s bytes, broken: those put in any, or the least and the most
/// that lengths and counts are.
#[cfg(test)]
pub(crate) fn broken_bytes(tc: &hegel::TestCase, whole: &[u8]) -> Vec<u8> {
    use hegel::generators as gs;
    broken(tc, whole, |tc| {
        tc.draw(hegel::one_of!(
            gs::integers::<u8>(),
            gs::sampled_from(vec![0, 1, 0x7F, 0x80, 0xFE, 0xFF]),
        ))
    })
}

/// `whole`'s letters, broken: those put in any, or what text formats are
/// marked up with, or letters longer or shorter in another case.
#[cfg(test)]
pub(crate) fn broken_text(tc: &hegel::TestCase, whole: &str) -> String {
    use hegel::generators as gs;
    const MARKS: &str = "<>&;:,.%(){}[]\\/\"'#=*!|-+ \t\r\n0919aeEİßK\0\u{FEFF}";
    let whole: Vec<char> = whole.chars().collect();
    let broken = broken(tc, &whole, |tc| {
        tc.draw(hegel::one_of!(
            gs::sampled_from(MARKS.chars().collect::<Vec<_>>()),
            gs::characters(),
        ))
    });
    broken.into_iter().collect()
}
