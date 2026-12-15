use super::*;

/// An Apple TV 3 set to Onscreen Code took this answer, with the code 6268
/// it showed.
#[test]
fn answers_a_challenge_as_an_apple_tv_3_took_it() {
    let challenge =
        Challenge::parse(r#"Digest realm="airplay", nonce="MTc5NzM1NzY3OSCBwbGGaQDM0+3kYJoqJvHF""#)
            .unwrap();
    assert_eq!(
        challenge,
        Challenge {
            realm: "airplay".into(),
            nonce: "MTc5NzM1NzY3OSCBwbGGaQDM0+3kYJoqJvHF".into(),
        }
    );
    assert_eq!(
        challenge.answer("SETUP", "rtsp://192.168.1.25/12345", "6268"),
        "Digest username=\"AirPlay\", realm=\"airplay\", \
         nonce=\"MTc5NzM1NzY3OSCBwbGGaQDM0+3kYJoqJvHF\", uri=\"rtsp://192.168.1.25/12345\", \
         response=\"beacb47b426892e7deb6c46f6f83349a\""
    );
}

#[test]
fn another_code_method_or_uri_answers_otherwise() {
    let answer = |method: &str, uri: &str, code: &str| {
        response(
            method,
            uri,
            "airplay",
            "MTc5NzM1NzY3OSCBwbGGaQDM0+3kYJoqJvHF",
            code,
        )
    };
    let took = answer("SETUP", "rtsp://192.168.1.25/12345", "6268");
    assert_eq!(took, "beacb47b426892e7deb6c46f6f83349a");
    assert_ne!(answer("SETUP", "rtsp://192.168.1.25/12345", "8259"), took);
    assert_ne!(answer("RECORD", "rtsp://192.168.1.25/12345", "6268"), took);
    assert_ne!(answer("SETUP", "rtsp://192.168.1.25/1", "6268"), took);
}

#[test]
fn reads_a_challenge_whatever_the_order_case_spaces_and_quotes() {
    for header in [
        r#"Digest nonce="abc,def", realm="airplay""#,
        r#"digest   realm=airplay,nonce="abc,def""#,
        r#"Digest realm = "airplay" , opaque="x", algorithm=MD5, nonce = "abc,def""#,
    ] {
        assert_eq!(
            Challenge::parse(header),
            Some(Challenge {
                realm: "airplay".into(),
                nonce: "abc,def".into(),
            }),
            "{header}"
        );
    }
    assert_eq!(
        Challenge::parse(r#"Digest nonce="n""#).map(|challenge| challenge.realm),
        Some(String::new()),
        "no realm, an empty one"
    );
}

#[test]
fn refuses_what_isnt_a_digest_challenge_with_a_nonce() {
    for header in [
        "",
        "Digest",
        r#"Basic realm="airplay""#,
        r#"Digest realm="airplay""#,
        r#"Digest realm="airplay", nonce="unclosed"#,
        r#"Digest realm"#,
    ] {
        assert_eq!(Challenge::parse(header), None, "{header}");
    }
}
