use crate::control_board::events::{PdContract, PD_CONTRACT};
use crate::control_board::modules::ucpd_policy::{self, TransceiverPolicyManager};
use crate::control_board::modules::ucpd_sink::UcpdSinkDriver;
use crate::control_board::modules::ucpd_timer::EmbassySinkTimer;
use crate::hardware::Irqs;
use embassy_stm32::peripherals::{GPDMA1_CH6, GPDMA1_CH7, PB13, PB14, UCPD1};
use embassy_stm32::ucpd::{CcPhy, CcPull, CcSel, CcVState, Ucpd};
use embassy_stm32::Peri;
use embassy_time::{Duration, Timer};
use usbpd::sink::policy_engine::Sink;

pub struct UcpdHardware {
    ucpd_peri: Peri<'static, UCPD1>,
    cc1: Peri<'static, PB13>,
    cc2: Peri<'static, PB14>,
    rx_dma: Peri<'static, GPDMA1_CH6>,
    tx_dma: Peri<'static, GPDMA1_CH7>,
}

impl UcpdHardware {
    pub fn new(
        ucpd_peri: Peri<'static, UCPD1>,
        cc1: Peri<'static, PB13>,
        cc2: Peri<'static, PB14>,
        rx_dma: Peri<'static, GPDMA1_CH6>,
        tx_dma: Peri<'static, GPDMA1_CH7>,
    ) -> Self {
        Self {
            ucpd_peri,
            cc1,
            cc2,
            rx_dma,
            tx_dma,
        }
    }

    pub async fn negotiate_power(&mut self) -> PdContract {
        let ucpd_peri = self.ucpd_peri.reborrow();
        let cc1 = self.cc1.reborrow();
        let cc2 = self.cc2.reborrow();
        let rx_dma = self.rx_dma.reborrow();
        let tx_dma = self.tx_dma.reborrow();

        let mut ucpd = Ucpd::new(ucpd_peri, Irqs, cc1, cc2, Default::default());

        let mut cc_phy = ucpd.cc_phy();
        cc_phy.set_pull(CcPull::Disabled);
        let cc_sel = Self::check_attached(&mut cc_phy).await;

        if let Some(cc_sel) = cc_sel {
            let (mut _cc_phy, pd_phy) = ucpd.split_pd_phy(rx_dma, tx_dma, Irqs, cc_sel);

            let driver = UcpdSinkDriver::new(pd_phy);
            let policy = TransceiverPolicyManager::new();
            let mut sink: Sink<UcpdSinkDriver<'_>, EmbassySinkTimer, _> = Sink::new(driver, policy);

            return match sink.run().await {
                Ok(()) => ucpd_policy::get_last_contract(),
                Err(_) => PdContract::default(),
            };
        }
        return PdContract::default();
    }

    async fn check_attached(cc_phy: &mut CcPhy<'_, UCPD1>) -> Option<CcSel> {
        let (cc1, cc2) = cc_phy.vstate();

        defmt::debug!("CC1 {} CC2 {}", cc1, cc2);

        if is_attached(cc1) {
            return Some(CcSel::Cc1);
        }
        if is_attached(cc2) {
            return Some(CcSel::Cc2);
        }

        None
    }
}

fn is_attached(vstate: CcVState) -> bool {
    matches!(vstate, CcVState::Low | CcVState::High | CcVState::Highest)
}
