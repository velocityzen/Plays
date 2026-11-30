use std::net::ToSocketAddrs;

use super::*;

/// This computer's link-local address on its loopback, which macOS gives
/// it: `fe80::1%lo0`.
fn link_local() -> SocketAddr {
    ("fe80::1%lo0", 0)
        .to_socket_addrs()
        .unwrap()
        .next()
        .unwrap()
}

#[test]
fn the_way_to_a_link_local_address_is_in_its_zone() {
    let mut there = link_local();
    there.set_port(1900);
    assert_eq!(local_address_towards(there).unwrap(), link_local());
}
