//! Plays: fonts added from bytes of their own (`Cow::Owned`), as subtitles
//! bring them, each of a collection on its own, found by the names libass
//! finds them by.

use std::sync::Arc;

use font_kit::{
    error::SelectionError, family_handle::FamilyHandle, file_type::FileType,
    font::Font as FontKitFont, handle::Handle,
};
use smallvec::SmallVec;

use super::MacTextSystemState;
use crate::Result;

/// A font added from bytes of its own, by the names libass finds
/// it by.
pub(super) struct Embedded {
    families: SmallVec<[String; 2]>,
    /// Its full names, then its PostScript name.
    names: SmallVec<[String; 2]>,
    handle: Handle,
}

impl MacTextSystemState {
    /// The fonts `bytes` holds, each of a collection on its own,
    /// those not added yet (by PostScript name), noted by their names; the
    /// fonts found for those names are forgotten, to be found again.
    pub(super) fn add_owned(&mut self, bytes: Arc<Vec<u8>>) -> Result<()> {
        let count = match FontKitFont::analyze_bytes(bytes.clone())? {
            FileType::Single => 1,
            FileType::Collection(count) => count,
        };
        for index in 0..count {
            let font = FontKitFont::from_bytes(bytes.clone(), index)?;
            let Some(postscript_name) = font.postscript_name() else {
                continue;
            };
            if self
                .memory_source
                .select_by_postscript_name(&postscript_name)
                .is_ok()
            {
                continue;
            }
            // A collection's font is copied out of it as it loads: added
            // so, it isn't each time it loads again.
            let handle = match font.copy_font_data() {
                Some(data) => Handle::from_memory(data, 0),
                None => Handle::from_memory(bytes.clone(), index),
            };
            let (families, names) = names(&font, postscript_name);
            let named = |family: &str| {
                families
                    .iter()
                    .chain(&names)
                    .any(|name| name.eq_ignore_ascii_case(family))
            };
            self.font_selections.retain(|font, _| !named(&font.family));
            self.font_ids_by_font_key
                .retain(|key, _| !named(&key.font_family));
            self.memory_source.add_font(handle.clone())?;
            self.embedded.push(Embedded {
                families,
                names,
                handle,
            });
        }
        Ok(())
    }

    /// The fonts added from bytes of their own of family `name`, in
    /// any case, else the first of that full or PostScript name, as libass
    /// finds fonts.
    pub(super) fn embedded_family(&self, name: &str) -> Result<FamilyHandle, SelectionError> {
        let of = |names: &[String]| names.iter().any(|known| known.eq_ignore_ascii_case(name));
        let mut fonts: Vec<Handle> = self
            .embedded
            .iter()
            .filter(|font| of(&font.families))
            .map(|font| font.handle.clone())
            .collect();
        if fonts.is_empty() {
            fonts.extend(
                self.embedded
                    .iter()
                    .find(|font| of(&font.names))
                    .map(|font| font.handle.clone()),
            );
        }
        if fonts.is_empty() {
            return Err(SelectionError::NotFound);
        }
        Ok(FamilyHandle::from_font_handles(fonts.into_iter()))
    }
}

/// The families and the full names of `font` as libass finds it by
/// them, in its Microsoft name records, else Core Text's family; its
/// `postscript_name` after the full names.
fn names(
    font: &FontKitFont,
    postscript_name: String,
) -> (SmallVec<[String; 2]>, SmallVec<[String; 2]>) {
    const NAME: u32 = u32::from_be_bytes(*b"name");
    const MICROSOFT: usize = 3;
    const FAMILY: usize = 1;
    const FULL: usize = 4;
    let (mut families, mut names) = (SmallVec::new(), SmallVec::new());
    if let Some(table) = font.load_font_table(NAME) {
        let read = |at: usize| {
            table
                .get(at..at + 2)
                .map(|bytes| usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
        };
        let (count, strings) = (read(2).unwrap_or(0), read(4).unwrap_or(0));
        for record in (6..).step_by(12).take(count) {
            let field = |at: usize| read(record + 2 * at);
            let (Some(platform), Some(id), Some(length), Some(offset)) =
                (field(0), field(3), field(4), field(5))
            else {
                break;
            };
            let at = strings + offset;
            let Some(text) = table.get(at..at + length) else {
                continue;
            };
            let list = match (platform, id) {
                (MICROSOFT, FAMILY) => &mut families,
                (MICROSOFT, FULL) => &mut names,
                _ => continue,
            };
            let units = text
                .chunks_exact(2)
                .map(|unit| u16::from_be_bytes([unit[0], unit[1]]));
            let name: String = char::decode_utf16(units)
                .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect();
            if !name.is_empty() && !list.contains(&name) {
                list.push(name);
            }
        }
    }
    if families.is_empty() {
        families.push(font.family_name());
    }
    names.push(postscript_name);
    (families, names)
}

#[cfg(test)]
#[path = "tests/embedded.rs"]
mod tests;
