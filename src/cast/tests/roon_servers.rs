use std::fs;

use super::*;
use crate::cast::pairings::tests::TestKeys;

fn known(servers: &RoonServers) -> Vec<String> {
    servers
        .servers()
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

#[test]
fn servers_are_saved_in_the_apps_folder_and_read_back() {
    let folder = Folder::for_test("roon-servers");
    let servers = RoonServers::load(&folder, None);
    servers.keep("a", "Studio", "token-a");
    servers.keep("b", "den", "token-b");

    let again = RoonServers::load(&folder, None);
    assert_eq!(again.token("a").as_deref(), Some("token-a"));
    assert_eq!(again.token("b").as_deref(), Some("token-b"));
    assert_eq!(again.token("c"), None);
    assert!(again.knows("a") && !again.knows("c"));
    assert_eq!(known(&again), ["den", "Studio"], "by name");

    again.forget("b");
    let after = RoonServers::load(&folder, None);
    assert!(!after.knows("b"));
    assert_eq!(known(&after), ["Studio"]);
}

#[test]
fn a_broken_file_is_no_servers_and_is_kept_aside() {
    let folder = Folder::for_test("roon-servers-broken");
    let path = folder.file(FILE).unwrap();
    files::write_whole(&path, b"{ not json").unwrap();
    let servers = RoonServers::load(&folder, None);
    assert!(servers.servers().is_empty());
    servers.keep("a", "Den", "token");
    let again = RoonServers::load(&folder, None);
    assert_eq!(again.token("a").as_deref(), Some("token"));
    let aside = files::with_suffix(&path, ".bad");
    assert_eq!(fs::read(aside).unwrap(), b"{ not json");
}

#[test]
fn a_token_is_kept_in_the_keychain_not_the_file() {
    let folder = Folder::for_test("roon-servers-keychain");
    let keys = Arc::new(TestKeys::default());
    let servers = RoonServers::load(&folder, Some(keys.clone()));
    servers.keep("a", "Den", "secret-token");

    let accounts = keys.accounts();
    assert_eq!(accounts.len(), 1);
    assert_eq!(
        keys.labels.lock()[&accounts[0]],
        "Plays: enabled in Roon on Den"
    );
    let file = fs::read_to_string(folder.file(FILE).unwrap()).unwrap();
    assert!(!file.contains("secret-token"), "{file}");
    let again = RoonServers::load(&folder, Some(keys.clone()));
    assert_eq!(again.token("a").as_deref(), Some("secret-token"));
    *keys.locked.lock() = true;
    assert_eq!(again.token("a"), None, "nothing while it's locked");
    assert!(again.knows("a"));
}

#[test]
fn where_the_keychain_wont_keep_it_the_file_does() {
    let folder = Folder::for_test("roon-servers-keychain-refusing");
    RoonServers::load(&folder, Some(TestKeys::refusing())).keep("a", "Den", "token");
    let again = RoonServers::load(&folder, Some(TestKeys::refusing()));
    assert_eq!(again.token("a").as_deref(), Some("token"));
}

/// Enabled again, or forgotten, the token the keychain kept goes, and one
/// kept since stays.
#[test]
fn what_the_keychain_kept_for_a_server_goes_with_it() {
    let folder = Folder::for_test("roon-servers-keychain-gone");
    let keys = Arc::new(TestKeys::default());
    let servers = RoonServers::load(&folder, Some(keys.clone())).deleting_by(Spawner::Here);
    servers.keep("a", "Den", "first");
    servers.keep("b", "Studio", "other");
    servers.keep("a", "Den", "second");
    assert_eq!(keys.accounts().len(), 2);
    assert_eq!(servers.token("a").as_deref(), Some("second"));
    servers.forget("a");
    servers.forget("a");
    assert_eq!(keys.accounts().len(), 1);
    assert_eq!(servers.token("b").as_deref(), Some("other"));
}
