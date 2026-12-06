//! What Picture in Picture calls of CoreMedia and VideoToolbox that their
//! crates don't bind, and the functions newer systems have, found as the
//! app runs.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;

use core_foundation::array::CFArrayRef;
use core_foundation::base::{CFAllocatorRef, CFTypeRef, OSStatus};
use core_foundation::string::CFStringRef;
use core_video::pixel_buffer::CVPixelBufferRef;
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMFormatDescription, CMSampleBuffer, CMSampleTimingInfo, CMTime, CMTimebase,
};

pub(super) type CMClockRef = *const c_void;

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    pub(super) fn CMVideoFormatDescriptionCreateForImageBuffer(
        allocator: CFAllocatorRef,
        image: CVPixelBufferRef,
        description: *mut *const CMFormatDescription,
    ) -> OSStatus;
    pub(super) fn CMVideoFormatDescriptionMatchesImageBuffer(
        description: &CMFormatDescription,
        image: CVPixelBufferRef,
    ) -> u8;
    pub(super) fn CMSampleBufferCreateReadyWithImageBuffer(
        allocator: CFAllocatorRef,
        image: CVPixelBufferRef,
        description: &CMFormatDescription,
        timing: *const CMSampleTimingInfo,
        sample: *mut *const CMSampleBuffer,
    ) -> OSStatus;
    pub(super) fn CMSampleBufferGetSampleAttachmentsArray(
        sample: &CMSampleBuffer,
        create_if_necessary: u8,
    ) -> CFArrayRef;
    pub(super) fn CMClockGetHostTimeClock() -> CMClockRef;
    pub(super) fn CMTimebaseGetTime(timebase: &CMTimebase) -> CMTime;
    pub(super) fn CMTimebaseSetTime(timebase: &CMTimebase, time: CMTime) -> OSStatus;
    pub(super) fn CMTimebaseSetRate(timebase: &CMTimebase, rate: f64) -> OSStatus;
    fn CMTimeMakeWithSeconds(seconds: f64, timescale: i32) -> CMTime;
    fn CMTimeGetSeconds(time: CMTime) -> f64;

    pub(super) static kCMSampleAttachmentKey_DisplayImmediately: CFStringRef;
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    pub(super) fn VTSessionSetProperty(
        session: CFTypeRef,
        key: CFStringRef,
        value: CFTypeRef,
    ) -> OSStatus;
    pub(super) fn VTPixelTransferSessionCreate(
        allocator: CFAllocatorRef,
        session: *mut *mut c_void,
    ) -> OSStatus;
    pub(super) fn VTPixelTransferSessionTransferImage(
        session: *mut c_void,
        source: CVPixelBufferRef,
        destination: CVPixelBufferRef,
    ) -> OSStatus;
    pub(super) fn VTPixelTransferSessionInvalidate(session: *mut c_void);

    pub(super) static kVTPixelTransferPropertyKey_RealTime: CFStringRef;
    pub(super) static kVTPixelTransferPropertyKey_ScalingMode: CFStringRef;
    pub(super) static kVTScalingMode_CropSourceToCleanAperture: CFStringRef;
}

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// `RTLD_DEFAULT`: every image loaded.
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

/// A function or variable newer systems have, found as the app runs, so the
/// app still starts on systems without it.
pub(super) fn symbol(name: &CStr) -> Option<*mut c_void> {
    // SAFETY: looking a name up has no other effect.
    let found = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
    (!found.is_null()).then_some(found)
}

/// A Core Foundation object made for the caller, as a function named
/// "Create" makes one, if one was.
///
/// # Safety
/// `made` must be such an object, or null.
pub(super) unsafe fn owned<T: objc2_core_foundation::Type>(
    made: *const T,
) -> Option<CFRetained<T>> {
    // SAFETY: as the caller promises, it is the caller's to release.
    NonNull::new(made.cast_mut()).map(|made| unsafe { CFRetained::from_raw(made) })
}

pub(super) fn seconds(time: CMTime) -> f64 {
    // SAFETY: a pure function of its argument.
    unsafe { CMTimeGetSeconds(time) }
}

pub(super) fn time(seconds: f64) -> CMTime {
    // SAFETY: a pure function of its arguments.
    unsafe { CMTimeMakeWithSeconds(seconds, 600) }
}
