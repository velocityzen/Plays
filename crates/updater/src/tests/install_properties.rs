use std::path::Path;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::support::Scratch;

/// The versions at the install, where an update is put together, and
/// where the install goes as one swaps in: none where nothing is.
#[derive(Clone, Debug, Default, PartialEq)]
struct Places {
    install: Option<u32>,
    staging: Option<u32>,
    old: Option<u32>,
}

/// An install, an app bundle or a binary, as updates are put together,
/// swapped in, cut short and cleaned up after, and what it should be.
struct Updates {
    scratch: Scratch,
    install: Install,
    folder: bool,
    model: Places,
    versions: u32,
}

impl Updates {
    fn new(folder: bool) -> Self {
        let scratch = Scratch::new();
        let install = Install::at(scratch.join(if folder { "Plays.app" } else { "plays" }));
        let mut updates = Self {
            scratch,
            install,
            folder,
            model: Places::default(),
            versions: 0,
        };
        updates.model.install = Some(updates.put(&updates.install.path.clone()));
        updates
    }

    /// A version never put anywhere before, put at `at`.
    fn put(&mut self, at: &Path) -> u32 {
        self.versions += 1;
        let version = self.versions.to_string();
        if self.folder {
            fs::create_dir_all(at.join("Contents")).unwrap();
            fs::write(at.join("Contents/version"), version).unwrap();
        } else {
            fs::write(at, version).unwrap();
        }
        self.versions
    }

    fn version_at(&self, at: &Path) -> Option<u32> {
        fs::symlink_metadata(at).ok()?;
        let file = if self.folder {
            at.join("Contents/version")
        } else {
            at.to_owned()
        };
        Some(fs::read_to_string(file).unwrap().parse().unwrap())
    }

    fn places(&self) -> Places {
        Places {
            install: self.version_at(&self.install.path),
            staging: self.version_at(&self.install.staging()),
            old: self.version_at(&self.install.old()),
        }
    }
}

#[hegel::state_machine]
impl Updates {
    /// An update put together over what was there, as one downloaded is.
    #[rule]
    fn stage(&mut self, _: TestCase) {
        let staging = self.install.staging();
        remove(&staging);
        self.model.staging = Some(self.put(&staging));
    }

    #[rule]
    fn swap(&mut self, _: TestCase) {
        let before = self.model.clone();
        let swapped = self.install.swap(&self.install.staging());
        let now = self.places();
        if let (Some(_), Some(staged)) = (before.install, before.staging) {
            swapped.unwrap();
            // What was aside stays where the system swaps at once: macOS
            // on the APFS a temporary folder is on, and Linux renaming over
            // a binary. Linux moves a bundle aside and throws it away, and
            // Windows keeps what it replaced aside until `clean`.
            let old = if cfg!(windows) {
                before.install
            } else if cfg!(target_os = "linux") && self.folder {
                None
            } else {
                before.old
            };
            assert_eq!(now.old, old, "{now:?}");
            self.model = Places {
                install: Some(staged),
                staging: None,
                old,
            };
        } else {
            assert!(swapped.is_err(), "nothing to swap, swapped");
            assert_eq!(now, before, "nothing to swap, and it changed");
        }
    }

    /// A swap cut short: the install moved aside, and the update never
    /// moved in.
    #[rule]
    fn cut_short(&mut self, tc: TestCase) {
        tc.assume(self.model.install.is_some());
        remove(&self.install.old());
        fs::rename(&self.install.path, self.install.old()).unwrap();
        self.model.old = self.model.install.take();
    }

    #[rule]
    fn clean(&mut self, _: TestCase) {
        self.install.clean();
        let Places { install, old, .. } = self.model;
        self.model = Places {
            install: install.or(old),
            ..Places::default()
        };
    }

    /// The install thrown away, from outside.
    #[rule]
    fn uninstall(&mut self, tc: TestCase) {
        tc.assume(self.model.install.is_some());
        remove(&self.install.path);
        self.model.install = None;
    }

    #[invariant]
    fn is_as_modeled(&self, _: TestCase) {
        assert_eq!(self.places(), self.model);
    }

    #[invariant]
    fn leaves_nothing_else(&self, _: TestCase) {
        let names = [
            self.install.path.clone(),
            self.install.staging(),
            self.install.old(),
        ]
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned());
        for name in self.scratch.names("") {
            assert!(names.contains(&name), "{name} left");
        }
    }
}

/// Updates put together, swapped in, cut short and cleaned up after in
/// any order lose no install, but one thrown away, and leave nothing but
/// what's left of them.
#[hegel::test]
fn updates_in_any_order_keep_the_install(tc: TestCase) {
    let folder = tc.draw(gs::booleans());
    hegel::stateful::machine(Updates::new(folder)).run(tc);
}
