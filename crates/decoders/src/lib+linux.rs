//! Hardware decoding with VA-API, NVDEC (CUDA) and VDPAU.

use std::ffi::{CStr, c_int, c_void};

use ffmpeg::codec;
use ffmpeg::ffi::{self, AVHWDeviceType as Kind};
use ffmpeg_next as ffmpeg;

/// The device types to try, with the best one first.
pub const KINDS: &[Kind] = &[
    Kind::AV_HWDEVICE_TYPE_VAAPI,
    Kind::AV_HWDEVICE_TYPE_CUDA,
    Kind::AV_HWDEVICE_TYPE_VDPAU,
];

/// This is `false` on Linux, because FFmpeg manages the reference frames there
/// and a flush releases them.
pub const KEEPS_REFERENCES: bool = false;

/// This is `false` on Linux, because it is not known for these APIs.
pub const ONE_AT_A_TIME: bool = false;

/// Returns `true` for all codecs, because the answer is not known before
/// decoding starts. The decoder changes to software at the first error.
pub fn decodes(_: codec::Id, _: Kind) -> bool {
    true
}

/// Returns `true` if the VA-API driver of `device` can decode a codec.
///
/// The result is always `false` for ProRes. It is also `false` for CUDA and
/// VDPAU, because they do not give this information.
pub fn says_decodes(
    id: codec::Id,
    _: Option<[u8; 4]>,
    kind: Kind,
    device: *mut ffi::AVBufferRef,
) -> bool {
    // VAProfile's values, of va.h.
    let profiles: &[c_int] = match id {
        // Main, High and Constrained Baseline.
        codec::Id::H264 => &[6, 7, 13],
        // Main and Main 10.
        codec::Id::HEVC => &[17, 18],
        codec::Id::VP9 => &[19, 20, 21, 22],
        codec::Id::AV1 => &[32, 33],
        _ => return false,
    };
    kind == Kind::AV_HWDEVICE_TYPE_VAAPI
        && decoded_profiles(device)
            .is_some_and(|decoded| decoded.iter().any(|profile| profiles.contains(profile)))
}

/// FFmpeg's AVVAAPIDeviceContext, of hwcontext_vaapi.h, as far as its
/// display.
#[repr(C)]
struct VaapiDevice {
    display: *mut c_void,
}

/// The profiles VA-API decodes on `device`, a VA-API device: those with
/// the VLD entry point. Its functions are looked up in libva as FFmpeg
/// loaded it, so Plays doesn't link to it itself.
fn decoded_profiles(device: *mut ffi::AVBufferRef) -> Option<Vec<c_int>> {
    type Max = unsafe extern "C" fn(*mut c_void) -> c_int;
    type Profiles = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int) -> c_int;
    type Entrypoints = unsafe extern "C" fn(*mut c_void, c_int, *mut c_int, *mut c_int) -> c_int;
    const VLD: c_int = 1;
    fn find(name: &CStr) -> Option<*mut c_void> {
        // SAFETY: looking up a symbol by its name.
        let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        (!found.is_null()).then_some(found)
    }
    // SAFETY: the symbols are libva's, of these types (va.h); `device` is
    // a VA-API device context, whose hwctx is an AVVAAPIDeviceContext; each
    // list is as long as libva says its most is.
    unsafe {
        let most_profiles: Max = std::mem::transmute(find(c"vaMaxNumProfiles")?);
        let query_profiles: Profiles = std::mem::transmute(find(c"vaQueryConfigProfiles")?);
        let most_entrypoints: Max = std::mem::transmute(find(c"vaMaxNumEntrypoints")?);
        let query_entrypoints: Entrypoints =
            std::mem::transmute(find(c"vaQueryConfigEntrypoints")?);
        let context = (*device).data.cast::<ffi::AVHWDeviceContext>();
        let display = (*(*context).hwctx.cast::<VaapiDevice>()).display;
        let mut profiles = vec![0; usize::try_from(most_profiles(display)).ok()?];
        let mut count = 0;
        if query_profiles(display, profiles.as_mut_ptr(), &mut count) != 0 {
            return None;
        }
        profiles.truncate(usize::try_from(count).ok()?);
        let mut entrypoints = vec![0; usize::try_from(most_entrypoints(display)).ok()?];
        profiles.retain(|&profile| {
            let mut count = 0;
            query_entrypoints(display, profile, entrypoints.as_mut_ptr(), &mut count) == 0
                && entrypoints[..usize::try_from(count).unwrap_or(0)].contains(&VLD)
        });
        Some(profiles)
    }
}
