//! The classes that Cocoa calls for scripts. `resources/macos/Plays.sdef` names
//! them.
//!
//! - `PlaysScriptWindow` and `PlaysScriptBlock` stand for a window and a block.
//!   They hold only its id.
//! - `PlaysScriptCommand` runs a verb.
//! - `NSApplication` gets a getter and a setter for each property of the app.

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Imp, NSObject, NSObjectProtocol, Sel};
use objc2::{AnyThread as _, ClassType, DefinedClass as _, Message as _, define_class, msg_send};
use objc2_app_kit::NSApplication;
use objc2_foundation::{
    NSArray, NSDictionary, NSScriptClassDescription, NSScriptCommand, NSScriptObjectSpecifier,
    NSString, NSURL, NSUniqueIDSpecifier,
};
use serde_json::Value;

use super::objects::{Got, Subject, app_keys};
use super::values::{Coded as _, arguments, code, from_object, to_object, to_script};
use super::{check_allowed, with_app};
use crate::api::{self, Answer, Error};

/// The number of an error of a script for each error of a command:
/// `errAEEventFailed`, or `errAEPrivilegeError` if Settings do not allow
/// control.
const FAILED: isize = -10000;
const NOT_ALLOWED: isize = -10004;

/// The attribute of an event with the object that `tell` names.
const TOLD: u32 = code(b"subj");
/// The type of that attribute if it names no object.
const NO_OBJECT: u32 = code(b"null");

/// The keys of the arguments of `run command`.
const TARGET_KEY: &str = "Target";
const ARGUMENTS_KEY: &str = "Arguments";

define_class!(
    /// A window or a block, by its id.
    // SAFETY: NSObject has nothing a subclass must do, and the class has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "PlaysScriptObject"]
    #[ivars = Retained<NSString>]
    pub(super) struct ScriptObject;

    unsafe impl NSObjectProtocol for ScriptObject {}

    impl ScriptObject {
        #[unsafe(method_id(initWithId:))]
        fn init_with_id(this: Allocated<Self>, id: &NSString) -> Retained<Self> {
            let this = this.set_ivars(id.retain());
            // SAFETY: NSObject's `init` takes nothing.
            unsafe { msg_send![super(this), init] }
        }

        // SAFETY: the types are those of `NSObject` in `NSKeyValueCoding`.
        #[unsafe(method_id(valueForKey:))]
        fn value_for_key(&self, key: &NSString) -> Option<Retained<AnyObject>> {
            let subject = self.subject();
            let name = key.to_string();
            if !subject.has(&name) {
                // SAFETY: as declared above.
                return unsafe { msg_send![super(self), valueForKey: key] };
            }
            get(&subject, &name)
        }

        // SAFETY: as for the getter.
        #[unsafe(method(setValue:forKey:))]
        fn set_value(&self, value: Option<&AnyObject>, key: &NSString) {
            set(&self.subject(), &key.to_string(), value);
        }

        /// What a script gets for the object: it names it by its id, so that it
        /// stays the same one as others open and close.
        #[unsafe(method_id(objectSpecifier))]
        fn object_specifier(&self) -> Option<Retained<NSScriptObjectSpecifier>> {
            self.specifier()
        }

        /// Runs a verb on this window or block.
        #[unsafe(method_id(playsRun:))]
        fn run(&self, command: &NSScriptCommand) -> Option<Retained<AnyObject>> {
            act(&self.subject(), command);
            None
        }
    }
);

impl ScriptObject {
    /// The window or the block that this stands for.
    fn subject(&self) -> Subject {
        let id = self.ivars().to_string();
        match self.isKindOfClass(ScriptWindow::class()) {
            true => Subject::Window(id),
            false => Subject::Block(id),
        }
    }

    /// The object as a script names it.
    fn specifier(&self) -> Option<Retained<NSScriptObjectSpecifier>> {
        // SAFETY: the class is one that Cocoa has a description for.
        let app =
            unsafe { NSScriptClassDescription::classDescriptionForClass(NSApplication::class()) }?;
        let key = match self.subject() {
            Subject::Window(_) => "playsWindows",
            _ => "playsBlocks",
        };
        // SAFETY: the id is text, as the dictionary says.
        let specifier = unsafe {
            NSUniqueIDSpecifier::initWithContainerClassDescription_containerSpecifier_key_uniqueID(
                NSUniqueIDSpecifier::alloc(),
                &app,
                None,
                &NSString::from_str(key),
                self.ivars(),
            )
        };
        Some(Retained::into_super(specifier))
    }
}

define_class!(
    /// A window, by its id.
    // SAFETY: `ScriptObject` has nothing a subclass must do, and the class
    // has no `Drop`.
    #[unsafe(super(ScriptObject, NSObject))]
    #[name = "PlaysScriptWindow"]
    pub(super) struct ScriptWindow;
);

define_class!(
    /// A block, by its id.
    // SAFETY: as for `ScriptWindow`.
    #[unsafe(super(ScriptObject, NSObject))]
    #[name = "PlaysScriptBlock"]
    pub(super) struct ScriptBlock;
);

define_class!(
    /// A verb, on what is in front, or `run command`. A verb on a window or on
    /// a block goes to [`ScriptObject`].
    // SAFETY: NSScriptCommand is made for subclasses that have
    // `performDefaultImplementation`, and the class has no `Drop`.
    #[unsafe(super(NSScriptCommand, NSObject))]
    #[name = "PlaysScriptCommand"]
    struct ScriptCommand;

    impl ScriptCommand {
        // SAFETY: the types are those of `NSScriptCommand`.
        #[unsafe(method_id(performDefaultImplementation))]
        fn perform(&self) -> Option<Retained<AnyObject>> {
            self.result()
        }
    }
);

impl ScriptCommand {
    /// Run the verb; what a script gets for it now, if anything.
    fn result(&self) -> Option<Retained<AnyObject>> {
        if self.verb() != "run command" {
            act(&Subject::App, self);
            return None;
        }
        match self.run_command() {
            Ok(Answer::Now(done)) => answered(done, self),
            Ok(Answer::Later(later)) => {
                self.suspendExecution();
                let command = self.retain();
                let waits = with_app(|cx| {
                    cx.spawn(async move |_| {
                        let done = answered(later.await, &command);
                        // SAFETY: the result is an object that a script
                        // can take, and this is the main thread, which the
                        // command was suspended on.
                        unsafe { command.resumeExecutionWithResult(done.as_deref()) };
                    })
                    .detach();
                    Ok(())
                });
                waits.map_err(|error| report(&error, self)).ok();
                None
            }
            Err(error) => {
                report(&error, self);
                None
            }
        }
    }

    /// Run the command that the script names, on the window or the block after
    /// `in`, or else on what `tell` names, with the arguments it gives.
    fn run_command(&self) -> Result<Answer, Error> {
        // First, as macOS asks for the windows to find what a script names.
        with_app(|cx| check_allowed(cx))?;
        let command = self.directParameter();
        let command = command
            .as_deref()
            .and_then(|id| id.downcast_ref::<NSString>())
            .ok_or_else(|| Error::failed("run command takes the id of a command"))?
            .to_string();
        let subject = self.subject()?;
        let names: Vec<&str> = api::find(&command)
            .map(|spec| spec.args.iter().map(|arg| arg.name).collect())
            .unwrap_or_default();
        let given = argument(self, ARGUMENTS_KEY);
        let args = match given.as_deref() {
            None => Value::Null,
            // Cocoa hands over a record as a descriptor, and other values as
            // objects.
            Some(given) => given
                .downcast_ref()
                .ok_or_else(|| "the arguments must be a record".to_owned())
                .and_then(|given| arguments(given, &names, &id_of))
                .map_err(|why| Error::bad_args(&command, why))?,
        };
        with_app(|cx| Ok(api::run_answered(subject.invocation(&command, args), cx)))
    }

    /// What the command acts on.
    fn subject(&self) -> Result<Subject, Error> {
        let told = || {
            // `tell application` names no object. Cocoa has the script fail if
            // it is asked for one.
            let told = self.appleEvent()?.attribute(TOLD)?;
            if told.kind() == NO_OBJECT {
                return None;
            }
            NSScriptObjectSpecifier::objectSpecifierWithDescriptor(&told)?
                .objectsByEvaluatingSpecifier()
        };
        let Some(named) = argument(self, TARGET_KEY).or_else(told) else {
            return Ok(Subject::App);
        };
        match object(&named) {
            Some(object) => Ok(object.subject()),
            None if named.downcast_ref::<NSApplication>().is_some() => Ok(Subject::App),
            None => Err(Error::failed("a command runs on one window or one block")),
        }
    }
}

/// `named` as the window or the block that it stands for.
fn object(named: &AnyObject) -> Option<&ScriptObject> {
    named.downcast_ref::<ScriptObject>()
}

/// The id of the window or the block that `specifier` names, if it is one and
/// is open.
fn id_of(specifier: &NSScriptObjectSpecifier) -> Option<String> {
    let named = specifier.objectsByEvaluatingSpecifier()?;
    Some(object(&named)?.ivars().to_string())
}

/// The argument of `command` with this key, with what it names found.
fn argument(command: &NSScriptCommand, key: &str) -> Option<Retained<AnyObject>> {
    let arguments: Retained<NSDictionary<NSString, AnyObject>> = command.evaluatedArguments()?;
    arguments.objectForKey(&NSString::from_str(key))
}

trait Verb {
    /// The name of the command in the dictionary, such as `next track`.
    fn verb(&self) -> String;
}

impl Verb for NSScriptCommand {
    fn verb(&self) -> String {
        self.commandDescription().commandName().to_string()
    }
}

/// Run the verb that `command` is on `subject`.
fn act(subject: &Subject, command: &NSScriptCommand) {
    let verb = command.verb();
    if let Err(error) = with_app(|cx| subject.act(&verb, cx)) {
        report(&error, command);
    }
}

/// The result of `command` for its script, or nothing and its error.
fn answered(done: Result<Value, Error>, command: &NSScriptCommand) -> Option<Retained<AnyObject>> {
    match done {
        Ok(Value::Null) => None,
        Ok(value) => Some(Retained::into_super(Retained::into_super(to_script(
            &value,
        )))),
        Err(error) => {
            report(&error, command);
            None
        }
    }
}

/// Have `command` fail in its script with `error`.
fn report(error: &Error, command: &NSScriptCommand) {
    command.setScriptErrorNumber(match error {
        Error::NotAllowed { .. } => NOT_ALLOWED,
        _ => FAILED,
    });
    command.setScriptErrorString(Some(&NSString::from_str(&error.to_string())));
}

/// Have the command that Cocoa runs now fail with `error`: `get`, `set`, or
/// any other that needed the value of a property.
fn report_current(error: &Error) {
    if let Some(command) = NSScriptCommand::currentCommand() {
        report(error, &command);
    }
}

/// The property of `subject` with this key, for Cocoa.
fn get(subject: &Subject, key: &str) -> Option<Retained<AnyObject>> {
    let got = with_app(|cx| subject.get(key, cx))
        .inspect_err(report_current)
        .ok()?;
    match got {
        Got::Value(value) => to_object(&value),
        Got::File(path) => {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
            Some(Retained::into_super(Retained::into_super(url)))
        }
        Got::Block(id) => Some(any(stand_in::<ScriptBlock>(&id?))),
        Got::Windows(ids) => Some(list(&ids, stand_in::<ScriptWindow>)),
        Got::Blocks(ids) => Some(list(&ids, stand_in::<ScriptBlock>)),
    }
}

/// Set the property of `subject` with this key, for Cocoa.
fn set(subject: &Subject, key: &str, value: Option<&AnyObject>) {
    let value = from_object(value);
    with_app(|cx| subject.set(key, value, cx))
        .inspect_err(report_current)
        .ok();
}

/// The object that stands for the window or the block with this id.
fn stand_in<T: ClassType>(id: &str) -> Retained<ScriptObject> {
    // SAFETY: `T` is `ScriptWindow` or `ScriptBlock`, a subclass of
    // `ScriptObject`, whose initializer takes an id.
    unsafe {
        let new: Allocated<ScriptObject> = msg_send![T::class(), alloc];
        msg_send![new, initWithId: &*NSString::from_str(id)]
    }
}

fn any(object: Retained<ScriptObject>) -> Retained<AnyObject> {
    Retained::into_super(Retained::into_super(object))
}

fn list(ids: &[String], stand_in: fn(&str) -> Retained<ScriptObject>) -> Retained<AnyObject> {
    let objects: Vec<Retained<ScriptObject>> = ids.iter().map(|id| stand_in(id)).collect();
    let array = NSArray::from_retained_slice(&objects);
    // SAFETY: an array of objects of a class is one of any objects.
    unsafe { Retained::cast_unchecked(array) }
}

/// Registers the classes, and gives the app its properties. Cocoa looks for
/// them once an Apple event comes.
pub(super) fn register() {
    ScriptWindow::class();
    ScriptBlock::class();
    ScriptCommand::class();
    for (key, settable) in app_keys() {
        // SAFETY: a getter takes nothing but the object and the selector, and
        // returns an object, as `app_get` does.
        add(
            key,
            unsafe { std::mem::transmute::<Getter, Imp>(app_get) },
            c"@@:",
        );
        if settable {
            // SAFETY: a setter takes an object too and returns nothing, as
            // `app_set` does.
            let imp = unsafe { std::mem::transmute::<Setter, Imp>(app_set) };
            add(&setter(key), imp, c"v@:@");
        }
    }
}

type Getter = unsafe extern "C-unwind" fn(&AnyObject, Sel) -> *mut AnyObject;
type Setter = unsafe extern "C-unwind" fn(&AnyObject, Sel, Option<&AnyObject>);

/// Give `NSApplication` the method `name`.
fn add(name: &str, method: Imp, types: &std::ffi::CStr) {
    let name = std::ffi::CString::new(name).expect("a selector without a zero byte");
    let class: *const AnyClass = NSApplication::class();
    // SAFETY: the class is there as long as the process, the types are those
    // of the method, and the names start with `plays` or `setPlays`, so they
    // are none of AppKit's. A method that is there already stays.
    unsafe {
        objc2::ffi::class_addMethod(
            class.cast_mut(),
            Sel::register(&name),
            method,
            types.as_ptr(),
        );
    }
}

/// The selector that sets the property `key`, as Cocoa looks for it.
fn setter(key: &str) -> String {
    let (first, rest) = key.split_at(1);
    format!("set{}{rest}:", first.to_uppercase())
}

unsafe extern "C-unwind" fn app_get(_: &AnyObject, key: Sel) -> *mut AnyObject {
    match get(&Subject::App, &key.name().to_string_lossy()) {
        Some(value) => Retained::autorelease_return(value),
        None => std::ptr::null_mut(),
    }
}

unsafe extern "C-unwind" fn app_set(_: &AnyObject, selector: Sel, value: Option<&AnyObject>) {
    let selector = selector.name().to_string_lossy();
    let settable = app_keys().into_iter().filter(|&(_, settable)| settable);
    if let Some((key, _)) = settable
        .into_iter()
        .find(|(key, _)| setter(key) == selector)
    {
        set(&Subject::App, key, value);
    }
}

#[cfg(test)]
#[path = "tests/applescript+macos.rs"]
mod tests;
