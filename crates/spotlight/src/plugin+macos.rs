//! The plug-in that Spotlight loads.
//!
//! Spotlight asks for importers in the way of COM: a factory function returns an
//! object, whose first field points to a table of functions. The header
//! `MDImporter.h` of macOS defines the table and the ids.

use std::ffi::c_void;
use std::panic::catch_unwind;
use std::path::Path;
use std::ptr;
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use ffmpeg_next as ffmpeg;
use objc2_core_foundation::{
    CFArray, CFMutableDictionary, CFNumber, CFPlugIn, CFRetained, CFString, CFType, CFURL, CFUUID,
    CFUUIDBytes, HRESULT, LPVOID, ULONG,
};

use media::probe::Probe;

use crate::attributes::{Value, attributes};

/// The id of the factory function, which `Info.plist` has too.
const FACTORY: [u8; 16] = [
    0x1F, 0xD0, 0x5E, 0xE9, 0x7F, 0x77, 0x42, 0x9D, 0x84, 0x7B, 0x4E, 0x7F, 0x62, 0x16, 0x7B, 0x58,
];
/// `kMDImporterTypeID`: a plug-in that imports the attributes of files.
const IMPORTER_TYPE: [u8; 16] = [
    0x8B, 0x08, 0xC4, 0xBF, 0x41, 0x5B, 0x11, 0xD8, 0xB3, 0xF9, 0x00, 0x03, 0x93, 0x67, 0x26, 0xFC,
];
/// `kMDImporterURLInterfaceID`: an importer that takes the URL of a file.
const URL_INTERFACE: [u8; 16] = [
    0x13, 0xF6, 0x0F, 0x02, 0x36, 0x22, 0x4F, 0x35, 0x98, 0x91, 0xEC, 0x10, 0xE6, 0xCD, 0x08, 0xF8,
];
/// `IUnknown`, the interface that each object has.
const UNKNOWN_INTERFACE: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

const S_OK: HRESULT = 0;
const E_NOINTERFACE: HRESULT = 0x8000_0004_u32 as HRESULT;

type Attributes = CFMutableDictionary<CFString, CFType>;

/// The table of functions, `MDImporterURLInterfaceStruct`.
#[repr(C)]
struct Functions {
    reserved: *mut c_void,
    query_interface: unsafe extern "C" fn(*mut c_void, CFUUIDBytes, *mut LPVOID) -> HRESULT,
    add_ref: unsafe extern "C" fn(*mut c_void) -> ULONG,
    release: unsafe extern "C" fn(*mut c_void) -> ULONG,
    import:
        unsafe extern "C" fn(*mut c_void, *const Attributes, *const CFString, *const CFURL) -> u8,
}

// SAFETY: the table is never changed, and its functions can run on any thread.
unsafe impl Sync for Functions {}

static FUNCTIONS: Functions = Functions {
    reserved: ptr::null_mut(),
    query_interface,
    add_ref,
    release,
    import,
};

/// The object that Spotlight gets, which it counts the users of.
#[repr(C)]
struct Importer {
    functions: &'static Functions,
    users: AtomicU32,
}

/// Returns a new importer with one user, or null if `kind` is not the id of
/// importers.
///
/// # Safety
///
/// `kind` must be null or point to a valid id.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PlaysImporterFactory(
    _allocator: *const c_void,
    kind: *const CFUUID,
) -> *mut c_void {
    // SAFETY: the caller passes a valid id, or null.
    let kind = unsafe { kind.as_ref() }.map(CFUUID::uuid_bytes);
    if kind.map(bytes) != Some(IMPORTER_TYPE) {
        return ptr::null_mut();
    }
    CFPlugIn::add_instance_for_factory(factory().as_deref());
    let importer = Importer {
        functions: &FUNCTIONS,
        users: AtomicU32::new(1),
    };
    Box::into_raw(Box::new(importer)).cast()
}

fn factory() -> Option<CFRetained<CFUUID>> {
    CFUUID::from_uuid_bytes(None, id(FACTORY))
}

unsafe extern "C" fn query_interface(
    this: *mut c_void,
    interface: CFUUIDBytes,
    found: *mut LPVOID,
) -> HRESULT {
    let known = [URL_INTERFACE, UNKNOWN_INTERFACE].contains(&bytes(interface));
    if known {
        // SAFETY: the caller has a user of `this`, as the interface demands.
        unsafe { add_ref(this) };
    }
    // SAFETY: the caller passes a place for the answer.
    unsafe { *found = if known { this } else { ptr::null_mut() } };
    if known { S_OK } else { E_NOINTERFACE }
}

unsafe extern "C" fn add_ref(this: *mut c_void) -> ULONG {
    // SAFETY: `this` is an importer of the factory with a user left.
    let importer = unsafe { &*this.cast::<Importer>() };
    importer.users.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "C" fn release(this: *mut c_void) -> ULONG {
    let importer = this.cast::<Importer>();
    // SAFETY: `this` is an importer of the factory with a user left.
    let users = unsafe { &(*importer).users }.fetch_sub(1, Ordering::Release) - 1;
    if users == 0 {
        fence(Ordering::Acquire);
        // SAFETY: the factory made it with `Box::into_raw`, and the last user is
        // gone.
        drop(unsafe { Box::from_raw(importer) });
        CFPlugIn::remove_instance_for_factory(factory().as_deref());
    }
    users
}

/// Puts what the file at `url` contains into `into`. Returns 0 if the file
/// cannot be read.
unsafe extern "C" fn import(
    _this: *mut c_void,
    into: *const Attributes,
    _content_type: *const CFString,
    url: *const CFURL,
) -> u8 {
    // SAFETY: the caller passes a valid dictionary and URL, or null.
    let (Some(into), Some(url)) = (unsafe { (into.as_ref(), url.as_ref()) }) else {
        return 0;
    };
    let Some(path) = url.to_file_path() else {
        return 0;
    };
    // A panic must not go on into Spotlight.
    let Ok(Some(found)) = catch_unwind(|| read(&path)) else {
        return 0;
    };
    for (name, value) in found {
        into.set(&CFString::from_str(name), &object(value));
    }
    1
}

/// What the file at `path` contains, or `None` if FFmpeg cannot read it.
fn read(path: &Path) -> Option<Vec<(&'static str, Value)>> {
    static FFMPEG: Once = Once::new();
    FFMPEG.call_once(|| {
        ffmpeg_safe::init().ok();
        ffmpeg::util::log::set_level(ffmpeg::util::log::Level::Quiet);
    });
    // The sandbox hides the files next to it.
    Probe::of_file_alone(path)
        .ok()
        .map(|probe| attributes(&probe))
}

fn object(value: Value) -> CFRetained<CFType> {
    match value {
        Value::Number(number) => CFNumber::new_f64(number).into(),
        Value::Text(text) => CFString::from_str(&text).into(),
        Value::Texts(texts) => {
            let texts: Vec<_> = texts.iter().map(|text| CFString::from_str(text)).collect();
            let texts = CFArray::from_retained_objects(&texts);
            // SAFETY: an array of strings is an array, whatever is in it.
            unsafe { CFRetained::cast_unchecked(texts) }
        }
    }
}

fn id(b: [u8; 16]) -> CFUUIDBytes {
    // SAFETY: both are 16 bytes, of which each value is valid.
    unsafe { std::mem::transmute(b) }
}

fn bytes(id: CFUUIDBytes) -> [u8; 16] {
    // SAFETY: as in `id`.
    unsafe { std::mem::transmute(id) }
}

#[cfg(test)]
#[path = "tests/plugin+macos.rs"]
mod tests;
