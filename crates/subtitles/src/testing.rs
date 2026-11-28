//! Subtitle tracks made for other crates' tests.

/// A PGS track, as a `.sup` file holds it, of an opaque box, `size` at
/// `at` on a canvas of `canvas`, shown at a second and cleared at two.
pub fn pgs(canvas: (u16, u16), at: (u16, u16), size: (u16, u16)) -> Vec<u8> {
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
    let shown = [
        &cw[..],
        &ch,
        &[0x10, 0, 0, 0x80, 0, 0, 1, 0, 0, 0, 0],
        &x,
        &y,
    ]
    .concat();
    segment(&mut out, 1.0, 0x16, &shown);
    segment(&mut out, 1.0, 0x17, &window);
    segment(&mut out, 1.0, 0x14, &[0, 0, 1, 235, 128, 128, 255]);
    let row = [0, 0xC0 | (size.0 >> 8) as u8, size.0 as u8, 1, 0, 0];
    let rows = row.repeat(usize::from(size.1));
    let length = u32::try_from(rows.len() + 4).unwrap().to_be_bytes();
    let object = [&[0, 0, 0, 0xC0][..], &length[1..], &w, &h, &rows].concat();
    segment(&mut out, 1.0, 0x15, &object);
    segment(&mut out, 1.0, 0x80, &[]);
    // A composition of nothing clears it.
    let cleared = [&cw[..], &ch, &[0x10, 0, 1, 0, 0, 0, 0]].concat();
    segment(&mut out, 2.0, 0x16, &cleared);
    segment(&mut out, 2.0, 0x17, &window);
    segment(&mut out, 2.0, 0x80, &[]);
    out
}
