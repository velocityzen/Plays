use super::*;

#[test]
fn a_dispatch_source_says_the_worst_pressure_it_flags() {
    assert_eq!(of_dispatch(1), Pressure::Normal);
    assert_eq!(of_dispatch(2), Pressure::Warning);
    assert_eq!(of_dispatch(4), Pressure::Critical);
    assert_eq!(of_dispatch(2 | 4), Pressure::Critical);
    assert_eq!(of_dispatch(0), Pressure::Normal, "none flagged");
}

#[test]
fn psi_says_a_warning_where_some_tasks_stall_and_critical_where_all_do() {
    assert_eq!(of_stalls(true, false), Pressure::Warning);
    assert_eq!(of_stalls(true, true), Pressure::Critical);
    assert_eq!(of_stalls(false, true), Pressure::Critical);
    assert_eq!(of_stalls(false, false), Pressure::Normal, "calm again");
}
