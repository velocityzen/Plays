use super::*;

/// Its binary is named as it names itself, which macOS's menu bar shows.
#[test]
fn its_binary_is_named_as_it_names_itself() {
    assert_eq!(env!("CARGO_BIN_NAME"), NAME);
}

/// Its own info is logged where `RUST_LOG` doesn't say, and that of what
/// takes its senders: the filter names each crate as its logs do.
#[test]
fn its_own_info_is_logged_and_its_receivers() {
    let own = module_path!().split("::").next().unwrap();
    for logs in [own, "airplay", "dlna", "peers"] {
        let filter = format!("{logs}=info");
        assert!(LOG.split(',').any(|it| it == filter), "{logs}: {LOG}");
    }
}
