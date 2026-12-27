//! Converts the markup of SubRip and SAMI to ASS.

use std::fmt::Write as _;

/// How deep `<font>` tags nest, as FFmpeg keeps them.
const FONTS: usize = 16;

/// The styles a tag of a letter sets: bold, italic, strikeout, underline.
const STYLES: &[u8; 4] = b"bisu";

/// Coordinates of a SubRip cue: `X1`, `Y1`, `X2` and `Y2`.
///
/// They are positions on a frame of 720 by 480. The two points are the top
/// left and the bottom right of a box. If they are the same or in the wrong
/// order, only the first point counts.
pub type Coordinates = [i32; 4];

/// Adds the text of a SubRip cue to `out`, as an ASS line.
///
/// `source` is the text of the cue with its markup, which [`markup`]
/// describes. `at` has the coordinates of the cue, if there are any. A box
/// places the text at its center, and a point places the bottom left of the
/// text. Coordinates with a negative first point are ignored.
pub fn to_ass(source: &str, at: Option<Coordinates>, out: &mut String) {
    if let Some([x1, y1, x2, y2]) = at.filter(|[x1, y1, ..]| *x1 >= 0 && *y1 >= 0) {
        let scaled = |x: i32, y: i32| (i64::from(x) * 384 / 720, i64::from(y) * 288 / 480);
        // A box's middle, or where its text starts.
        if x2 >= x1 && y2 >= y1 && (x2, y2) != (x1, y1) {
            let (x, y) = scaled(x1 + (x2 - x1) / 2, y1 + (y2 - y1) / 2);
            let _ = write!(out, r"{{\an5}}{{\pos({x},{y})}}");
        } else {
            let (x, y) = scaled(x1, y1);
            let _ = write!(out, r"{{\an1}}{{\pos({x},{y})}}");
        }
    }
    markup(source, out);
}

/// A `<font>`'s size, color (0xBBGGRR) and face, and those of the fonts
/// it's in.
#[derive(Clone, Copy, Default)]
struct Font<'a> {
    size: Option<u32>,
    color: Option<u32>,
    face: Option<&'a str>,
}

/// Adds text with HTML-like markup to `out`, as an ASS line.
///
/// The function reads this markup:
///
/// - `<b>`, `<i>`, `<u>` and `<s>` for the style
/// - `<font>` with `size`, `color` and `face`, also inside another `<font>`
/// - `<br>` and line breaks
/// - ASS override blocks, such as `{\an8}`
/// - the MicroDVD codes `{y:}` for the style and `{c:}` for the color
/// - character entities, such as `&amp;`
///
/// Other tags are removed. A `<` or a brace that does not start markup stays
/// in the text. Spaces at the start and end of a row are removed, and the text
/// ends at the first blank line.
pub fn markup(source: &str, out: &mut String) {
    let bytes = source.as_bytes();
    let mut fonts = [Font::default(); FONTS];
    let mut depth = 0;
    let mut line_start = true;
    // MicroDVD's lowercase styles, cleared at the end of their line: a
    // bit for each of `STYLES`.
    let mut line_styles = 0_u8;
    // The next brace that closes one, not looked for again till passed.
    let mut close = None;
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        let mut next = at + 1;
        match byte {
            b'\r' => {}
            b'\n' => {
                if line_start {
                    break;
                }
                for (bit, style) in STYLES.iter().enumerate() {
                    if line_styles & 1 << bit != 0 {
                        let _ = write!(out, r"{{\{}0}}", *style as char);
                    }
                }
                line_styles = 0;
                trim_spaces(out);
                out.push_str(r"\N");
                line_start = true;
            }
            b' ' => {
                if !line_start {
                    out.push(' ');
                }
            }
            b'{' => next = brace(source, at, out, (&mut line_styles, &mut close)),
            b'<' => next = tag(source, at, out, (&mut fonts, &mut depth)),
            b'&' => next = entity(source, at, out),
            _ => {
                // Up to the next byte that means something.
                next = bytes[at..]
                    .iter()
                    .position(|byte| b"\r\n {<&".contains(byte))
                    .map_or(bytes.len(), |end| at + end);
                out.push_str(&source[at..next]);
            }
        }
        if !matches!(byte, b' ' | b'\r' | b'\n') {
            line_start = false;
        }
        at = next;
    }
    while out.ends_with(r"\N") {
        out.truncate(out.len() - 2);
    }
    trim_spaces(out);
}

fn trim_spaces(out: &mut String) {
    out.truncate(out.trim_end_matches(' ').len());
}

/// The brace at `at` in `source`: an ASS override block kept as it is,
/// MicroDVD's `{y:}` and `{c:}` as ASS tags, its other tags dropped, as
/// FFmpeg drops them; any other brace shown. Where what follows starts.
/// The `}` that closes it is where `close` says, as it was last found.
fn brace(
    source: &str,
    at: usize,
    out: &mut String,
    (line_styles, close): (&mut u8, &mut Option<usize>),
) -> usize {
    let Some(close) = next_close(source, at, close) else {
        out.push_str(r"\{");
        return at + 1;
    };
    let end = close - at;
    let block = &source[at..=close];
    let inside = &block[1..end];
    let microdvd = inside.as_bytes();
    if inside.starts_with('\\') {
        out.push_str(block);
    } else if microdvd.len() >= 2 && microdvd[1] == b':' && b"CcFfoPSsYy".contains(&microdvd[0]) {
        let value = &inside[2..];
        match microdvd[0] {
            kind @ (b'y' | b'Y') => {
                for style in value.bytes().map(|style| style.to_ascii_lowercase()) {
                    if let Some(bit) = STYLES.iter().position(|known| *known == style) {
                        let _ = write!(out, r"{{\{}1}}", style as char);
                        if kind == b'y' {
                            *line_styles |= 1 << bit;
                        }
                    }
                }
            }
            b'c' | b'C' => {
                let hex = value.trim_start_matches('$');
                if let Ok(color) = u32::from_str_radix(hex, 16) {
                    let _ = write!(out, r"{{\c&H{:X}&}}", color & 0xFF_FF_FF);
                }
            }
            _ => {}
        }
    } else {
        out.push_str(r"\{");
        return at + 1;
    }
    at + block.len()
}

/// Where the first `}` in `source` from `at` is, as `next` last found it,
/// looked for again only once it's passed: none once there's none left,
/// which isn't looked for again.
fn next_close(source: &str, at: usize, next: &mut Option<usize>) -> Option<usize> {
    let close = match *next {
        Some(close) if close >= at => close,
        _ => {
            let close = source[at..].find('}').map_or(source.len(), |end| at + end);
            #[cfg(test)]
            LOOKED.with(|looked| looked.set(looked.get() + close - at));
            close
        }
    };
    *next = Some(close);
    (close < source.len()).then_some(close)
}

#[cfg(test)]
thread_local! {
    /// How many bytes braces have looked through for the `}` that closes
    /// them.
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The `<` at `at` in `source`: a tag written as ASS, or dropped, or a
/// `<` that doesn't open one kept, as FFmpeg reads them, with `fonts`
/// open `depth` deep. Where what follows starts.
fn tag<'a>(
    source: &'a str,
    mut at: usize,
    out: &mut String,
    (fonts, depth): (&mut [Font<'a>; FONTS], &mut usize),
) -> usize {
    let bytes = source.as_bytes();
    // `<<` are likely guillemets, or some effect.
    let mut likely = true;
    while bytes.get(at + 1) == Some(&b'<') {
        out.push('<');
        likely = false;
        at += 1;
    }
    let closing = bytes.get(at + 1) == Some(&b'/');
    likely |= closing;
    let start = at + 1 + usize::from(closing);
    // Up to 127 bytes, then its `>`.
    let inside = bytes[start.min(bytes.len())..]
        .iter()
        .take(128)
        .position(|byte| matches!(byte, b'>' | b'<'))
        .filter(|end| bytes[start + end] == b'>')
        .map(|end| &source[start..start + end]);
    let Some(inside) = inside else {
        out.push('<');
        return at + 1;
    };
    let after = start + inside.len() + 1;
    let name = inside.trim_start_matches(' ');
    likely &= name.len() == inside.len();
    let (name, params) = name.split_once(' ').unwrap_or((name, ""));
    likely &= name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'/'));
    if name.eq_ignore_ascii_case("font") {
        if closing {
            font_closed(fonts, depth, out);
        } else if *depth < FONTS - 1 {
            font_opened(params, fonts, depth, out);
        }
    } else if let [style] = name.as_bytes()
        && STYLES.contains(&style.to_ascii_lowercase())
    {
        let _ = write!(
            out,
            r"{{\{}{}}}",
            style.to_ascii_lowercase() as char,
            u8::from(!closing)
        );
    } else if name.eq_ignore_ascii_case("br") || name.eq_ignore_ascii_case("br/") {
        out.push_str(r"\N");
    } else if !likely {
        out.push('<');
        return at + 1;
    }
    after
}

/// A `<font>` with `params` opened inside `fonts`, `depth` deep: what it
/// sets, over what it's in.
fn font_opened<'a>(
    params: &'a str,
    fonts: &mut [Font<'a>; FONTS],
    depth: &mut usize,
    out: &mut String,
) {
    let mut font = fonts[*depth];
    let mut rest = params;
    while !rest.is_empty() {
        if let Some((value, _)) = param(rest, "size=") {
            let digits = value.bytes().take_while(u8::is_ascii_digit).count();
            if let Ok(size) = value[..digits].parse() {
                font.size = Some(size);
                let _ = write!(out, r"{{\fs{size}}}");
            }
        } else if let Some((value, _)) = param(rest, "color=") {
            if let Some(color) = super::colors::parse(value) {
                font.color = Some(color);
                let _ = write!(out, r"{{\c&H{color:X}&}}");
            }
        } else if let Some((value, quoted)) = param(rest, "face=") {
            let end = value
                .find(if quoted { '"' } else { ' ' })
                .unwrap_or(value.len());
            let face = &value[..end];
            font.face = Some(face);
            let _ = write!(out, r"{{\fn{face}}}");
            rest = &value[end..];
        }
        rest = rest.find(' ').map_or("", |space| &rest[space + 1..]);
    }
    *depth += 1;
    fonts[*depth] = font;
}

/// The value of the parameter `rest` starts with if it's `name` (with its
/// `=`), in any case, past a quote, and whether it's quoted.
fn param<'a>(rest: &'a str, name: &str) -> Option<(&'a str, bool)> {
    let head = rest.get(..name.len())?;
    head.eq_ignore_ascii_case(name).then(|| {
        let value = &rest[name.len()..];
        value
            .strip_prefix('"')
            .map_or((value, false), |value| (value, true))
    })
}

/// The innermost of `fonts`, `depth` deep, closed: back to what it's in.
fn font_closed(fonts: &[Font; FONTS], depth: &mut usize, out: &mut String) {
    if *depth == 0 {
        return;
    }
    let (closed, back) = (fonts[*depth], fonts[*depth - 1]);
    *depth -= 1;
    if closed.size.is_some() {
        match back.size {
            None => out.push_str(r"{\fs}"),
            Some(size) if back.size != closed.size => {
                let _ = write!(out, r"{{\fs{size}}}");
            }
            Some(_) => {}
        }
    }
    if closed.color.is_some() {
        match back.color {
            None => out.push_str(r"{\c}"),
            Some(color) if back.color != closed.color => {
                let _ = write!(out, r"{{\c&H{color:X}&}}");
            }
            Some(_) => {}
        }
    }
    if closed.face.is_some() {
        match back.face {
            None => out.push_str(r"{\fn}"),
            Some(face) if back.face != closed.face => {
                let _ = write!(out, r"{{\fn{face}}}");
            }
            Some(_) => {}
        }
    }
}

/// The `&` at `at` in `source`: the entity it starts, read, or an `&`.
/// Where what follows starts.
fn entity(source: &str, at: usize, out: &mut String) -> usize {
    let rest = &source[at + 1..];
    let read = rest
        .bytes()
        // A name ten bytes long at most.
        .take(11)
        .position(|byte| byte == b';')
        .and_then(|end| Some((char_of(&rest[..end])?, end)));
    let Some((c, end)) = read else {
        out.push('&');
        return at + 1;
    };
    match c {
        '\u{a0}' => out.push_str(r"\h"),
        '{' => out.push_str(r"\{"),
        '}' => out.push_str(r"\}"),
        c => out.push(c),
    }
    at + 1 + end + 1
}

/// The character an entity named `name` stands for: `&amp;`, `&lt;`,
/// `&gt;`, `&quot;`, `&apos;`, `&nbsp;` in any case, or a number.
pub(crate) fn char_of(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        // Digits alone: a number's parse takes a sign too.
        let (digits, radix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (number, 10),
        };
        if !digits.chars().all(|c| c.is_digit(radix)) {
            return None;
        }
        let code = u32::from_str_radix(digits, radix).ok()?;
        return char::from_u32(code).filter(|c| *c != '\0');
    }
    [
        ("amp", '&'),
        ("lt", '<'),
        ("gt", '>'),
        ("quot", '"'),
        ("apos", '\''),
        ("nbsp", '\u{a0}'),
    ]
    .into_iter()
    .find_map(|(entity, c)| name.eq_ignore_ascii_case(entity).then_some(c))
}

#[cfg(test)]
#[path = "tests/markup.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/markup_properties.rs"]
mod properties;
