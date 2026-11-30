use std::ffi::{CStr, CString, c_char};
use std::ptr;

use objc::runtime::{Class, Object};
use objc::{class, msg_send, sel, sel_impl};

use super::{Paired, plays_sound};

type Id = *mut Object;

// Referenced so the framework is linked, and its class there to find.
#[link(name = "IOBluetooth", kind = "framework")]
unsafe extern "C" {
    #[link_name = "OBJC_CLASS_$_IOBluetoothDevice"]
    static DEVICE: u8;
}

/// What macOS wants an app that uses Bluetooth to say it's for.
const USAGE_KEY: &str = "NSBluetoothAlwaysUsageDescription";

/// Whether this process may use Bluetooth: its Info.plist says what
/// for, as Plays.app's does. One that doesn't is stopped.
pub fn may_use() -> bool {
    let Ok(key) = CString::new(USAGE_KEY) else {
        return false;
    };
    // SAFETY: class messages Foundation always answers; `key` outlives
    // the string made from it, which the autorelease pool keeps.
    unsafe {
        let pool: Id = msg_send![class!(NSAutoreleasePool), new];
        let bundle: Id = msg_send![class!(NSBundle), mainBundle];
        let key: Id = msg_send![class!(NSString), stringWithUTF8String: key.as_ptr()];
        let said = !bundle.is_null() && {
            let value: Id = msg_send![bundle, objectForInfoDictionaryKey: key];
            !value.is_null()
        };
        let _: () = msg_send![pool, drain];
        said
    }
}

fn device_class() -> &'static Class {
    // SAFETY: the class the framework exports.
    unsafe { &*ptr::addr_of!(DEVICE).cast::<Class>() }
}

/// `string`'s text, if there's a string.
///
/// # Safety
///
/// `string` is null or an `NSString`.
unsafe fn text(string: Id) -> Option<String> {
    if string.is_null() {
        return None;
    }
    // SAFETY: an NSString answers `UTF8String`, with text that lives
    // as long as it does, here the autorelease pool's.
    let bytes: *const c_char = unsafe { msg_send![string, UTF8String] };
    (!bytes.is_null()).then(|| {
        // SAFETY: as above, and not null.
        unsafe { CStr::from_ptr(bytes) }
            .to_string_lossy()
            .into_owned()
    })
}

pub fn paired() -> Vec<Paired> {
    if !may_use() {
        return Vec::new();
    }
    let class = device_class();
    let mut found = Vec::new();
    // SAFETY: `pairedDevices` is an NSArray of IOBluetoothDevice, each
    // answering these; all are kept by the pool until it drains.
    unsafe {
        let pool: Id = msg_send![class!(NSAutoreleasePool), new];
        let devices: Id = msg_send![class, pairedDevices];
        let count: usize = if devices.is_null() {
            0
        } else {
            msg_send![devices, count]
        };
        for i in 0..count {
            let device: Id = msg_send![devices, objectAtIndex: i];
            let major: u32 = msg_send![device, deviceClassMajor];
            let minor: u32 = msg_send![device, deviceClassMinor];
            if !plays_sound(major, minor) {
                continue;
            }
            let name = text(msg_send![device, name]);
            let address = text(msg_send![device, addressString]);
            if let (Some(name), Some(address)) = (name, address) {
                found.push(Paired { address, name });
            }
        }
        let _: () = msg_send![pool, drain];
    }
    found
}

pub fn connect(address: &str) -> Result<(), String> {
    if !may_use() {
        return Err("only Plays.app may use Bluetooth".into());
    }
    let class = device_class();
    let address_text = CString::new(address).map_err(|err| err.to_string())?;
    // SAFETY: as in `paired`; `openConnection` waits for the device and
    // returns an IOReturn.
    let status: i32 = unsafe {
        let pool: Id = msg_send![class!(NSAutoreleasePool), new];
        let string: Id = msg_send![class!(NSString), stringWithUTF8String: address_text.as_ptr()];
        let device: Id = msg_send![class, deviceWithAddressString: string];
        let status = if device.is_null() {
            -1
        } else {
            msg_send![device, openConnection]
        };
        let _: () = msg_send![pool, drain];
        status
    };
    match status {
        0 => Ok(()),
        -1 => Err(format!("no device at {address}")),
        status => Err(format!("{address} didn't connect (IOReturn {status:#x})")),
    }
}
