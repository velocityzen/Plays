//! What the ASS tests read lines with.

use super::{Dialogue, Script, parse};
use crate::cue::Text;

/// The format of a script's styles, as Aegisub writes it.
pub(crate) const FORMAT_LINE: &str = "Format: Name, Fontname, Fontsize, PrimaryColour, \
                                      SecondaryColour, OutlineColour, BackColour, Bold, Italic, \
                                      Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
                                      BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, \
                                      MarginV, Encoding";

/// A script 640 × 360 with a Default style and a boxed, bold Sign style.
pub(crate) fn script() -> Script {
    Script::parse(&format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: 640\nPlayResY: 360\n\n\
         [V4+ Styles]\n{FORMAT_LINE}\n\
         Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1.5,2,10,12,14,1\n\
         Style: Sign,Georgia,30,&H0000FFFF,&H000000FF,&H00FF0000,&H00000000,-1,1,1,0,100,100,0,0,3,1,0,8,5,6,7,1\n"
    ))
}

/// `text` as a line of `script` in the style `style`, with margins of
/// its own.
pub(crate) fn line(script: &Script, style: &str, margins: [u32; 3], text: &str) -> Text {
    let [left, right, vertical] = margins;
    let source = format!("0,0,{style},,{left},{right},{vertical},,{text}");
    let dialogue = Dialogue::parse(&source);
    parse(dialogue.text, Some((script, &dialogue))).unwrap()
}

/// How wide the outline of `text`'s first letter is, and how far off its
/// shadow is, across and down.
pub(crate) fn borders(text: &Text) -> ([f32; 2], [f32; 2]) {
    let look = text.spans[0].look.unwrap();
    (look.outline_width, look.shadow_offset)
}
