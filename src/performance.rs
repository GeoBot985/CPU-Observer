pub fn total_capacity_percent(
    process_cpu_seconds: f64,
    wall_seconds: f64,
    logical_processors: usize,
) -> Option<f64> {
    if !process_cpu_seconds.is_finite()
        || !wall_seconds.is_finite()
        || process_cpu_seconds < 0.0
        || wall_seconds <= 0.0
        || logical_processors == 0
    {
        return None;
    }
    Some(100.0 * process_cpu_seconds / (wall_seconds * logical_processors as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_cpu_share_is_normalized_to_machine_capacity() {
        assert_eq!(total_capacity_percent(2.0, 10.0, 4), Some(5.0));
        assert_eq!(total_capacity_percent(0.0, 10.0, 1), Some(0.0));
        assert_eq!(total_capacity_percent(1.0, 0.0, 4), None);
    }
}
