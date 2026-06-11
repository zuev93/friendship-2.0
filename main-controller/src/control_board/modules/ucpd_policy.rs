use core::future::Future;

use crate::control_board::events::{PdContract, PD_CONTRACT};
use usbpd::_250milliwatts_mod::_250milliwatts;
use usbpd::_50millivolts_mod::_50millivolts;
use usbpd::protocol_layer::message::data::epr_mode::DataEnterFailed;
use usbpd::protocol_layer::message::data::request::{
    CurrentRequest, EprRequestDataObject, PowerSource, VoltageRequest,
};
use usbpd::protocol_layer::message::data::sink_capabilities::{
    FixedSupply as SinkFixedSupply, SinkCapabilities, SinkPowerDataObject,
};
use usbpd::protocol_layer::message::data::source_capabilities::{
    self, PowerDataObject, SourceCapabilities,
};
use usbpd::sink::device_policy_manager::{self, Event};
use usbpd::units::{ElectricPotential, Power};

const EPR_OPERATIONAL_PDP_250MW: u32 = 800;
const MAX_VOLTAGE_50MV: u32 = 960;

pub struct TransceiverPolicyManager {
    epr_entry_requested: bool,
    last_source_capabilities: Option<SourceCapabilities>,
}

impl TransceiverPolicyManager {
    pub fn new() -> Self {
        Self {
            epr_entry_requested: false,
            last_source_capabilities: None,
        }
    }
}

impl device_policy_manager::DevicePolicyManager for TransceiverPolicyManager {
    async fn request(&mut self, source_capabilities: &SourceCapabilities) -> PowerSource {
        self.last_source_capabilities = Some(source_capabilities.clone());

        if source_capabilities.pdos().len() > 7 {
            for (pos, pdo) in source_capabilities.epr_pdos() {
                if let PowerDataObject::FixedSupply(fs) = pdo {
                    let current_ma = fs.raw_max_current() as u32 * 10;

                    let op_current_raw = (current_ma / 10) & 0x3FF;
                    let max_current_raw = op_current_raw;
                    let raw_rdo = ((pos as u32) << 28)
                        | (1 << 25)
                        | (1 << 24)
                        | (1 << 22)
                        | (op_current_raw << 10)
                        | max_current_raw;

                    let epr_request = EprRequestDataObject {
                        rdo: raw_rdo,
                        pdo: *pdo,
                    };
                    return PowerSource::EprRequest(epr_request);
                }
            }
        }

        if let Ok(avs) = PowerSource::new_epr_avs(
            CurrentRequest::Highest,
            ElectricPotential::new::<_50millivolts>(MAX_VOLTAGE_50MV),
            source_capabilities,
        ) {
            return avs;
        }

        let ps = PowerSource::new_fixed(
            CurrentRequest::Highest,
            VoltageRequest::Highest,
            source_capabilities,
        )
        .unwrap_or_else(|_| {
            PowerSource::new_fixed(
                CurrentRequest::Highest,
                VoltageRequest::Safe5V,
                source_capabilities,
            )
            .unwrap()
        });

        if let PowerSource::FixedVariableSupply(fvs) = ps {
            let mut raw_rdo = fvs.0;
            raw_rdo |= 1 << 22;
            let modified_fvs =
                usbpd::protocol_layer::message::data::request::FixedVariableSupply(raw_rdo);
            return PowerSource::FixedVariableSupply(modified_fvs);
        }

        ps
    }

    fn inform(
        &mut self,
        _source_capabilities: &source_capabilities::SourceCapabilities,
    ) -> impl Future<Output = ()> {
        self.last_source_capabilities = Some(_source_capabilities.clone());
        async {}
    }

    async fn transition_power(&mut self, accepted: &PowerSource) {
        let contract = match accepted {
            PowerSource::FixedVariableSupply(fvs) => {
                let obj_pos = fvs.object_position() as usize;
                let current_ma = fvs.raw_operating_current() as u32 * 10;

                let voltage_mv = if let Some(ref caps) = self.last_source_capabilities {
                    let pdos = caps.pdos();
                    if obj_pos > 0 && obj_pos <= pdos.len() {
                        match &pdos[obj_pos - 1] {
                            PowerDataObject::FixedSupply(fs) => fs.raw_voltage() as u32 * 50,
                            PowerDataObject::VariableSupply(vs) => vs.raw_max_voltage() as u32 * 50,
                            _ => 0,
                        }
                    } else {
                        0
                    }
                } else {
                    0
                };

                PdContract {
                    voltage_mv,
                    current_ma,
                    power_mw: (voltage_mv * current_ma) / 1000,
                }
            }
            PowerSource::EprRequest(epr) => {
                let _obj_pos = epr.object_position() as usize;
                let current_ma = ((epr.rdo >> 10) & 0x3FF) as u32 * 10;

                let voltage_mv = match &epr.pdo {
                    PowerDataObject::FixedSupply(fs) => fs.raw_voltage() as u32 * 50,
                    _ => 0,
                };

                PdContract {
                    voltage_mv,
                    current_ma,
                    power_mw: (voltage_mv * current_ma) / 1000,
                }
            }
            _ => PdContract::default(),
        };

        PD_CONTRACT.sender().send(contract);
    }

    async fn hard_reset(&mut self) {
        defmt::error!("[UCPD] Hard reset");
        self.epr_entry_requested = false;
        PD_CONTRACT.sender().send(PdContract::default());
    }

    async fn get_event(&mut self, source_capabilities: &SourceCapabilities) -> Event {
        if !self.epr_entry_requested && source_capabilities.epr_mode_capable() {
            self.epr_entry_requested = true;
            return Event::EnterEprMode(Power::new::<_250milliwatts>(EPR_OPERATIONAL_PDP_250MW));
        }

        core::future::pending().await
    }

    fn sink_capabilities(&self) -> SinkCapabilities {
        let mut pdos = heapless::Vec::new();

        let pdo_5v = SinkPowerDataObject::FixedSupply(
            SinkFixedSupply::new(100, 100)
                .with_higher_capability(false)
                .with_usb_communications_capable(true),
        );
        pdos.push(pdo_5v).unwrap();

        let pdo_20v = SinkPowerDataObject::FixedSupply(
            SinkFixedSupply::new(400, 500)
                .with_higher_capability(true)
                .with_usb_communications_capable(true),
        );
        pdos.push(pdo_20v).unwrap();

        SinkCapabilities::new(pdos)
    }

    async fn epr_mode_entry_failed(&mut self, _reason: DataEnterFailed) {
        defmt::error!("[UCPD] EPR mode entry failed");
        self.epr_entry_requested = false;
    }
}
