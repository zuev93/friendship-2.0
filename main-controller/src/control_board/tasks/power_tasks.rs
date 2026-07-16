use common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_futures::select::{select4, Either4};
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Ticker};
use static_cell::StaticCell;

use crate::{
    app::events::{MODE, POWER_READY},
    app::types::Mode,
    control_board::events::{
        EmergencyReason, PdContract, EMERGENCY_SHUTDOWN, PA_CURRENT_READING, PA_CURRENT_REQUEST,
        PA_FAST_MODE, PD_CONTRACT, POWER_TELEMETRY,
    },
    control_board::modules::power_control::PowerControl,
    runtime_stats::TaskId,
};
use common::error::BsodError;
use druzhba_macros::instrumented;

const TELEMETRY_PERIOD: Duration = Duration::from_millis(50);

pub fn create_tasks(spawner: SendSpawner, power_control: PowerControl) {
    static POWER_CONTROL: StaticCell<Mutex<PlatformMutex, PowerControl>> = StaticCell::new();
    let mutex = POWER_CONTROL.init(Mutex::new(power_control));

    spawner.spawn(power_control_task(mutex).unwrap());
    // Heavy task (7%)
    spawner.spawn(power_monitor_task(mutex).unwrap());
}

#[instrumented(TaskId::PowerControl)]
#[embassy_executor::task]
async fn power_control_task(mutex: &'static Mutex<PlatformMutex, PowerControl>) {
    let mut mode_rcv = MODE.receiver().unwrap();
    loop {
        let mode = mode_rcv.changed().await;
        if let Err(_e) = mutex.lock().await.set_mode(mode).await {
            common::log_error!(mod: "Power", "set_mode failed");
            if mode == Mode::Booting {
                common::log_bsod!(mod: "Power", BsodError::PowerInitFailed);
            }
        } else if mode == Mode::Booting {
            POWER_READY.signal(());
        }
    }
}

#[instrumented(TaskId::PowerMonitor)]
#[embassy_executor::task]
async fn power_monitor_task(mutex: &'static Mutex<PlatformMutex, PowerControl>) {
    let mut ticker = Ticker::every(TELEMETRY_PERIOD);
    let mut last_contract = PdContract::default();
    let mut pa_current_req_rcv = PA_CURRENT_REQUEST.receiver().unwrap();
    let mut pa_fast_mode_rcv = PA_FAST_MODE.receiver().unwrap();
    let mut pd_contract_rcv = PD_CONTRACT.receiver().unwrap();

    loop {
        match select4(
            ticker.next(),
            pa_current_req_rcv.changed(),
            pa_fast_mode_rcv.changed(),
            pd_contract_rcv.changed(),
        )
        .await
        {
            Either4::First(_) => {
                let mut pc = mutex.lock().await;
                match pc.read_power_telemetry().await {
                    Ok(telemetry) => {
                        pc.update_3v3_rail(telemetry.rail_3v3_voltage_mv).await;
                        if let Some(reason) = pc.check_limits(&telemetry, &last_contract) {
                            pc.emergency_shutdown();
                            EMERGENCY_SHUTDOWN.sender().send(reason);
                            match reason {
                                EmergencyReason::VbusOvercurrent => {
                                    common::log_error!(mod: "Power", "Emergency: VBUS overcurrent");
                                }
                                EmergencyReason::PaOvercurrent => {
                                    common::log_error!(mod: "Power", "Emergency: PA overcurrent outside TX");
                                }
                                EmergencyReason::Thermal => {
                                    common::log_error!(mod: "Power", "Emergency: thermal shutdown");
                                }
                                EmergencyReason::VswrCritical => {
                                    common::log_error!(mod: "Power", "Emergency: VSWR critical");
                                }
                                EmergencyReason::VbusUndervoltage => {
                                    common::log_error!(mod: "Power", "Emergency: VBUS undervoltage");
                                }
                            }
                        }
                        POWER_TELEMETRY.sender().send(telemetry);
                    }
                    Err(_e) => {
                        common::log_error!(mod: "Power", "telemetry read failed");
                    }
                }
            }
            Either4::Second(_) => {
                let mut pc = mutex.lock().await;
                match pc.read_pa_current_ma().await {
                    Ok(current) => PA_CURRENT_READING.sender().send(current),
                    Err(_e) => {
                        common::log_error!(mod: "Power", "PA current read failed");
                        PA_CURRENT_READING.sender().send(0);
                    }
                }
            }
            Either4::Third(fast) => {
                let mut pc = mutex.lock().await;
                let result = if fast {
                    pc.set_pa_fast_mode().await
                } else {
                    pc.set_pa_normal_mode().await
                };
                if let Err(_e) = result {
                    common::log_error!(mod: "Power", "PA mode set failed");
                }
            }
            Either4::Fourth(contract) => {
                last_contract = contract;
            }
        }
    }
}
