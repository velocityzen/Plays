use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use finder_details::{Stored, store};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::super::effects::tests::{play, playing};
use super::*;
use crate::settings::Save;
use crate::testing::fixture;
use test_hooks::testing::test_folder;

/// A copy of the fixture `name` in the new folder `folder`.
fn copied(name: &str, folder: &str) -> PathBuf {
    let folder = test_folder(folder);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    fs::write(&path, fs::read(fixture(name)).unwrap()).unwrap();
    path
}

fn set(on: bool, cx: &mut TestAppContext) {
    cx.update(|cx| Settings::update(cx, Save::Now, |s| s.get_info_details = on));
}

/// Gives `block` the time to write the details.
fn settle(block: &Entity<Block>, cx: &mut VisualTestContext) {
    block.update(cx, |block, cx| block.background_tick(cx));
    cx.run_until_parked();
}

/// Whether the file at `path` has its details. It has them after this.
fn had_details(path: &Path) -> bool {
    store(path).unwrap() == Stored::Unchanged
}

#[gpui::test]
fn a_file_that_plays_gets_its_details_once_the_setting_is_on(cx: &mut TestAppContext) {
    let path = copied("clip.mp4", "get-info-on");
    let (block, mut cx) = playing(path.clone(), cx);
    // Turned on while the file plays, it is for this file too.
    set(true, &mut cx);
    settle(&block, &mut cx);
    assert!(had_details(&path));
}

#[gpui::test]
fn each_file_that_opens_gets_its_own(cx: &mut TestAppContext) {
    let first = copied("clip.mp4", "get-info-first");
    let second = copied("uncommon-order.mov", "get-info-second");
    let (block, mut cx) = playing(first.clone(), cx);
    set(true, &mut cx);
    settle(&block, &mut cx);
    play(&block, second.clone(), &mut cx);
    settle(&block, &mut cx);
    assert!(had_details(&first));
    assert!(had_details(&second));
}

#[gpui::test]
fn nothing_is_written_by_default(cx: &mut TestAppContext) {
    let path = copied("clip.mp4", "get-info-never");
    let (block, mut cx) = playing(path.clone(), cx);
    settle(&block, &mut cx);
    assert!(!had_details(&path));
}

#[gpui::test]
fn a_locked_file_plays_as_before(cx: &mut TestAppContext) {
    let path = copied("clip.mp4", "get-info-locked");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let (block, mut cx) = playing(path.clone(), cx);
    set(true, &mut cx);
    settle(&block, &mut cx);
    block.read_with(&cx, |block, _| {
        assert_eq!(block.player().error(), None);
        assert!(block.player().is_known());
    });
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!had_details(&path));
}
