mod ina228_scale {
    use common::drivers::ina228::Ina228;
    use druzhba_main_controller::MockI2C;

    #[test]
    fn pa_shunt_cal_fits_register() {
        let (shunt_cal, lsb_na) = Ina228::<MockI2C>::calibration(10, 5000);
        assert_eq!(lsb_na, 9536);
        assert_eq!(shunt_cal, 1249);
    }

    #[test]
    fn negative_register_is_not_ten_amps() {
        let counts = Ina228::<MockI2C>::current_counts(0x00FF_FFF0);
        assert_eq!(counts, -1);
        let ma = Ina228::<MockI2C>::current_ma_from_raw(0x00FF_FFF0, 9536);
        assert!(ma > -5 && ma <= 0, "ma={ma}");
    }
}

mod power_drive {
    use druzhba_main_controller::app::rf_power_manager::RfPowerManager;
    use druzhba_main_controller::app::types::TxDrive;

    #[test]
    fn short_steps_if_then_urc_then_bias_until_watts() {
        let start = RfPowerManager::idle_drive();
        let raised = RfPowerManager::step_drive(start, 50.0, 0.0, true, false, 10_000, true);
        assert_eq!(raised.if_cp, 1_000);
        assert!(!raised.urc_on);
        assert_eq!(raised.driver_mv, RfPowerManager::AFT05_MIN_MV);

        let mut drive = raised;
        while drive.if_cp < 10_000 {
            drive = RfPowerManager::step_drive(drive, 50.0, 0.0, true, false, 10_000, true);
            assert!(!drive.urc_on);
        }

        let urc = RfPowerManager::step_drive(drive, 50.0, 0.0, true, false, 10_000, true);
        assert!(urc.urc_on);
        assert_eq!(urc.driver_mv, RfPowerManager::AFT05_MIN_MV);

        let bias = RfPowerManager::step_drive(urc, 50.0, 0.0, true, false, 10_000, true);
        assert_eq!(bias.driver_mv, RfPowerManager::AFT05_MIN_MV + RfPowerManager::BIAS_STEP_MV);
        assert!(bias.final_mv <= RfPowerManager::BIAS_MAX_MV);
    }

    #[test]
    fn knob_percent_is_not_copied_into_if() {
        let start = RfPowerManager::idle_drive();
        let stepped = RfPowerManager::step_drive(start, 25.0, 0.0, true, false, 10_000, true);
        assert_eq!(stepped.if_cp, 1_000);
        assert_ne!(stepped.if_cp, 5_000);
    }

    #[test]
    fn measured_watts_hold_the_drive() {
        let held = TxDrive {
            if_cp: 2_000,
            urc_on: false,
            driver_mv: RfPowerManager::AFT05_MIN_MV,
            final_mv: RfPowerManager::BLP5_MIN_MV,
        };
        let next = RfPowerManager::step_drive(held, 25.0, 25.0, true, false, 10_000, true);
        assert_eq!(next, held);
    }

    #[test]
    fn missing_coupler_drops_the_organs() {
        let hot = TxDrive {
            if_cp: 10_000,
            urc_on: true,
            driver_mv: 2000,
            final_mv: 1800,
        };
        let dropped = RfPowerManager::step_drive(hot, 50.0, 0.0, false, false, 10_000, true);
        assert_eq!(dropped.if_cp, 0);
        assert!(!dropped.urc_on);
        assert_eq!(dropped.driver_mv, RfPowerManager::AFT05_MIN_MV);
    }

    #[test]
    fn thermal_budget_is_full_at_eight_tenths_and_zero_at_nine() {
        assert_eq!(RfPowerManager::thermal_cp(64), 10_000);
        assert_eq!(RfPowerManager::thermal_cp(72), 0);
        let mid = RfPowerManager::thermal_cp(68);
        assert!(mid > 0 && mid < 10_000, "mid={mid}");
    }

    #[test]
    fn rail_sag_or_full_vbus_limits_power() {
        assert!(!RfPowerManager::power_limited(1000, 4500, 13_800));
        assert!(RfPowerManager::power_limited(4100, 4500, 13_800));
        assert!(RfPowerManager::power_limited(1000, 4500, 2_450));
        assert!(!RfPowerManager::power_limited(1000, 4500, 0));
    }

    #[test]
    fn weak_supply_does_not_enable_the_amp() {
        assert!(!RfPowerManager::supply_for_amp(4_500, 1_000, 0));
        assert!(!RfPowerManager::supply_for_amp(12_000, 5_000, 0));
        assert!(RfPowerManager::supply_for_amp(15_000, 4_000, 0));
        assert!(RfPowerManager::supply_for_amp(25_000, 20_000, 0));
        assert!(RfPowerManager::supply_for_amp(15_000, 12_000, 8_000));
    }

    #[test]
    fn without_amp_only_if_and_urc_move() {
        let mut drive = RfPowerManager::idle_drive();
        while drive.if_cp < 10_000 {
            drive = RfPowerManager::step_drive(drive, 50.0, 0.0, true, false, 10_000, false);
            assert_eq!(drive.driver_mv, RfPowerManager::AFT05_MIN_MV);
            assert!(!drive.urc_on);
        }
        let urc = RfPowerManager::step_drive(drive, 50.0, 0.0, true, false, 10_000, false);
        assert!(urc.urc_on);
        assert_eq!(urc.driver_mv, RfPowerManager::AFT05_MIN_MV);
        let held = RfPowerManager::step_drive(urc, 50.0, 0.0, true, false, 10_000, false);
        assert_eq!(held.driver_mv, RfPowerManager::AFT05_MIN_MV);
        assert_eq!(held.if_cp, 10_000);
    }

    #[test]
    fn knob_percent_is_a_watt_target() {
        assert_eq!(RfPowerManager::setpoint_w(0), 0.0);
        assert_eq!(RfPowerManager::setpoint_w(1_000), 5.0);
        assert_eq!(RfPowerManager::setpoint_w(5_000), 25.0);
        assert_eq!(RfPowerManager::setpoint_w(10_000), 50.0);
    }
}
