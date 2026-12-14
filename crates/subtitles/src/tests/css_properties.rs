use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn hex_digits_read_back_as_written(tc: TestCase) {
    let rgb = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    let alpha = tc.draw(gs::integers::<u8>());
    let upper = tc.draw(gs::booleans());
    let case = |digits: String| if upper { digits.to_uppercase() } else { digits };
    assert_eq!(hex(&case(format!("{rgb:06x}"))), Some((rgb, 0xFF)));
    assert_eq!(
        hex(&case(format!("{rgb:06x}{alpha:02x}"))),
        Some((rgb, alpha))
    );
    // Each of three or four digits twice.
    let [r, g, b, a] = [
        rgb >> 20,
        (rgb >> 12) & 0xF,
        (rgb >> 4) & 0xF,
        u32::from(alpha >> 4),
    ];
    let doubled = ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11);
    assert_eq!(
        hex(&case(format!("{r:x}{g:x}{b:x}"))),
        Some((doubled, 0xFF))
    );
    assert_eq!(
        hex(&case(format!("{r:x}{g:x}{b:x}{a:x}"))),
        Some((doubled, (a * 0x11) as u8))
    );
}

#[hegel::test]
fn hex_colours_are_three_four_six_or_eight_hex_digits_alone(tc: TestCase) {
    let digits = tc.draw(gs::text().max_size(10));
    let read = hex(&digits);
    let well_formed = matches!(digits.len(), 3 | 4 | 6 | 8)
        && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    assert_eq!(read.is_some(), well_formed, "{digits:?}");
}

#[hegel::test]
fn a_family_is_its_first_name_quoted_or_not_but_a_generic_one(tc: TestCase) {
    let generic = ["serif", "monospace", "sansSerif"];
    let quote = tc.draw(gs::sampled_from(vec!["", "\"", "'"]));
    // A quoted name may hold commas.
    let name = if quote.is_empty() {
        r"[A-Za-z][A-Za-z0-9 \-]{0,12}[A-Za-z0-9]"
    } else {
        r"[A-Za-z,][A-Za-z0-9 ,\-]{0,12}[A-Za-z0-9,]"
    };
    let name = tc.draw(gs::from_regex(name).fullmatch(true));
    let rest = tc.draw(gs::from_regex(r"(, ?[A-Za-z\x22' ]{0,10}){0,3}").fullmatch(true));
    let spaces = tc.draw(gs::from_regex(r" {0,2}").fullmatch(true));
    let value = format!("{spaces}{quote}{name}{quote}{spaces}{rest}");
    let named = if quote.is_empty() && generic.contains(&name.as_str()) {
        None
    } else {
        Some(name.as_str())
    };
    assert_eq!(family(&value, &generic), Some(named), "{value}");
    let generic_first = format!("{}{rest}", tc.draw(gs::sampled_from(generic.to_vec())));
    assert_eq!(family(&generic_first, &generic), Some(None));
}

#[hegel::test]
fn a_function_called_in_any_case_gives_what_its_parentheses_hold(tc: TestCase) {
    let name = tc.draw(gs::from_regex(r"[a-z]{1,6}").fullmatch(true));
    let args = tc.draw(gs::text().max_size(20));
    let called: String = name
        .chars()
        .map(|c| {
            if tc.draw(gs::booleans()) {
                c.to_ascii_uppercase()
            } else {
                c
            }
        })
        .collect();
    let value = format!("{called}({args})");
    assert_eq!(arguments(&value, &name), Some(args.as_str()));
    // Not another's, nor one not closed.
    assert_eq!(arguments(&value, &format!("{name}x")), None);
    if !args.ends_with(')') {
        assert_eq!(arguments(&value[..value.len() - 1], &name), None);
    }
}

#[hegel::test]
fn colours_are_named_in_any_case(tc: TestCase) {
    let (name, rgb) = tc.draw(gs::sampled_from(NAMES.to_vec()));
    let cased: String = name
        .chars()
        .map(|c| {
            if tc.draw(gs::booleans()) {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    assert_eq!(named(&cased), Some(rgb));
    assert_eq!(named(&format!("{name}x")), None);
}
