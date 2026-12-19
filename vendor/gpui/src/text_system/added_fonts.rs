//! Plays: fonts added once each, however often they're handed over, as
//! subtitles hand over the fonts each file brings, and the fonts found for
//! names forgotten once some are added.

use std::{
    borrow::Cow,
    hash::{BuildHasher as _, RandomState},
};

use collections::HashSet;
use parking_lot::Mutex;

use super::TextSystem;
use crate::Result;

/// A hash of each font added, keyed for this process.
#[derive(Default)]
pub(super) struct AddedFonts(Mutex<(RandomState, HashSet<u64>)>);

impl TextSystem {
    /// Add a font's data to the text system: those not added yet, by a hash
    /// of their bytes, and forget which fonts were found for which, as those
    /// added may now be found for some, those not found before too. How many
    /// were new. One that won't load isn't tried again.
    pub fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<usize> {
        let fonts: Vec<_> = {
            let mut added = self.added_fonts.0.lock();
            let (key, hashes) = &mut *added;
            fonts
                .into_iter()
                .filter(|font| hashes.insert(key.hash_one(font.as_ref())))
                .collect()
        };
        if fonts.is_empty() {
            return Ok(0);
        }
        let count = fonts.len();
        let added = self.platform_text_system.add_fonts(fonts);
        self.font_ids_by_font.write().clear();
        added.map(|()| count)
    }
}

#[cfg(test)]
#[path = "tests/added_fonts.rs"]
mod tests;
