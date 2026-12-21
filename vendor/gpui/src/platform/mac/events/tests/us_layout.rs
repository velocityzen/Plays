//! Plays: each key named as the US layout types it.

use super::super::*;
use super::*;
use crate::platform::mac::alone::alone;
use crate::platform::mac::kTISPropertyInputSourceID;
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::CFString;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCreateInputSourceList(properties: CFDictionaryRef, all: bool) -> CFArrayRef;
}

/// What the US layout types at `code` with `modifiers`, as
/// `chars_for_modified_key` asks the layout that's on.
fn us_types(code: CGKeyCode, modifiers: u32) -> String {
    unsafe {
        let id = CFString::wrap_under_get_rule(kTISPropertyInputSourceID);
        let us = CFString::from_static_string("com.apple.keylayout.US");
        let query = CFDictionary::from_CFType_pairs(&[(id.as_CFType(), us.as_CFType())]);
        let sources: CFArray<CFType> = CFArray::wrap_under_create_rule(TISCreateInputSourceList(
            query.as_concrete_TypeRef(),
            true,
        ));
        let source = sources.get(0).expect("macOS has the US layout");
        let data = TISGetInputSourceProperty(
            source.as_CFTypeRef() as *mut _,
            kTISPropertyUnicodeKeyLayoutData as *const c_void,
        ) as CFDataRef;
        let mut dead = 0;
        let mut buffer = [0u16; 4];
        let mut length = 0;
        UCKeyTranslate(
            CFDataGetBytePtr(data) as *const c_void,
            code,
            0,
            modifiers,
            LMGetKbdType() as u32,
            0,
            &mut dead,
            buffer.len(),
            &mut length,
            buffer.as_mut_ptr(),
        );
        String::from_utf16(&buffer[..length]).unwrap()
    }
}

#[test]
fn each_key_is_named_as_the_us_layout_types_it() {
    if !alone(
        module_path!(),
        "each_key_is_named_as_the_us_layout_types_it",
    ) {
        return;
    }
    let mut named = 0;
    for code in 0..128 {
        if let Some((plain, shifted)) = us_key(code) {
            assert_eq!(plain, us_types(code, NO_MOD), "key {code}");
            assert_eq!(shifted, us_types(code, SHIFT_MOD), "key {code} with shift");
            named += 1;
        }
    }
    // The letters, the digits and the eleven symbols' keys.
    assert_eq!(named, 26 + 10 + 11);
}

/// Keys that type no letter, digit or symbol are not named by the US
/// layout, but as before: return, tab, space, delete, escape, the arrows,
/// the keypad's keys and the ISO key beside shift.
#[test]
fn other_keys_are_not_named_by_the_us_layout() {
    for code in [
        10, 36, 48, 49, 51, 53, 65, 67, 69, 75, 76, 78, 81, 82, 92, 123, 124, 125, 126,
    ] {
        assert_eq!(us_key(code), None, "key {code}");
    }
}
