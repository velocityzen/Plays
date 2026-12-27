//! The files that PlayCast keeps between runs, in the folder `playcast` of the
//! user's config folder.
//!
//! The files hold these things:
//!
//! - the settings
//! - the identities for AirPlay and for Plays, with the paired senders, so
//!   that senders do not pair again after a restart
//! - the ids that DLNA and Google Cast senders know PlayCast by
//! - the layout of the window

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use airplay::receiver::{Identity, Paired};
use chromecast::receiver::Certificate;
use peers::{Capabilities, Codec, Controller, Hdr};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::device::{Device, SignIn};
use crate::speed::{Late, Speed};

/// The folder that holds the files of PlayCast.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Folder(PathBuf);

impl Folder {
    /// Returns the folder of the user, or `None` if the system has no config
    /// folder.
    pub fn user() -> Option<Self> {
        dirs::config_dir().map(|config| Self(config.join("playcast")))
    }

    /// Returns the folder at `path`.
    #[cfg(test)]
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

/// The settings of PlayCast.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The device to emulate. The default is an Apple TV 4K.
    pub device: Device,
    /// The name that senders show for the device. The default is "PlayCast".
    pub name: String,
    /// The way that senders sign in to an AirPlay device. The default is a
    /// PIN.
    pub sign_in: SignIn,
    /// The password for [`SignIn::Password`]. The default is empty.
    pub password: String,
    /// The speed limit for fetches. The default is no limit.
    pub speed: Speed,
    /// The delay of the answers to senders. The default is no delay.
    pub late: Late,
    /// The capabilities to report when PlayCast emulates a Plays. The default
    /// is [`plays_default`].
    #[serde(with = "told")]
    pub plays: Capabilities,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            device: Device::AppleTv4k,
            name: "PlayCast".into(),
            sign_in: SignIn::Pin,
            password: String::new(),
            speed: Speed::Unlimited,
            late: Late::default(),
            plays: plays_default(),
        }
    }
}

/// Returns the default capabilities of an emulated Plays.
///
/// It decodes every codec and every kind of ProRes on the GPU. It shows PQ and
/// HLG on a 4K screen, and plays stereo sound.
pub fn plays_default() -> Capabilities {
    Capabilities {
        decodes: Codec::ALL.into(),
        hdr: Hdr::ALL.into(),
        screen: Some((3840, 2160)),
        channels: Some(2),
    }
}

/// What a Plays says it can do, kept as its advert's TXT record says it,
/// and read back as one is: what can't be read isn't said.
mod told {
    use super::{BTreeMap, Capabilities, Deserialize, Deserializer, Serialize, Serializer};

    /// Writes capabilities in the form of the TXT record that advertises them.
    pub fn serialize<S: Serializer>(told: &Capabilities, to: S) -> Result<S::Ok, S::Error> {
        let txt: BTreeMap<&str, String> = told.txt().into_iter().collect();
        txt.serialize(to)
    }

    /// Reads capabilities that [`serialize`] wrote. Values that cannot be read
    /// are left out.
    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Capabilities, D::Error> {
        let txt = BTreeMap::<String, String>::deserialize(from)?;
        Ok(Capabilities::from_txt(|key| {
            txt.get(key).map(String::as_str)
        }))
    }
}

const SETTINGS: &str = "settings.json";
const AIRPLAY: &str = "airplay.json";
const PLAYS: &str = "plays.json";
const DLNA: &str = "dlna.json";
const CHROMECAST: &str = "chromecast.json";
const LAYOUT: &str = "layout.json";

impl Settings {
    /// Reads the settings from `folder`. Returns the defaults if there is no
    /// file, or if it cannot be read.
    pub fn read(folder: &Folder) -> Self {
        read(folder, SETTINGS).unwrap_or_default()
    }

    /// Saves the settings in `folder`.
    pub fn write(&self, folder: &Folder) -> io::Result<()> {
        write(folder, SETTINGS, self)
    }
}

/// The layout of the window.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// The headings of the groups that are folded.
    pub folded: BTreeSet<String>,
    /// Whether the log is shown.
    pub log: bool,
    /// Whether the column to the left of the video is shown.
    pub left: bool,
    /// Whether the column to the right of the video is shown.
    pub right: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            folded: BTreeSet::new(),
            log: true,
            left: true,
            right: true,
        }
    }
}

/// A panel of the window that the user can hide.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    /// The column to the left of the video.
    Left,
    /// The log under the video.
    Log,
    /// The column to the right of the video.
    Right,
}

impl Pane {
    /// All panels, from left to right.
    pub const ALL: [Self; 3] = [Self::Left, Self::Log, Self::Right];
}

impl Layout {
    /// Returns `true` if `pane` is shown.
    pub fn shows(&self, pane: Pane) -> bool {
        match pane {
            Pane::Left => self.left,
            Pane::Log => self.log,
            Pane::Right => self.right,
        }
    }

    /// Shows or hides `pane`. Returns `true` if this changed the layout.
    pub fn show(&mut self, pane: Pane, shown: bool) -> bool {
        let at = match pane {
            Pane::Left => &mut self.left,
            Pane::Log => &mut self.log,
            Pane::Right => &mut self.right,
        };
        std::mem::replace(at, shown) != shown
    }

    /// Reads the layout from `folder`.
    ///
    /// If there is no file, or if it cannot be read, every group is open and
    /// every panel is shown.
    pub fn read(folder: &Folder) -> Self {
        read(folder, LAYOUT).unwrap_or_default()
    }

    /// Saves the layout in `folder`.
    pub fn write(&self, folder: &Folder) -> io::Result<()> {
        write(folder, LAYOUT, self)
    }
}

/// Reads the AirPlay identity from `folder`.
///
/// If there is no file, or if it cannot be read, this creates a new identity
/// and saves it.
pub fn airplay_identity(folder: &Folder) -> Identity {
    if let Some(kept) = read::<KeptIdentity>(folder, AIRPLAY).and_then(KeptIdentity::identity) {
        return kept;
    }
    let identity = Identity::new();
    if let Err(err) = keep_airplay_identity(folder, &identity) {
        log::warn!("could not keep who PlayCast is on AirPlay: {err}");
    }
    identity
}

/// Saves the AirPlay identity in `folder` for the next run.
pub fn keep_airplay_identity(folder: &Folder, identity: &Identity) -> io::Result<()> {
    write(folder, AIRPLAY, &KeptIdentity::of(identity))
}

/// An identity as kept: its keys in hex.
#[derive(Serialize, Deserialize)]
struct KeptIdentity {
    id: String,
    key: String,
    paired: Vec<KeptPaired>,
}

#[derive(Serialize, Deserialize)]
struct KeptPaired {
    id: String,
    key: String,
}

impl KeptIdentity {
    fn of(identity: &Identity) -> Self {
        Self {
            id: identity.id.clone(),
            key: hex(&identity.key),
            paired: identity
                .paired
                .iter()
                .map(|paired| KeptPaired {
                    id: paired.id.clone(),
                    key: hex(&paired.key),
                })
                .collect(),
        }
    }

    /// The identity, if every key in it is one.
    fn identity(self) -> Option<Identity> {
        let paired = self
            .paired
            .into_iter()
            .map(|paired| {
                Some(Paired {
                    id: paired.id,
                    key: unhex(&paired.key)?,
                })
            })
            .collect::<Option<_>>()?;
        Some(Identity {
            id: self.id,
            key: unhex(&self.key)?,
            paired,
        })
    }
}

/// The identity of an emulated Plays, with the senders that paired with it.
#[derive(Clone, PartialEq, Debug)]
pub struct PlaysIdentity {
    /// The secret that the key pair is made from. See [`peers::identity`].
    pub secret: [u8; 32],
    /// The paired senders, with the oldest first. Each has the name that it
    /// gave when it paired, or `None` if it gave no name.
    pub senders: Vec<(Controller, Option<String>)>,
}

impl PlaysIdentity {
    /// Creates an identity with a random key and no paired senders.
    pub fn new() -> Self {
        Self {
            secret: peers::Identity::new("").secret(),
            senders: Vec::new(),
        }
    }
}

/// Reads the identity of the emulated Plays from `folder`.
///
/// If there is no file, or if it cannot be read, this creates a new identity
/// and saves it.
pub fn plays_identity(folder: &Folder) -> PlaysIdentity {
    if let Some(kept) = read::<KeptPlays>(folder, PLAYS).and_then(KeptPlays::identity) {
        return kept;
    }
    let identity = PlaysIdentity::new();
    if let Err(err) = keep_plays_identity(folder, &identity) {
        log::warn!("could not keep who PlayCast is as a Plays: {err}");
    }
    identity
}

/// Saves the identity of the emulated Plays in `folder` for the next run.
pub fn keep_plays_identity(folder: &Folder, identity: &PlaysIdentity) -> io::Result<()> {
    write(folder, PLAYS, &KeptPlays::of(identity))
}

/// Who it is to other Plays as kept: its keys in hex.
#[derive(Serialize, Deserialize)]
struct KeptPlays {
    secret: String,
    senders: Vec<KeptSender>,
}

#[derive(Serialize, Deserialize)]
struct KeptSender {
    id: String,
    key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

impl KeptPlays {
    fn of(identity: &PlaysIdentity) -> Self {
        Self {
            secret: hex(&identity.secret),
            senders: identity
                .senders
                .iter()
                .map(|(sender, name)| KeptSender {
                    id: sender.id.clone(),
                    key: hex(&sender.key),
                    name: name.clone(),
                })
                .collect(),
        }
    }

    /// The identity, if every key in it is one.
    fn identity(self) -> Option<PlaysIdentity> {
        let senders = self
            .senders
            .into_iter()
            .map(|sender| {
                let key = unhex(&sender.key)?;
                Some((Controller { id: sender.id, key }, sender.name))
            })
            .collect::<Option<_>>()?;
        Some(PlaysIdentity {
            secret: unhex(&self.secret)?,
            senders,
        })
    }
}

/// What DLNA senders know it by, its UDN, as kept.
#[derive(Serialize, Deserialize)]
struct KeptRenderer {
    udn: String,
}

/// Returns a new UDN, the unique name of a DLNA device. It is `uuid:` with a
/// random UUID.
pub fn new_udn() -> String {
    // Version 4's, and its variant.
    let bits = fastrand::u128(..) & !(0xf << 76) & !(0b11 << 62) | 4 << 76 | 0b10 << 62;
    let hex = format!("{bits:032x}");
    let groups = [0..8, 8..12, 12..16, 16..20, 20..32].map(|group| &hex[group]);
    format!("uuid:{}", groups.join("-"))
}

/// Whether `udn` is one as `new_udn` makes them.
fn is_udn(udn: &str) -> bool {
    udn.strip_prefix("uuid:").is_some_and(|uuid| {
        uuid.len() == 36
            && uuid.char_indices().all(|(at, char)| match at {
                8 | 13 | 18 | 23 => char == '-',
                _ => char.is_ascii_hexdigit(),
            })
    })
}

/// Reads the UDN from `folder`.
///
/// If there is no file, or if it holds no valid UDN, this creates a new one
/// and saves it.
pub fn udn(folder: &Folder) -> String {
    let kept = read::<KeptRenderer>(folder, DLNA).map(|kept| kept.udn);
    if let Some(udn) = kept.filter(|udn| is_udn(udn)) {
        return udn;
    }
    let udn = new_udn();
    if let Err(err) = write(folder, DLNA, &KeptRenderer { udn: udn.clone() }) {
        log::warn!("could not keep who PlayCast is on DLNA: {err}");
    }
    udn
}

/// The identity that Google Cast senders know PlayCast by.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CastIdentity {
    /// The id of the device, which is 32 hexadecimal digits.
    pub id: String,
    /// The certificate that the device shows to senders.
    pub certificate: Certificate,
}

impl CastIdentity {
    /// Creates an identity with a random id and a new certificate.
    ///
    /// Returns an error if the certificate cannot be created.
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            id: format!("{:032x}", fastrand::u128(..)),
            certificate: Certificate::new()?,
        })
    }

    /// Reads the identity from `folder`.
    ///
    /// If there is no file, or if it cannot be read, this creates a new
    /// identity and saves it. Returns an error if the new certificate cannot
    /// be created.
    pub fn read(folder: &Folder) -> io::Result<Self> {
        let kept = read::<KeptCast>(folder, CHROMECAST).and_then(KeptCast::identity);
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let identity = Self::new()?;
        identity.keep(folder);
        Ok(identity)
    }

    /// Saves the identity in `folder` for the next run. A failure is only
    /// logged.
    pub fn keep(&self, folder: &Folder) {
        let kept = KeptCast {
            id: self.id.clone(),
            certificate: hex(self.certificate.der()),
            key: hex(self.certificate.key()),
        };
        if let Err(err) = write(folder, CHROMECAST, &kept) {
            log::warn!("could not keep who PlayCast is on Google Cast: {err}");
        }
    }
}

/// What Google Cast senders know it by as kept: its certificate and key in
/// hex.
#[derive(Serialize, Deserialize)]
struct KeptCast {
    id: String,
    certificate: String,
    key: String,
}

impl KeptCast {
    /// The identity, if its id is one, and its certificate and key are a
    /// pair.
    fn identity(self) -> Option<CastIdentity> {
        let is_id = self.id.len() == 32 && self.id.bytes().all(|byte| byte.is_ascii_hexdigit());
        let certificate = Certificate::of(bytes(&self.certificate)?, bytes(&self.key)?).ok()?;
        is_id.then_some(CastIdentity {
            id: self.id,
            certificate,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The bytes `text` says in hex, two digits each.
fn bytes(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

/// 32 bytes, from 64 hex digits.
fn unhex(text: &str) -> Option<[u8; 32]> {
    bytes(text)?.try_into().ok()
}

/// The file `name` in `folder`, read as JSON; `None` where there's none,
/// or it isn't what's kept there, which is said.
fn read<T: for<'a> Deserialize<'a>>(folder: &Folder, name: &str) -> Option<T> {
    let path = folder.file(name);
    let text = match fs::read(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        Err(err) => {
            log::warn!("could not read {}: {err}", path.display());
            return None;
        }
    };
    serde_json::from_slice(&text)
        .inspect_err(|err| log::warn!("{} is not as PlayCast keeps it: {err}", path.display()))
        .ok()
}

/// How many files this process has begun to write, each beside its own
/// under a name of its own.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Write `value` as JSON to the file `name` in `folder`, making the folder
/// if need be: to a file beside it first, on the disk before it takes the
/// name, so a crash leaves the file as it was. It's the user's alone, as
/// keys are in it.
fn write<T: Serialize>(folder: &Folder, name: &str, value: &T) -> io::Result<()> {
    fs::create_dir_all(&folder.0)?;
    let path = folder.file(name);
    let beside = folder.file(&format!(
        ".{name}.{}.{}",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let text = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let written = create(&beside).and_then(|mut file| {
        file.write_all(&text)?;
        file.sync_all()
    });
    if let Err(err) = written.and_then(|()| fs::rename(&beside, &path)) {
        let _ = fs::remove_file(&beside);
        return Err(err);
    }
    Ok(())
}

/// A new file, readable and writable by its owner alone.
fn create(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
#[path = "tests/kept.rs"]
mod tests;
