use super::*;

#[test]
fn timer_interval_is_clamped_to_safe_bounds() {
    assert_eq!(clamp_timer_interval_ms(0), MIN_TIMER_INTERVAL_MS);
    assert_eq!(clamp_timer_interval_ms(16), 16);
    assert_eq!(clamp_timer_interval_ms(u32::MAX), MAX_TIMER_INTERVAL_MS);
}

#[test]
fn sparse_timer_reschedules_on_missing_or_material_deadline_changes() {
    let base = Instant::now();
    let slack = SPARSE_RESCHEDULE_SLACK;

    assert!(should_reschedule_sparse(None, base));
    assert!(should_reschedule_sparse(
        Some(base),
        base + slack + Duration::from_millis(1)
    ));
    assert!(should_reschedule_sparse(
        Some(base + slack + Duration::from_millis(1)),
        base
    ));
    assert!(!should_reschedule_sparse(Some(base), base));
    assert!(!should_reschedule_sparse(Some(base), base + slack));
    assert!(!should_reschedule_sparse(Some(base + slack), base));
}
