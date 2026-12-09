use std::net::SocketAddrV6;

use super::*;

/// Where a device reaches this computer for a link-local address: through
/// its zone, as macOS's on its loopback, `fe80::1%lo0`, kept to be
/// listened at, on no port in particular.
#[test]
fn the_way_back_to_a_link_local_address() {
    let any_v6 = here(Ipv6Addr::UNSPECIFIED);
    let at = |text: &str| text.parse::<SocketAddr>().unwrap();
    let link_local = at("[fe80::1%1]:0");
    assert_eq!(
        local_address(link_local, any_v6).unwrap(),
        SocketAddr::V6(SocketAddrV6::new("fe80::1".parse().unwrap(), 0, 0, 1))
    );
    assert!(
        local_address(at("[fe80::1]:8009"), any_v6).is_err(),
        "no way there without its zone"
    );
}
