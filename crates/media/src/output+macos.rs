//! The parts of CoreAudio that the `cpal` crate does not offer.
//!
//! They read properties of output devices, and report when a device is
//! connected or disconnected. CoreAudio identifies a device by its UID, a text
//! that stays the same.

use std::ffi::c_void;

use cpal::traits::DeviceTrait;

use super::{DeviceInfo, listed};

/// `kAudioObjectSystemObject`.
const SYSTEM_OBJECT: u32 = 1;
/// `kAudioHardwarePropertyDevices`, 'dev#'.
const DEVICES: u32 = u32::from_be_bytes(*b"dev#");
/// `kAudioObjectPropertyScopeGlobal`, 'glob'.
const SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
/// `kAudioObjectPropertyElementMain`.
const ELEMENT_MAIN: u32 = 0;
/// `kAudioObjectPropertyScopeOutput`, 'outp'.
const SCOPE_OUTPUT: u32 = u32::from_be_bytes(*b"outp");
/// `kAudioHardwarePropertyTranslateUIDToDevice`, 'uidd'.
const UID_TO_DEVICE: u32 = u32::from_be_bytes(*b"uidd");
/// `kAudioDevicePropertyStreams`, 'stm#'.
const STREAMS: u32 = u32::from_be_bytes(*b"stm#");
/// `kAudioStreamPropertyLatency`, 'ltnc'.
const LATENCY: u32 = u32::from_be_bytes(*b"ltnc");
/// `kAudioDevicePropertyTransportType`, 'tran'.
const TRANSPORT_TYPE: u32 = u32::from_be_bytes(*b"tran");
/// `kAudioDeviceTransportTypeBluetooth` and
/// `kAudioDeviceTransportTypeBluetoothLE`, 'blue' and 'blea'.
const BLUETOOTH: [u32; 2] = [u32::from_be_bytes(*b"blue"), u32::from_be_bytes(*b"blea")];
/// `kAudioDeviceTransportTypeBuiltIn`, 'bltn'.
const BUILT_IN: u32 = u32::from_be_bytes(*b"bltn");
/// `kAudioDevicePropertyDataSource`, 'ssrc'.
const DATA_SOURCE: u32 = u32::from_be_bytes(*b"ssrc");
/// The data source of a Mac's own speakers, 'ispk', rather than of
/// headphones plugged into it, 'hdpn'.
const INTERNAL_SPEAKER: u32 = u32::from_be_bytes(*b"ispk");

#[repr(C)]
struct PropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

type Listener = extern "C" fn(u32, u32, *const PropertyAddress, *mut c_void) -> i32;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectAddPropertyListener(
        object: u32,
        address: *const PropertyAddress,
        listener: Listener,
        client_data: *mut c_void,
    ) -> i32;
    fn AudioObjectGetPropertyDataSize(
        object: u32,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

/// The AudioObjectID of the device whose UID is `uid`, if there's one.
fn device(uid: &str) -> Option<u32> {
    use core_foundation::base::TCFType;
    use core_foundation::string::CFString;

    let uid = CFString::new(uid);
    let uid_ref = uid.as_concrete_TypeRef();
    let mut device = 0u32;
    let mut size = size_of::<u32>() as u32;
    let address = PropertyAddress {
        selector: UID_TO_DEVICE,
        scope: SCOPE_GLOBAL,
        element: ELEMENT_MAIN,
    };
    // SAFETY: the qualifier is a CFStringRef, alive while `uid` is, and
    // the answer an AudioObjectID, which `device` holds.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &address,
            size_of_val(&uid_ref) as u32,
            (&raw const uid_ref).cast(),
            &mut size,
            (&raw mut device).cast(),
        )
    };
    (status == 0 && device != 0).then_some(device)
}

/// The UInt32 `device` has for `selector` in `scope`, if it can be read.
fn number(device: u32, selector: u32, scope: u32) -> Option<u32> {
    let address = PropertyAddress {
        selector,
        scope,
        element: ELEMENT_MAIN,
    };
    let mut number = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the answer is a UInt32, which `number` holds.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &address,
            0,
            std::ptr::null(),
            &mut size,
            (&raw mut number).cast(),
        )
    };
    (status == 0).then_some(number)
}

/// Returns `true` if the device with this UID is connected by Bluetooth,
/// Classic or Low Energy. Returns `false` if the connection type cannot be
/// read.
pub fn is_bluetooth(uid: &str) -> bool {
    device(uid)
        .and_then(|device| number(device, TRANSPORT_TYPE, SCOPE_GLOBAL))
        .is_some_and(|transport| BLUETOOTH.contains(&transport))
}

/// Returns `true` if the device with this UID is the built-in speakers of the
/// Mac.
///
/// Some Intel Macs have one output for the speakers and the headphones. For
/// such an output, the result is `true` only while the speakers play. Returns
/// `false` if the properties cannot be read.
pub fn is_built_in_speakers(uid: &str) -> bool {
    device(uid).is_some_and(|device| {
        number(device, TRANSPORT_TYPE, SCOPE_GLOBAL) == Some(BUILT_IN)
            && number(device, DATA_SOURCE, SCOPE_OUTPUT) == Some(INTERNAL_SPEAKER)
    })
}

/// Returns the largest latency of the output streams of the device with this
/// UID, in frames. Returns 0 if it cannot be read.
pub fn stream_latency(uid: &str) -> u32 {
    let Some(device) = device(uid) else {
        return 0;
    };

    let address = PropertyAddress {
        selector: STREAMS,
        scope: SCOPE_OUTPUT,
        element: ELEMENT_MAIN,
    };
    let mut size = 0u32;
    // SAFETY: only the size is written.
    let status =
        unsafe { AudioObjectGetPropertyDataSize(device, &address, 0, std::ptr::null(), &mut size) };
    if status != 0 {
        return 0;
    }
    let mut streams = vec![0u32; size as usize / size_of::<u32>()];
    // SAFETY: `streams` has room for `size` bytes of AudioStreamIDs.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &address,
            0,
            std::ptr::null(),
            &mut size,
            streams.as_mut_ptr().cast(),
        )
    };
    if status != 0 {
        return 0;
    }
    streams.truncate(size as usize / size_of::<u32>());

    let address = PropertyAddress {
        selector: LATENCY,
        scope: SCOPE_GLOBAL,
        element: ELEMENT_MAIN,
    };
    streams
        .into_iter()
        .filter_map(|stream| {
            let mut latency = 0u32;
            let mut size = size_of::<u32>() as u32;
            // SAFETY: the answer is a UInt32, which `latency` holds.
            let status = unsafe {
                AudioObjectGetPropertyData(
                    stream,
                    &address,
                    0,
                    std::ptr::null(),
                    &mut size,
                    (&raw mut latency).cast(),
                )
            };
            (status == 0).then_some(latency)
        })
        .max()
        .unwrap_or(0)
}

type Changed = Box<dyn Fn() + Send + Sync>;

extern "C" fn devices_changed(
    _: u32,
    _: u32,
    _: *const PropertyAddress,
    client_data: *mut c_void,
) -> i32 {
    // SAFETY: the `Changed` leaked in `watch_devices`, never freed.
    let changed = unsafe { &*client_data.cast::<Changed>() };
    changed();
    0
}

/// Calls `changed` each time an output device is connected or disconnected,
/// for as long as the program runs.
pub fn watch_devices(changed: Changed) {
    let address = PropertyAddress {
        selector: DEVICES,
        scope: SCOPE_GLOBAL,
        element: ELEMENT_MAIN,
    };
    // Listened to for as long as the app runs, so never freed.
    let client_data = Box::into_raw(Box::new(changed)).cast::<c_void>();
    // SAFETY: `address` is read during the call; `client_data` lives
    // forever and is only read, by `devices_changed`.
    let status = unsafe {
        AudioObjectAddPropertyListener(SYSTEM_OBJECT, &address, devices_changed, client_data)
    };
    if status != 0 {
        log::warn!("can't follow audio outputs coming and going: OSStatus {status}");
    }
}

/// Returns every connected output device that can play.
pub fn devices() -> Vec<DeviceInfo> {
    listed()
}

/// Returns the stream latency of `device` in frames, as [`stream_latency`]
/// reads it.
pub fn device_latency(device: &cpal::Device) -> u32 {
    device.id().ok().map_or(0, |id| stream_latency(id.id()))
}
