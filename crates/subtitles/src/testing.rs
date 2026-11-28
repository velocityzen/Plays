//! Subtitle tracks made for other crates' tests.

/// A PGS track, as a `.sup` file holds it, of an opaque box, `size` at
/// `at` on a canvas of `canvas`, shown at a second and cleared at two.
pub fn pgs(canvas: (u16, u16), at: (u16, u16), size: (u16, u16)) -> Vec<u8> {
    pgs_shown(canvas, (at, size), false, (1.0, 2.0))
}

/// A PGS track, as a `.sup` file holds it, of an opaque box at `at` of
/// `size` on a canvas of `canvas`, `forced` or not, shown from `shown`
/// till `cleared`, in seconds. Tracks so made follow one another.
pub fn pgs_shown(
    canvas: (u16, u16),
    (at, size): ((u16, u16), (u16, u16)),
    forced: bool,
    (shown, cleared): (f64, f64),
) -> Vec<u8> {
    pgs_track(canvas, (at, size), (forced, None), (shown, cleared))
}

/// A PGS track, as a `.sup` file holds it, of an opaque box `size` on a
/// canvas of `canvas`, its part `crop` (left, top, width and height of
/// it) shown at `at`, from a second till two.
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

/// A DVD title set's IFO (`VTS_01_0.IFO` and the like), as FFmpeg reads
/// its palette: every one of its 16 colors `ycrcb`.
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
