use std::path::PathBuf;
use std::{fmt, io};

/// The reason that an update failed.
///
/// Each message is a phrase that can follow "can't update: ".
#[derive(Debug)]
pub enum Error {
    /// A file on this computer cannot be read or written.
    Io(io::Error),
    /// The server answered the request to `url` with the HTTP error `status`.
    Http { url: String, status: u16 },
    /// The server at `url` cannot be reached, or stopped answering. `message`
    /// is the reason.
    Network { url: String, message: String },
    /// The URL does not use HTTPS. Tests and debug builds also accept HTTP to
    /// this computer. Contains the URL.
    Insecure(String),
    /// The server at `url` sent more than `limit` bytes.
    TooBig { url: String, limit: u64 },
    /// A signature in the feed is not correct, or comes from an unknown key.
    /// Contains a description.
    Signature(String),
    /// The feed is not valid, or belongs to another app. Contains a
    /// description.
    Feed(String),
    /// The feed is expired.
    Expired,
    /// The feed is older than one that was read earlier.
    Older,
    /// A download, or a file in it, does not have the expected contents.
    /// Contains its name or address.
    Mismatch(String),
    /// The update file is not valid, or does not fit the installed app.
    /// Contains a description.
    Update(String),
    /// The updater cannot replace the app at its current location.
    NotInstalled(NotInstalled),
    /// The folder of the app is not writable. Contains the folder.
    Permission(PathBuf),
    /// The code signature of the update is not correct, or is not from the
    /// same team as the running app. This happens only on macOS.
    CodeSignature(String),
    /// The caller stopped the download.
    Cancelled,
}

/// The reason that the updater cannot replace the app at its current location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotInstalled {
    /// The app runs from the `target` folder of Cargo.
    BuiltFromSource,
    /// The executable is not in an app bundle. This happens only on macOS.
    NotAnApp,
    /// macOS runs the app from a temporary copy (App Translocation), because
    /// the user did not move it after the download.
    Translocated,
    /// A package manager or a store installed the app, and also updates it.
    /// Contains its name.
    Managed(&'static str),
    /// The executable of the app cannot be found.
    NoExecutable,
}

/// The result of an update operation.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn update(why: impl Into<String>) -> Self {
        Self::Update(why.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Http { url, status } => write!(f, "{url} answered HTTP {status}"),
            Self::Network { url, message } => write!(f, "{url}: {message}"),
            Self::Insecure(url) => write!(f, "{url} isn't HTTPS"),
            Self::TooBig { url, limit } => write!(f, "{url} is over {limit} bytes"),
            Self::Signature(why) => write!(f, "a signature in the feed doesn't hold: {why}"),
            Self::Feed(why) => write!(f, "the feed isn't one: {why}"),
            Self::Expired => write!(f, "the feed is out of date"),
            Self::Older => write!(f, "the feed is older than one read before"),
            Self::Mismatch(what) => write!(f, "{what} isn't what the feed says"),
            Self::Update(why) => write!(f, "the update doesn't apply: {why}"),
            Self::NotInstalled(why) => write!(f, "{why}"),
            Self::Permission(folder) => write!(f, "{} can't be written to", folder.display()),
            Self::CodeSignature(why) => write!(f, "the update's code signature: {why}"),
            Self::Cancelled => write!(f, "it was stopped"),
        }
    }
}

impl fmt::Display for NotInstalled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuiltFromSource => write!(f, "it was built from source"),
            Self::NotAnApp => write!(f, "it isn't running as an app"),
            Self::Translocated => write!(
                f,
                "it runs where it was downloaded: move it to Applications"
            ),
            Self::Managed(by) => write!(f, "{by} installed it, and updates it"),
            Self::NoExecutable => write!(f, "where it runs from can't be told"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<NotInstalled> for Error {
    fn from(why: NotInstalled) -> Self {
        Self::NotInstalled(why)
    }
}
