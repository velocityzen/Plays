use super::*;

/// Where a device reaches this computer for a link-local address: through
/// its zone, as macOS's on its loopback, `fe80::1%lo0`, on no port in
/// particular.
#[test]
fn the_way_back_to_a_link_local_address() {
    let any_v6 = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0));
    let at = |text: &str| text.parse::<SocketAddr>().unwrap();
    let link_local = at("[fe80::1%1]:0");
    assert_eq!(
        local_address(link_local, any_v6).unwrap(),
        "fe80::1".parse::<IpAddr>().unwrap()
    );
    assert!(
        local_address(at("[fe80::1]:8009"), any_v6).is_err(),
        "no way there without its zone"
    );
}
