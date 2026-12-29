use super::*;

#[test]
fn bit_rates_have_the_unit_that_fits() {
    for (rate, shown) in [
        (0, "0 b/s"),
        (999, "999 b/s"),
        (1000, "1 kb/s"),
        (190_400, "190 kb/s"),
        (999_499, "999 kb/s"),
        (1_000_000, "1 Mb/s"),
        (12_340_000, "12.3 Mb/s"),
    ] {
        assert_eq!(bit_rate(rate), shown, "{rate}");
    }
}

#[test]
fn decimals_end_with_a_digit_that_counts() {
    for (value, places, shown) in [
        (25.0, 3, "25"),
        (100.0, 0, "100"),
        (10.0, 1, "10"),
        (23.976_023, 3, "23.976"),
        (44.1, 3, "44.1"),
        (0.04, 1, "0"),
    ] {
        assert_eq!(decimals(value, places), shown, "{value} to {places}");
    }
}
