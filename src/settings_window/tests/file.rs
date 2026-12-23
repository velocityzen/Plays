use super::*;
use crate::files;

#[test]
fn the_menu_shows_the_file_only_where_there_is_one() {
    assert_eq!(
        items(true),
        [Item::Show, Item::Export, Item::Import, Item::Reset]
    );
    assert_eq!(items(false), [Item::Export, Item::Import, Item::Reset]);
    let apart: Vec<Item> = items(true)
        .into_iter()
        .filter(|item| item.apart())
        .collect();
    assert_eq!(apart, [Item::Reset], "a line above putting it all back");
}

#[test]
fn a_copy_written_is_read_back_as_the_same_settings() {
    let folder = files::test_folder("settings-copy");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(EXPORT_NAME);
    let mut settings = Settings::default();
    // The one there is replaced, not written over: a hard link keeps it.
    write_copy(&path, "before").unwrap();
    fs::hard_link(&path, folder.join("before")).unwrap();
    settings.file_details = !settings.file_details;
    write_copy(&path, &settings.to_json().unwrap()).unwrap();
    assert_eq!(fs::read_to_string(folder.join("before")).unwrap(), "before");
    let read = read_copy(&path).unwrap();
    assert_eq!(read.file_details, settings.file_details);
    assert_eq!(read.to_json().unwrap(), settings.to_json().unwrap());
}

#[test]
fn a_copy_that_isnt_settings_or_isnt_there_wont_read() {
    let folder = files::test_folder("settings-not-a-copy");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("notes.txt");
    assert!(read_copy(&path).is_err(), "nothing there");
    write_copy(&path, "not JSON").unwrap();
    assert!(read_copy(&path).is_err());
}
