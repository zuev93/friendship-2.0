use druzhba_main_controller::app::types::PaTemperatures;
use druzhba_main_controller::peripherals::modules::hf_amp::HfAmp;

mod thermal_constraint {
    use super::*;

    #[test]
    fn below_derating_start_returns_full_power() {
        assert_eq!(HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 30, final_c: 40 }
        ), 10000);
    }

    #[test]
    fn at_derating_start_returns_full_power() {
        assert_eq!(HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 50, final_c: 50 }
        ), 10000);
    }

    #[test]
    fn mid_derating_range_returns_proportional() {
        let constraint = HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 60, final_c: 60 }
        );
        assert!(constraint > 0 && constraint < 10000, "expected 0 < {} < 10000", constraint);
    }

    #[test]
    fn at_ad8367_zero_returns_zero() {
        assert_eq!(HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 70, final_c: 70 }
        ), 0);
    }

    #[test]
    fn above_ad8367_zero_returns_negative() {
        assert!(HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 75, final_c: 75 }
        ) < 0);
    }

    #[test]
    fn at_emergency_returns_full_negative() {
        assert_eq!(HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 80, final_c: 80 }
        ), -10000);
    }

    #[test]
    fn above_emergency_returns_full_negative() {
        assert_eq!(HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 90, final_c: 95 }
        ), -10000);
    }

    #[test]
    fn uses_worst_of_driver_and_final() {
        let c1 = HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 75, final_c: 50 }
        );
        let c2 = HfAmp::compute_thermal_constraint(
            &PaTemperatures { driver_c: 50, final_c: 75 }
        );
        assert_eq!(c1, c2);
    }
}

mod thermal_emergency {
    use super::*;

    #[test]
    fn below_emergency_is_not_emergency() {
        assert!(!HfAmp::is_thermal_emergency(
            &PaTemperatures { driver_c: 70, final_c: 70 }
        ));
    }

    #[test]
    fn at_emergency_is_emergency() {
        assert!(HfAmp::is_thermal_emergency(
            &PaTemperatures { driver_c: 80, final_c: 80 }
        ));
    }

    #[test]
    fn above_emergency_is_emergency() {
        assert!(HfAmp::is_thermal_emergency(
            &PaTemperatures { driver_c: 90, final_c: 90 }
        ));
    }

    #[test]
    fn driver_emergency_triggers() {
        assert!(HfAmp::is_thermal_emergency(
            &PaTemperatures { driver_c: 85, final_c: 50 }
        ));
    }

    #[test]
    fn final_emergency_triggers() {
        assert!(HfAmp::is_thermal_emergency(
            &PaTemperatures { driver_c: 50, final_c: 85 }
        ));
    }
}
