use super::*;

/// A device at a link-local address, as macOS's on its loopback,
/// `fe80::1%lo0`, is listened for in its zone, its URLs having it
/// without, which is this computer's own.
#[test]
fn a_link_local_device_is_listened_for_in_its_zone() {
    let mut server = crate::tests::serving((Ipv6Addr::UNSPECIFIED, 0).into(), 1.0);
    let device = "[fe80::1%1]:0".parse::<SocketAddr>().unwrap();
    let cast = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::default()),
            device,
        )
        .unwrap();
    let listening = server.listening();
    let [SocketAddr::V6(at)] = listening[..] else {
        panic!("{listening:?}");
    };
    assert_eq!((at.ip().to_string(), at.scope_id()), ("fe80::1".into(), 1));
    let url = cast.url();
    assert!(
        url.starts_with(&format!("http://[fe80::1]:{}/", at.port())),
        "{url}"
    );
    assert!(TcpStream::connect(at).is_ok());
    server.remove(&cast);
}
