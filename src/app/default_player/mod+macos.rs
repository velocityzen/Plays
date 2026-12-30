//! The default player on macOS.
//!
//! macOS sets the default app for a file type, not for an extension. This
//! module finds the types of each extension on this Mac and the app that opens
//! each type. It then sets Plays for one type at a time.
//!
//! From macOS 12, it uses `NSWorkspace`. From macOS 26.4, this asks the user,
//! who answers "Use" or "Keep". Before macOS 12, it uses LaunchServices, which
//! does not ask.

use std::ffi::c_void;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use block2::RcBlock;
use core_foundation::base::TCFType;
use core_foundation::bundle::CFBundle;
use core_foundation::string::{CFString, CFStringRef};
use core_foundation::url::{CFURL, CFURLRef};
use file_types::{FORMATS, Format};
use futures::channel::oneshot;
use gpui::{App, AppContext as _, Task};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSBundle, NSError, NSObjectProtocol, NSString};

use super::previews::{self, PluginKit};
use super::{Made, Opener, Openers, System};
use crate::files::Folder;

/// The functions for macOS.
pub const OWN: System = System {
    unavailable_reason,
    read,
    make,
    follow,
};

/// The bundle identifier of Plays, as in `resources/macos/Info.plist`.
pub const BUNDLE_ID: &str = "com.2dubs.plays";

/// Every role an app can have for a type: viewer, editor and so on.
const ALL_ROLES: u32 = 0xFFFF_FFFF;

/// How long LaunchServices may take to say Plays opens a type, once macOS
/// said it does, and how often it's asked meanwhile.
const CATCH_UP: Duration = Duration::from_secs(2);
const CATCH_UP_POLL: Duration = Duration::from_millis(100);

/// The app that shows macOS's own prompts, such as whether Plays may open
/// a type.
const PROMPTS: &str = "com.apple.coreservices.uiagent";

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn UTTypeCreatePreferredIdentifierForTag(
        class: CFStringRef,
        tag: CFStringRef,
        conforming_to: CFStringRef,
    ) -> CFStringRef;
    fn LSCopyDefaultRoleHandlerForContentType(content_type: CFStringRef, role: u32) -> CFStringRef;
    fn LSCopyDefaultApplicationURLForContentType(
        content_type: CFStringRef,
        role: u32,
        error: *mut *const c_void,
    ) -> CFURLRef;
    fn LSSetDefaultRoleHandlerForContentType(
        content_type: CFStringRef,
        role: u32,
        handler: CFStringRef,
    ) -> i32;
}

/// The formats Plays offers itself for on macOS: those with a type.
fn offered() -> impl Iterator<Item = &'static Format> {
    FORMATS.iter().filter(|format| format.mac.is_some())
}

/// Returns the type that this Mac has for files with `extension`, which has no
/// leading dot.
///
/// Returns `None` if no app declares a type for it. macOS then creates a
/// temporary identifier that starts with `dyn.`, which is not useful here.
pub fn type_of(extension: &str) -> Option<String> {
    let class = CFString::from_static_string("public.filename-extension");
    let tag = CFString::new(extension);
    // SAFETY: both strings outlive the call, and a type returned is ours
    // to release (the Create rule), which wrapping it does.
    let id = unsafe {
        let id = UTTypeCreatePreferredIdentifierForTag(
            class.as_concrete_TypeRef(),
            tag.as_concrete_TypeRef(),
            std::ptr::null(),
        );
        (!id.is_null()).then(|| CFString::wrap_under_create_rule(id).to_string())
    }?;
    (!id.starts_with("dyn.")).then_some(id)
}

/// The types `format`'s files have on this Mac, one each, and its
/// extensions that have none.
fn types(format: &Format) -> (Vec<String>, Vec<&'static str>) {
    let mut types = Vec::new();
    let mut untyped = Vec::new();
    for &extension in format.extensions {
        match type_of(extension) {
            Some(id) if !types.contains(&id) => types.push(id),
            Some(_) => {}
            None => untyped.push(extension),
        }
    }
    (types, untyped)
}

/// The bundle identifier of the app that opens files of the type `id`.
fn handler(id: &str) -> Option<String> {
    let id = CFString::new(id);
    // SAFETY: the type outlives the call, and an identifier returned is
    // ours to release (the Copy rule), which wrapping it does.
    unsafe {
        let handler = LSCopyDefaultRoleHandlerForContentType(id.as_concrete_TypeRef(), ALL_ROLES);
        (!handler.is_null()).then(|| CFString::wrap_under_create_rule(handler).to_string())
    }
}

/// The name of the app that opens files of the type `id`: its bundle's,
/// without `.app`.
fn app_name(id: &str) -> Option<String> {
    let id = CFString::new(id);
    // SAFETY: the type outlives the call, which may leave no error (null
    // asked for); a URL returned is ours to release (the Copy rule), which
    // wrapping it does.
    let url = unsafe {
        let url = LSCopyDefaultApplicationURLForContentType(
            id.as_concrete_TypeRef(),
            ALL_ROLES,
            std::ptr::null_mut(),
        );
        (!url.is_null()).then(|| CFURL::wrap_under_create_rule(url))
    }?;
    let path = url.to_path()?;
    let name = Path::new(&path).file_stem()?.to_string_lossy().into_owned();
    Some(name)
}

/// Returns which app opens the files of `format`.
///
/// This is Plays if it opens every type of the format. Otherwise it is the app
/// for the first type that Plays does not open.
pub fn opener(format: &'static Format) -> Opener {
    let (types, _) = types(format);
    let other = types
        .iter()
        .find(|id| handler(id).as_deref() != Some(BUNDLE_ID));
    Opener {
        format,
        app: match other {
            Some(id) => app_name(id),
            None if types.is_empty() => None,
            None => Some("Plays".to_owned()),
        },
        plays: !types.is_empty() && other.is_none(),
    }
}

/// Returns the reason that Plays cannot be the default player, or `None` if it
/// can.
///
/// Plays must run as Plays.app, because LaunchServices finds an app by its
/// bundle identifier.
pub fn unavailable_reason() -> Option<String> {
    let bundle = CFBundle::main_bundle();
    let ours = bundle
        .info_dictionary()
        .find(CFString::from_static_string("CFBundleIdentifier"))
        .and_then(|id| id.downcast::<CFString>())
        .is_some_and(|id| id == BUNDLE_ID);
    (!ours).then(|| {
        "only Plays.app can be the default player, and this Plays isn't it: \
         script/bundle-macos makes it"
            .to_owned()
    })
}

/// Reads each format that Plays can open and its current app, in the
/// background.
pub fn read(cx: &mut App) -> Task<Openers> {
    cx.background_spawn(async { Ok(offered().map(opener).collect()) })
}

/// Switches the Quick Look preview of each sound format on if Plays is its
/// default player, and off if not, in the background.
///
/// Nothing happens if this is not Plays.app, which has the previews, or if Plays
/// has no folder for its files.
pub fn follow(cx: &mut App) {
    let extensions = NSBundle::mainBundle().builtInPlugInsURL();
    let extensions = extensions.and_then(|url| url.to_file_path());
    let (Some(path), Some(extensions), None) = (
        Folder::of(cx).file(previews::FILE),
        extensions,
        unavailable_reason(),
    ) else {
        return;
    };
    let kit = PluginKit {
        program: "/usr/bin/pluginkit".into(),
        extensions,
    };
    cx.background_spawn(async move {
        let plays = |format| opener(format).plays;
        previews::follow(&path, plays, |format, on| kit.switch(format, on));
    })
    .detach();
}

/// Makes Plays the default player for `formats`, one type at a time.
///
/// It waits for the answer of the user to each question before it continues
/// with the next type. The result comes from reading the defaults again. After
/// the answer "Use", it waits up to two seconds for LaunchServices to report
/// the change.
pub fn make(formats: Vec<&'static Format>, cx: &mut App) -> Task<Made> {
    if cfg!(test) {
        panic!("a test would change the apps this Mac opens files with");
    }
    cx.spawn(async move |cx| {
        let mut made = Made::default();
        for format in formats {
            let (types, untyped) = types(format);
            if types.is_empty() {
                let why = format!("this Mac has no type for .{} files", untyped.join(", ."));
                made.not_set.push((format, why));
                continue;
            }
            let mut used = false;
            for id in types
                .iter()
                .filter(|id| handler(id).as_deref() != Some(BUNDLE_ID))
            {
                if let Ok(Some(answered)) = cx.update(|_| ask(id)) {
                    used |= answered.await.unwrap_or(false);
                }
            }
            let mut now = opener(format);
            let since = Instant::now();
            while used && !now.plays && since.elapsed() < CATCH_UP {
                cx.background_executor().timer(CATCH_UP_POLL).await;
                now = opener(format);
            }
            if now.plays {
                made.set.push(format);
            } else {
                let why = match now.app {
                    Some(app) => format!("{app} still opens them"),
                    None => "macOS didn't change it".to_owned(),
                };
                made.not_set.push((format, why));
            }
        }
        made
    })
}

/// Ask macOS for Plays, this bundle, to open files of the type `id`. What
/// it returns hears once macOS has done, from 26.4 once the user answered,
/// whether it did (Use, not Keep); nothing when it's done already, as it is
/// before macOS 12.
fn ask(id: &str) -> Option<oneshot::Receiver<bool>> {
    let workspace = NSWorkspace::sharedWorkspace();
    let new_api = workspace
        .respondsToSelector(sel!(setDefaultApplicationAtURL:toOpenContentType:completionHandler:));
    // Found as it's asked for, as UTType is macOS 11's and Plays runs on 10.15.
    let Some(types) = AnyClass::get(c"UTType").filter(|_| new_api) else {
        let id = CFString::new(id);
        let plays = CFString::from_static_string(BUNDLE_ID);
        // SAFETY: both strings outlive the call.
        unsafe {
            LSSetDefaultRoleHandlerForContentType(
                id.as_concrete_TypeRef(),
                ALL_ROLES,
                plays.as_concrete_TypeRef(),
            )
        };
        return None;
    };
    let content_type = content_type(types, id)?;
    let app = NSBundle::mainBundle().bundleURL();
    let (done, answered) = oneshot::channel();
    let done = Mutex::new(Some(done));
    let callback = RcBlock::new(move |error: *mut NSError| {
        if let Some(done) = done.lock().ok().and_then(|mut done| done.take()) {
            done.send(error.is_null()).ok();
        }
    });
    // SAFETY: NSWorkspace's, which it answers, as asked above, on the main
    // thread, where `make` runs; it copies the block and keeps it until it
    // calls it.
    let () = unsafe {
        msg_send![&workspace, setDefaultApplicationAtURL: &*app,
            toOpenContentType: &*content_type,
            completionHandler: &*callback]
    };
    bring_prompt_forward();
    Some(answered)
}

/// The type `id` names, of `types`, UTType's class.
pub(super) fn content_type(types: &AnyClass, id: &str) -> Option<Retained<AnyObject>> {
    // SAFETY: UTType's class method, which takes a string and gives a type
    // or nil.
    unsafe { msg_send![types, typeWithIdentifier: &*NSString::from_str(id)] }
}

/// Bring macOS's prompt to the front, which it may put behind Plays'
/// windows, Settings floating over others with a player kept on top.
fn bring_prompt_forward() {
    let apps =
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(PROMPTS));
    if let Some(app) = apps.firstObject() {
        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
}
