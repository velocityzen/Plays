use super::*;

/// Its binary is named as it names itself, which macOS's menu bar shows.
#[test]
fn its_binary_is_named_as_it_names_itself() {
    assert_eq!(env!("CARGO_BIN_NAME"), NAME);
}

/// Its own info is logged where `RUST_LOG` doesn't say: the filter names
/// its crate as its logs do.
#[test]
fn its_own_info_is_logged() {
    let crate_name = module_path!().split("::").next().unwrap();
    assert!(
        LOG.split(',')
            .any(|filter| filter == format!("{crate_name}=info")),
        "{LOG}"
    );
}
