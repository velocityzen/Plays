use super::*;

#[test]
fn a_samsung_tv() {
    let tv = Device::from_description(
        include_str!("../../fixtures/samsung.xml"),
        "http://192.0.2.10:9197/dmr",
    )
    .unwrap();
    assert_eq!(tv.id, "uuid:00000000-0000-1000-8000-0000000000a1");
    assert_eq!(tv.name, "[TV] Samsung Q70 Series (55)");
    assert_eq!(tv.manufacturer, "Samsung Electronics");
    assert_eq!(tv.model, "QE55Q70RAT");
    assert_eq!(
        tv.av_transport,
        Service {
            kind: "urn:schemas-upnp-org:service:AVTransport:1".into(),
            control: "http://192.0.2.10:9197/upnp/control/AVTransport1".into(),
            events: Some("http://192.0.2.10:9197/upnp/event/AVTransport1".into()),
        }
    );
    assert_eq!(
        tv.rendering_control.unwrap().control,
        "http://192.0.2.10:9197/upnp/control/RenderingControl1"
    );
    assert!(tv.connection_manager.is_some());
    assert_eq!(tv.icons.len(), 4);
    let icon = tv
        .icons
        .iter()
        .find(|icon| icon.mime == "image/png" && icon.width == 120);
    assert_eq!(icon.unwrap().url, "http://192.0.2.10:9197/dmr/icon_LRG.png");
}

#[test]
fn a_description_is_kept_to_the_device_it_came_from() {
    let samsung = include_str!("../../fixtures/samsung.xml");
    let location = "http://192.0.2.10:9197/dmr";
    let control = "<controlURL>/upnp/control/AVTransport1</controlURL>";
    for elsewhere in [
        "<controlURL>http://127.0.0.1:8080/x</controlURL>",
        "<controlURL>//198.51.100.1/x</controlURL>",
        "<controlURL>/x&#13;&#10;X-Evil: 1</controlURL>",
    ] {
        let tv = Device::from_description(&samsung.replace(control, elsewhere), location);
        assert!(tv.is_err(), "{elsewhere} taken: {tv:?}");
    }
    let based = samsung.replace(
        "<device>",
        "<URLBase>http://127.0.0.1:8080/</URLBase><device>",
    );
    assert!(Device::from_description(&based, location).is_err());
    let odd = samsung.replace(
        "urn:schemas-upnp-org:service:AVTransport:1<",
        "urn:schemas-upnp-org:service:AVTransport:1&quot; x=&quot;<",
    );
    assert!(Device::from_description(&odd, location).is_err());
    // Another port on the same host is the device's own.
    let port = samsung.replace(control, "<controlURL>http://192.0.2.10:7676/x</controlURL>");
    let tv = Device::from_description(&port, location).unwrap();
    assert_eq!(tv.av_transport.control, "http://192.0.2.10:7676/x");
    // An icon elsewhere is left out.
    let icon = samsung.replace(
        "<url>/dmr/icon_SML.jpg</url>",
        "<url>http://198.51.100.1/icon.jpg</url>",
    );
    let tv = Device::from_description(&icon, location).unwrap();
    assert_eq!(tv.icons.len(), 3);
}

#[test]
fn an_lg_tv_with_paths_beside_its_description() {
    let tv = Device::from_description(
        include_str!("../../fixtures/lg.xml"),
        "http://192.0.2.11:1754/",
    )
    .unwrap();
    assert_eq!(tv.name, "[LG] webOS TV OLED55C1");
    assert_eq!(
        tv.av_transport.control,
        "http://192.0.2.11:1754/AVTransport/00000000-0000-1000-8000-0000000000b2/control.xml"
    );
    assert_eq!(
        tv.connection_manager
            .as_ref()
            .unwrap()
            .events
            .as_deref()
            .unwrap(),
        "http://192.0.2.11:1754/ConnectionManager/00000000-0000-1000-8000-0000000000b2/event.xml"
    );
    assert_eq!(tv.icon().unwrap().url, "http://192.0.2.11:1754/LG_TV.png");
}

#[test]
fn a_sonos_speaker_renders_inside_its_player() {
    let speaker = Device::from_description(
        include_str!("../../fixtures/sonos.xml"),
        "http://192.0.2.30:1400/xml/device_description.xml",
    )
    .unwrap();
    assert_eq!(speaker.id, "uuid:RINCON_000000000000001400_MR");
    assert!(speaker.name.starts_with("Kitchen"));
    assert_eq!(
        speaker.av_transport.control,
        "http://192.0.2.30:1400/MediaRenderer/AVTransport/Control"
    );
    assert_eq!(
        speaker.connection_manager.as_ref().unwrap().control,
        "http://192.0.2.30:1400/MediaRenderer/ConnectionManager/Control",
        "the renderer's own, not the media server's"
    );
    assert_eq!(
        speaker.icon().unwrap().url,
        "http://192.0.2.30:1400/img/icon-S18.png",
        "the player's icons"
    );
}

#[test]
fn a_devialet_speaker_with_services_of_version_two() {
    let speaker = Device::from_description(
        include_str!("../../fixtures/devialet.xml"),
        "http://192.0.2.40:42673/00000000-0000-1000-8000-0000000000c3.xml",
    )
    .unwrap();
    assert_eq!(speaker.id, "uuid:00000000-0000-1000-8000-0000000000c3");
    assert_eq!(speaker.name, "Phantom Right");
    assert_eq!(speaker.manufacturer, "Devialet");
    assert_eq!(speaker.model, "Phantom 108 dB");
    assert_eq!(
        speaker.av_transport,
        Service {
            kind: "urn:schemas-upnp-org:service:AVTransport:2".into(),
            control: "http://192.0.2.40:42673/Control/DvltRygelRendererPlugin/RygelAVTransport"
                .into(),
            events: Some(
                "http://192.0.2.40:42673/Event/DvltRygelRendererPlugin/RygelAVTransport".into()
            ),
        }
    );
    assert_eq!(
        speaker.rendering_control.as_ref().unwrap().kind,
        "urn:schemas-upnp-org:service:RenderingControl:2"
    );
    assert!(speaker.connection_manager.is_some());
    assert_eq!(speaker.icons.len(), 4);
}

#[test]
fn url_base_wins_over_the_location() {
    let description = "<root><URLBase>http://192.0.2.12:52323/</URLBase><device>\
             <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>\
             <friendlyName>Old TV</friendlyName><UDN>uuid:old</UDN><serviceList><service>\
             <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>\
             <controlURL>upnp/control/AVTransport</controlURL><eventSubURL></eventSubURL>\
             </service></serviceList></device></root>";
    let tv = Device::from_description(description, "http://192.0.2.12:8080/dd.xml").unwrap();
    assert_eq!(
        tv.av_transport.control,
        "http://192.0.2.12:52323/upnp/control/AVTransport"
    );
    assert_eq!(tv.av_transport.events, None, "an empty eventSubURL is none");
    assert_eq!(tv.rendering_control, None);
    assert_eq!(tv.address(), Some(([192, 0, 2, 12], 52323).into()));
}

#[test]
fn an_address_is_where_its_transport_is_and_never_looked_up() {
    let at = |location: &str, control: &str| {
        let description = format!(
            "<root><device>\
                 <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>\
                 <friendlyName>TV</friendlyName><UDN>uuid:tv</UDN><serviceList><service>\
                 <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>\
                 <controlURL>{control}</controlURL></service></serviceList></device></root>"
        );
        Device::from_description(&description, location)
            .unwrap()
            .address()
    };
    let location = "http://192.0.2.13/dd.xml";
    assert_eq!(at(location, "/control"), Some(([192, 0, 2, 13], 80).into()));
    assert_eq!(
        at(
            "http://[2001:db8::1]/dd.xml",
            "http://[2001:db8::1]:8080/control"
        ),
        Some("[2001:db8::1]:8080".parse().unwrap())
    );
    assert_eq!(
        at("http://[fe80::1c:2%7]:9197/dd.xml", "/control"),
        Some("[fe80::1c:2%7]:9197".parse().unwrap()),
        "in its zone"
    );
    assert_eq!(
        at("http://tv.local/dd.xml", "http://tv.local:8080/control"),
        None
    );
}

/// A link-local renderer's URLs are reached in the zone its description
/// was, whether they give none or one of the renderer's own.
#[test]
fn a_link_local_renderers_urls_are_in_the_zone_it_was_reached_in() {
    let description = "<root><device>\
             <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>\
             <friendlyName>TV</friendlyName><UDN>uuid:tv</UDN><serviceList><service>\
             <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>\
             <controlURL>/control</controlURL>\
             <eventSubURL>http://[fe80::1c:2%eth0]:9197/events</eventSubURL></service>\
             <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType>\
             <controlURL>http://[fe80::1c:2]:9197/volume</controlURL></service>\
             <service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType>\
             <controlURL>http://[fe80::1c:3]:9197/elsewhere</controlURL></service>\
             </serviceList></device></root>";
    let tv = Device::from_description(description, "http://[fe80::1c:2%7]:9197/dd.xml").unwrap();
    assert_eq!(
        tv.av_transport.control,
        "http://[fe80::1c:2%7]:9197/control"
    );
    assert_eq!(
        tv.av_transport.events.as_deref(),
        Some("http://[fe80::1c:2%7]:9197/events")
    );
    assert_eq!(
        tv.rendering_control.unwrap().control,
        "http://[fe80::1c:2%7]:9197/volume"
    );
    assert_eq!(tv.connection_manager, None, "another device's");
}

#[test]
fn what_isnt_a_renderer() {
    let server = "<root><device>\
             <deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType><serviceList>\
             <service><serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>\
             <controlURL>/cd</controlURL></service></serviceList></device></root>";
    assert!(Device::from_description(server, "http://192.0.2.1/").is_err());
    assert!(Device::from_description("<root/>", "http://192.0.2.1/").is_err());
    assert!(Device::from_description("not xml", "http://192.0.2.1/").is_err());
}

#[test]
fn a_name_is_read_without_control_characters() {
    let description = include_str!("../../fixtures/samsung.xml").replace(
        "[TV] Samsung Q70 Series (55)",
        "\u{202e}[TV]\tSamsung\u{1}\n",
    );
    let tv = Device::from_description(&description, "http://192.0.2.10:9197/dmr").unwrap();
    assert_eq!(tv.name, "[TV]Samsung");
}

/// The Samsung TV, its icons as big as `sizes` says, in order.
fn icons_of(sizes: [(&str, &str); 4]) -> Device {
    let mut description = include_str!("../../fixtures/samsung.xml").to_owned();
    let said = ["48", "120", "48", "120"];
    let mut from = 0;
    for (said, (width, height)) in said.into_iter().zip(sizes) {
        let at = from + description[from..].find("<width>").unwrap();
        let old = format!("<width>{said}</width>\n    <height>{said}</height>");
        assert!(description[at..].starts_with(&old));
        let new = format!("<width>{width}</width>\n    <height>{height}</height>");
        description.replace_range(at..at + old.len(), &new);
        from = at + new.len();
    }
    Device::from_description(&description, "http://192.0.2.10:9197/dmr").unwrap()
}

/// The biggest icon is the one of most pixels, however many a device
/// says it has, past what four bytes hold or as many as they hold each
/// way; one a size too big to read is left out, and with none there's
/// none.
#[test]
fn the_biggest_icon_is_found_however_big_icons_are_said_to_be() {
    let tv = icons_of([("48", "48"), ("65536", "65536"), ("120", "120"), ("1", "1")]);
    assert_eq!(
        tv.icon().unwrap().url,
        "http://192.0.2.10:9197/dmr/icon_LRG.jpg"
    );

    let most = u32::MAX.to_string();
    let tv = icons_of([
        ("48", "48"),
        (&most, &most),
        ("70000", "70000"),
        ("120", "120"),
    ]);
    assert_eq!(
        tv.icon().unwrap().url,
        "http://192.0.2.10:9197/dmr/icon_LRG.jpg"
    );

    let tv = icons_of([("48", "48"), ("120", "120"), ("300", "1"), ("1", "300")]);
    let url = &tv.icon().unwrap().url;
    assert_eq!(
        url, "http://192.0.2.10:9197/dmr/icon_LRG.jpg",
        "of most pixels"
    );

    let tv = icons_of([
        ("48", "48"),
        ("120", "120"),
        ("4294967296", "1"),
        ("60", "60"),
    ]);
    assert_eq!(tv.icons.len(), 3, "too big to read");
    assert_eq!(
        tv.icon().unwrap().url,
        "http://192.0.2.10:9197/dmr/icon_LRG.jpg"
    );

    let tv = icons_of([("48", "48"), ("120", "121"), ("121", "120"), ("12", "12")]);
    let biggest = tv.icon().unwrap();
    assert_eq!(
        biggest.width * biggest.height,
        120 * 121,
        "one of the biggest"
    );

    let tv = icons_of([("x", "48"), ("120", "-1"), ("", "48"), ("1.5", "2")]);
    assert!(tv.icon().is_none(), "none read");
}
