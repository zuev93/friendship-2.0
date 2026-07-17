use crate::control_board::modules::ucpd_policy::TransceiverPolicyManager;
use crate::control_board::modules::ucpd_sink::UcpdSinkDriver;
use crate::control_board::modules::ucpd_timer::EmbassySinkTimer;
use crate::hardware::Irqs;
use embassy_executor::SendSpawner;
use embassy_stm32::peripherals::{GPDMA1_CH6, GPDMA1_CH7, PB13, PB14, UCPD1};
use embassy_stm32::ucpd::{CcPhy, CcPull, CcSel, CcVState, Ucpd as StmUcpd};
use embassy_stm32::Peri;
use embassy_time::{with_timeout, Duration, Timer};
use usbpd::sink::policy_engine::Sink;

#[derive(Debug, defmt::Format)]
pub enum UcpdError {}

pub struct Ucpd {
    peri: Peri<'static, UCPD1>,
    cc1: Peri<'static, PB13>,
    cc2: Peri<'static, PB14>,
    rx_dma: Peri<'static, GPDMA1_CH6>,
    tx_dma: Peri<'static, GPDMA1_CH7>,
}

pub static UCPD_READY: embassy_sync::signal::Signal<common::PlatformMutex, ()> =
    embassy_sync::signal::Signal::new();

impl Ucpd {
    pub fn new(
        peri: Peri<'static, UCPD1>,
        cc1: Peri<'static, PB13>,
        cc2: Peri<'static, PB14>,
        rx_dma: Peri<'static, GPDMA1_CH6>,
        tx_dma: Peri<'static, GPDMA1_CH7>,
    ) -> Self {
        Self {
            peri,
            cc1,
            cc2,
            rx_dma,
            tx_dma,
        }
    }

    pub fn signal_ready() {
        UCPD_READY.signal(());
    }

    pub fn reset_ready() {
        UCPD_READY.reset();
    }

    pub async fn wait_ready() {
        UCPD_READY.wait().await;
    }
}

impl common::module::Module for Ucpd {
    type Error = UcpdError;
    type Change = ();

    fn update(
        &mut self,
        _change: Self::Change,
    ) -> impl core::future::Future<Output = Result<(), Self::Error>> + Send {
        async { Ok(()) }
    }
}

#[cfg(target_os = "none")]
impl common::module::Spawnable for Ucpd {
    fn spawn_tasks(self, spawner: SendSpawner) {
        Self::signal_ready();
        spawner.spawn(
            ucpd_worker(self.peri, self.cc1, self.cc2, self.rx_dma, self.tx_dma).unwrap(),
        );
    }
}

#[cfg(target_os = "none")]
#[embassy_executor::task]
async fn ucpd_worker(
    ucpd_peri: Peri<'static, UCPD1>,
    cc1: Peri<'static, PB13>,
    cc2: Peri<'static, PB14>,
    rx_dma: Peri<'static, GPDMA1_CH6>,
    tx_dma: Peri<'static, GPDMA1_CH7>,
) {
    let mut ucpd = StmUcpd::new(ucpd_peri, Irqs, cc1, cc2, Default::default());
    let mut cc_phy = ucpd.cc_phy();
    cc_phy.set_pull(CcPull::Sink);

    let mut cc_sel: Option<CcSel>;

    loop {
        cc_sel = check_attached(&mut cc_phy).await;
        if cc_sel.is_some() {
            break;
        }
        Timer::after_millis(50).await;
    }

    if let Some(cc_sel) = cc_sel {
        let (_cc_phy, pd_phy) = ucpd.split_pd_phy(rx_dma, tx_dma, Irqs, cc_sel);

        let driver = UcpdSinkDriver::new(pd_phy);
        let policy = TransceiverPolicyManager::new();
        let mut sink: Sink<UcpdSinkDriver<'_>, EmbassySinkTimer, _> = Sink::new(driver, policy);

        let _ = sink.run().await;
    }
}

#[cfg(target_os = "none")]
async fn check_attached(cc_phy: &mut CcPhy<'_, UCPD1>) -> Option<CcSel> {
    let (mut cc1, mut cc2) = cc_phy.vstate();

    if is_attached(cc1) {
        return Some(CcSel::Cc1);
    }
    if is_attached(cc2) {
        return Some(CcSel::Cc2);
    }

    if with_timeout(Duration::from_millis(100), cc_phy.wait_for_vstate_change())
        .await
        .is_ok()
    {
        (cc1, cc2) = cc_phy.vstate();
        if is_attached(cc1) {
            return Some(CcSel::Cc1);
        }
        if is_attached(cc2) {
            return Some(CcSel::Cc2);
        }
    }

    None
}

#[cfg(target_os = "none")]
fn is_attached(vstate: CcVState) -> bool {
    matches!(vstate, CcVState::Low | CcVState::High | CcVState::Highest)
}
