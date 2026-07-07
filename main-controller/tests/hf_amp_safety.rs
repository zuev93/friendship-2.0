mod thermal_constraint {
    const THERMAL_DERATING_START_C: i16 = 50;
    const THERMAL_AD8367_ZERO_C: i16 = 70;
    const THERMAL_EMERGENCY_C: i16 = 80;

    fn compute_thermal_constraint(driver_c: i16, final_c: i16) -> i32 {
        let worst = driver_c.max(final_c);
        if worst >= THERMAL_EMERGENCY_C {
            -10000
        } else if worst >= THERMAL_AD8367_ZERO_C {
            let range = (THERMAL_EMERGENCY_C - THERMAL_AD8367_ZERO_C) as i32;
            let above = (worst - THERMAL_AD8367_ZERO_C) as i32;
            -(above * 10000 / range)
        } else if worst > THERMAL_DERATING_START_C {
            let range = (THERMAL_AD8367_ZERO_C - THERMAL_DERATING_START_C) as i32;
            let above = (worst - THERMAL_DERATING_START_C) as i32;
            (range - above) * 10000 / range
        } else {
            10000
        }
    }

    #[test]
    fn below_derating_start_returns_full_power() {
        assert_eq!(compute_thermal_constraint(30, 40), 10000);
    }

    #[test]
    fn at_derating_start_returns_full_power() {
        assert_eq!(compute_thermal_constraint(50, 50), 10000);
    }

    #[test]
    fn mid_derating_range_returns_proportional() {
        let constraint = compute_thermal_constraint(60, 60);
        assert!(constraint > 0 && constraint < 10000, "expected 0 < {} < 10000", constraint);
    }

    #[test]
    fn at_ad8367_zero_returns_zero() {
        assert_eq!(compute_thermal_constraint(70, 70), 0);
    }

    #[test]
    fn above_ad8367_zero_returns_negative() {
        assert!(compute_thermal_constraint(75, 75) < 0);
    }

    #[test]
    fn at_emergency_returns_full_negative() {
        assert_eq!(compute_thermal_constraint(80, 80), -10000);
    }

    #[test]
    fn above_emergency_returns_full_negative() {
        assert_eq!(compute_thermal_constraint(90, 95), -10000);
    }

    #[test]
    fn uses_worst_of_driver_and_final() {
        let c1 = compute_thermal_constraint(75, 50);
        let c2 = compute_thermal_constraint(50, 75);
        assert_eq!(c1, c2);
    }

    #[test]
    fn derating_25_percent() {
        let constraint = compute_thermal_constraint(55, 55);
        assert_eq!(constraint, 7500);
    }

    #[test]
    fn above_zero_midpoint() {
        let constraint = compute_thermal_constraint(75, 75);
        assert_eq!(constraint, -5000);
    }
}

mod thermal_emergency {
    const THERMAL_EMERGENCY_C: i16 = 80;

    fn is_thermal_emergency(driver_c: i16, final_c: i16) -> bool {
        driver_c >= THERMAL_EMERGENCY_C || final_c >= THERMAL_EMERGENCY_C
    }

    #[test]
    fn normal_temps_not_emergency() {
        assert!(!is_thermal_emergency(60, 55));
    }

    #[test]
    fn at_emergency_threshold_is_emergency() {
        assert!(is_thermal_emergency(80, 60));
    }

    #[test]
    fn final_at_emergency_is_emergency() {
        assert!(is_thermal_emergency(60, 80));
    }

    #[test]
    fn both_at_emergency_is_emergency() {
        assert!(is_thermal_emergency(80, 85));
    }

    #[test]
    fn below_threshold_not_emergency() {
        assert!(!is_thermal_emergency(79, 79));
    }
}

mod power_budget {
    fn power_budget(vbus_current_ma: i32, contract_current_ma: u32) -> i32 {
        let max_current = contract_current_ma as i32;
        if max_current <= 0 {
            return -10000;
        }
        let current = vbus_current_ma.max(0) as i32;
        let headroom = max_current - current;
        (headroom * 10000 / max_current).clamp(-10000, 10000)
    }

    #[test]
    fn within_budget_positive_headroom() {
        assert_eq!(power_budget(1000, 5000), 8000);
    }

    #[test]
    fn at_budget_limit_returns_zero() {
        assert_eq!(power_budget(5000, 5000), 0);
    }

    #[test]
    fn over_budget_returns_negative() {
        assert!(power_budget(6000, 5000) < 0);
    }

    #[test]
    fn zero_contract_current_returns_full_negative() {
        assert_eq!(power_budget(1000, 0), -10000);
    }

    #[test]
    fn zero_draw_returns_full_budget() {
        assert_eq!(power_budget(0, 5000), 10000);
    }

    #[test]
    fn clamped_to_negative_10000() {
        assert_eq!(power_budget(50000, 5000), -10000);
    }
}

mod vswr_foldback {
    const SWR_FOLDBACK_START: f32 = 2.0;
    const SWR_FOLDBACK_FULL: f32 = 3.0;
    const SWR_SHUTDOWN: f32 = 4.0;

    fn swr_foldback(vswr: f32) -> i32 {
        if vswr >= SWR_SHUTDOWN {
            return 0;
        }
        if vswr <= SWR_FOLDBACK_START {
            return 10000;
        }
        if vswr >= SWR_FOLDBACK_FULL {
            return 1000;
        }
        let range = SWR_FOLDBACK_FULL - SWR_FOLDBACK_START;
        let fraction = (vswr - SWR_FOLDBACK_START) / range;
        let scale = 10000.0 - fraction * 9000.0;
        scale as i32
    }

    #[test]
    fn swr_1_to_1_full_power() {
        assert_eq!(swr_foldback(1.0), 10000);
    }

    #[test]
    fn swr_at_foldback_start_full_power() {
        assert_eq!(swr_foldback(2.0), 10000);
    }

    #[test]
    fn swr_mid_foldback_reduced() {
        let scale = swr_foldback(2.5);
        assert!(scale > 1000 && scale < 10000);
    }

    #[test]
    fn swr_at_foldback_full_10_percent() {
        assert_eq!(swr_foldback(3.0), 1000);
    }

    #[test]
    fn swr_at_shutdown_zero() {
        assert_eq!(swr_foldback(4.0), 0);
    }

    #[test]
    fn swr_above_shutdown_zero() {
        assert_eq!(swr_foldback(5.0), 0);
    }

    #[test]
    fn swr_monotonically_decreasing() {
        let mut prev = swr_foldback(1.0);
        for vswr_x10 in 11..50 {
            let vswr = vswr_x10 as f32 / 10.0;
            let current = swr_foldback(vswr);
            assert!(current <= prev, "SWR {} should produce <= scale than previous", vswr);
            prev = current;
        }
    }
}

mod idq_scale {
    fn idq_scale(budget_cp: i32, thermal_cp: i32, alc_cp: i32) -> u16 {
        let constraint = budget_cp.min(thermal_cp).min(alc_cp);
        if constraint >= 0 {
            10000
        } else {
            (10000 + constraint).max(0) as u16
        }
    }

    #[test]
    fn all_full_returns_max() {
        assert_eq!(idq_scale(10000, 10000, 10000), 10000);
    }

    #[test]
    fn budget_half_returns_half() {
        assert_eq!(idq_scale(-5000, 10000, 10000), 5000);
    }

    #[test]
    fn thermal_half_returns_half() {
        assert_eq!(idq_scale(10000, -5000, 10000), 5000);
    }

    #[test]
    fn alc_half_returns_half() {
        assert_eq!(idq_scale(10000, 10000, -5000), 5000);
    }

    #[test]
    fn most_constraining_wins() {
        assert_eq!(idq_scale(-2000, -5000, -8000), 2000);
    }

    #[test]
    fn full_negative_returns_zero() {
        assert_eq!(idq_scale(-10000, -10000, -10000), 0);
    }

    #[test]
    fn over_negative_clamped_to_zero() {
        assert_eq!(idq_scale(-15000, 10000, 10000), 0);
    }

    #[test]
    fn zero_constraint_returns_max() {
        assert_eq!(idq_scale(0, 0, 0), 10000);
    }
}

mod safety_check {
    const VSWR_SHUTDOWN: f32 = 4.0;
    const VBUS_UNDERVOLTAGE_MV: u32 = 4500;
    const PA_OVERCURRENT_TX_MA: i32 = 4000;

    #[derive(Debug, PartialEq)]
    enum SafetyError {
        VswrCritical,
        VbusUndervoltage,
        PaOvercurrent,
    }

    fn check_safety(
        vbus_voltage_mv: u32,
        pa_current_ma: i32,
        vswr: f32,
    ) -> Result<(), SafetyError> {
        if vswr >= VSWR_SHUTDOWN {
            return Err(SafetyError::VswrCritical);
        }
        if vbus_voltage_mv > 0 && vbus_voltage_mv < VBUS_UNDERVOLTAGE_MV {
            return Err(SafetyError::VbusUndervoltage);
        }
        if pa_current_ma > PA_OVERCURRENT_TX_MA {
            return Err(SafetyError::PaOvercurrent);
        }
        Ok(())
    }

    #[test]
    fn normal_conditions_pass() {
        assert!(check_safety(12000, 2000, 1.2).is_ok());
    }

    #[test]
    fn vswr_at_threshold_trips() {
        assert_eq!(check_safety(12000, 2000, 4.0), Err(SafetyError::VswrCritical));
    }

    #[test]
    fn vswr_below_threshold_passes() {
        assert!(check_safety(12000, 2000, 3.9).is_ok());
    }

    #[test]
    fn vbus_undervoltage_trips() {
        assert_eq!(check_safety(4400, 2000, 1.2), Err(SafetyError::VbusUndervoltage));
    }

    #[test]
    fn vbus_at_threshold_passes() {
        assert!(check_safety(4500, 2000, 1.2).is_ok());
    }

    #[test]
    fn vbus_zero_ignored() {
        assert!(check_safety(0, 2000, 1.2).is_ok());
    }

    #[test]
    fn pa_overcurrent_trips() {
        assert_eq!(check_safety(12000, 4001, 1.2), Err(SafetyError::PaOvercurrent));
    }

    #[test]
    fn pa_at_threshold_passes() {
        assert!(check_safety(12000, 4000, 1.2).is_ok());
    }

    #[test]
    fn vswr_priority_over_others() {
        assert_eq!(check_safety(4000, 5000, 5.0), Err(SafetyError::VswrCritical));
    }

    #[test]
    fn vbus_priority_over_pa() {
        assert_eq!(check_safety(4000, 5000, 1.0), Err(SafetyError::VbusUndervoltage));
    }

    #[test]
    fn no_issues_all_green() {
        assert!(check_safety(48000, 3500, 1.5).is_ok());
    }
}

mod calibration_triggers {
    const CALIBRATION_STALE_MS: u64 = 60_000;
    const CALIBRATION_TEMP_DRIFT_C: i16 = 15;

    fn needs_calibration(valid: bool, calibrated_at_ms_ago: Option<u64>) -> bool {
        if !valid {
            return true;
        }
        match calibrated_at_ms_ago {
            None => true,
            Some(ms) => ms > CALIBRATION_STALE_MS,
        }
    }

    fn temp_drift_invalidates(calibration_temp: i16, current_temp: i16) -> bool {
        (current_temp - calibration_temp).abs() > CALIBRATION_TEMP_DRIFT_C
    }

    #[test]
    fn invalid_always_needs_cal() {
        assert!(needs_calibration(false, None));
        assert!(needs_calibration(false, Some(0)));
        assert!(needs_calibration(false, Some(100)));
    }

    #[test]
    fn valid_no_timestamp_needs_cal() {
        assert!(needs_calibration(true, None));
    }

    #[test]
    fn valid_fresh_timestamp_no_cal() {
        assert!(!needs_calibration(true, Some(0)));
        assert!(!needs_calibration(true, Some(30_000)));
        assert!(!needs_calibration(true, Some(59_999)));
    }

    #[test]
    fn valid_stale_timestamp_needs_cal() {
        assert!(needs_calibration(true, Some(60_001)));
        assert!(needs_calibration(true, Some(120_000)));
    }

    #[test]
    fn temp_drift_within_tolerance_stays_valid() {
        assert!(!temp_drift_invalidates(25, 25));
        assert!(!temp_drift_invalidates(25, 35));
        assert!(!temp_drift_invalidates(25, 40));
        assert!(!temp_drift_invalidates(25, 10));
    }

    #[test]
    fn temp_drift_exceeds_tolerance_invalidates() {
        assert!(temp_drift_invalidates(25, 41));
        assert!(temp_drift_invalidates(25, 9));
        assert!(temp_drift_invalidates(40, 60));
    }

    #[test]
    fn temp_drift_exactly_at_boundary_stays_valid() {
        assert!(!temp_drift_invalidates(25, 40));
        assert!(!temp_drift_invalidates(40, 25));
    }
}

mod idq_verification {
    fn idq_within_range(total_idq_ma: i32) -> bool {
        total_idq_ma >= 50 && total_idq_ma <= 500
    }

    #[test]
    fn below_range_fails() {
        assert!(!idq_within_range(0));
        assert!(!idq_within_range(49));
    }

    #[test]
    fn at_lower_bound_passes() {
        assert!(idq_within_range(50));
    }

    #[test]
    fn mid_range_passes() {
        assert!(idq_within_range(250));
    }

    #[test]
    fn at_upper_bound_passes() {
        assert!(idq_within_range(500));
    }

    #[test]
    fn above_range_fails() {
        assert!(!idq_within_range(501));
        assert!(!idq_within_range(1000));
    }
}
