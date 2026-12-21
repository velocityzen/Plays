use super::*;

#[test]
fn percentiles_go_by_nearest_rank() {
    let values = [7.0, 1.0, 10.0, 3.0, 5.0, 2.0, 9.0, 4.0, 8.0, 6.0];
    assert_eq!(percentile(&values, 50.0), Some(5.0));
    assert_eq!(percentile(&values, 90.0), Some(9.0));
    assert_eq!(percentile(&values, 91.0), Some(10.0));
    assert_eq!(percentile(&values, 100.0), Some(10.0));
    assert_eq!(percentile(&values, 0.0), Some(1.0));
}

#[test]
fn percentiles_of_one_value_are_it() {
    assert_eq!(percentile(&[4.0], 90.0), Some(4.0));
}

#[test]
fn a_median_is_the_middle_or_the_mean_of_the_middle_two() {
    assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
}

#[test]
fn none_have_neither() {
    assert_eq!(percentile(&[], 50.0), None);
    assert_eq!(median(&[]), None);
}
