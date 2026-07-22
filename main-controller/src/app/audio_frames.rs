use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use common::PlatformMutex;
use embassy_sync::zerocopy_channel::{Channel, Receiver, Sender};
use static_cell::StaticCell;

use crate::consts::{ADC_BUFFER_SIZE, AUDIO_BUFFER_SIZE};

pub type AdcFrame = [u32; ADC_BUFFER_SIZE];
pub type PcmFrame = [u16; AUDIO_BUFFER_SIZE];

const DEPTH: usize = 2;

type ZcChannel<T> = Channel<'static, PlatformMutex, T>;
type ZcSender<T> = Sender<'static, PlatformMutex, T>;
type ZcReceiver<T> = Receiver<'static, PlatformMutex, T>;

static ADC_RX_BUF: StaticCell<[AdcFrame; DEPTH]> = StaticCell::new();
static ADC_RX_CH: StaticCell<ZcChannel<AdcFrame>> = StaticCell::new();
static ADC_RX_SEND: AtomicPtr<ZcSender<AdcFrame>> = AtomicPtr::new(core::ptr::null_mut());
static ADC_RX_RECV: AtomicPtr<ZcReceiver<AdcFrame>> = AtomicPtr::new(core::ptr::null_mut());
static ADC_RX_SEND_CELL: StaticCell<ZcSender<AdcFrame>> = StaticCell::new();
static ADC_RX_RECV_CELL: StaticCell<ZcReceiver<AdcFrame>> = StaticCell::new();

static ADC_TX_BUF: StaticCell<[AdcFrame; DEPTH]> = StaticCell::new();
static ADC_TX_CH: StaticCell<ZcChannel<AdcFrame>> = StaticCell::new();
static ADC_TX_SEND: AtomicPtr<ZcSender<AdcFrame>> = AtomicPtr::new(core::ptr::null_mut());
static ADC_TX_RECV: AtomicPtr<ZcReceiver<AdcFrame>> = AtomicPtr::new(core::ptr::null_mut());
static ADC_TX_SEND_CELL: StaticCell<ZcSender<AdcFrame>> = StaticCell::new();
static ADC_TX_RECV_CELL: StaticCell<ZcReceiver<AdcFrame>> = StaticCell::new();

static MIC_BUF: StaticCell<[PcmFrame; DEPTH]> = StaticCell::new();
static MIC_CH: StaticCell<ZcChannel<PcmFrame>> = StaticCell::new();
static MIC_SEND: AtomicPtr<ZcSender<PcmFrame>> = AtomicPtr::new(core::ptr::null_mut());
static MIC_RECV: AtomicPtr<ZcReceiver<PcmFrame>> = AtomicPtr::new(core::ptr::null_mut());
static MIC_SEND_CELL: StaticCell<ZcSender<PcmFrame>> = StaticCell::new();
static MIC_RECV_CELL: StaticCell<ZcReceiver<PcmFrame>> = StaticCell::new();

static USB_TX_BUF: StaticCell<[PcmFrame; DEPTH]> = StaticCell::new();
static USB_TX_CH: StaticCell<ZcChannel<PcmFrame>> = StaticCell::new();
static USB_TX_SEND: AtomicPtr<ZcSender<PcmFrame>> = AtomicPtr::new(core::ptr::null_mut());
static USB_TX_RECV: AtomicPtr<ZcReceiver<PcmFrame>> = AtomicPtr::new(core::ptr::null_mut());
static USB_TX_SEND_CELL: StaticCell<ZcSender<PcmFrame>> = StaticCell::new();
static USB_TX_RECV_CELL: StaticCell<ZcReceiver<PcmFrame>> = StaticCell::new();

static READY: AtomicBool = AtomicBool::new(false);

pub struct AudioFrames;

impl AudioFrames {
    pub fn init() {
        if READY.swap(true, Ordering::AcqRel) {
            return;
        }

        Self::init_pipe(
            &ADC_RX_BUF,
            &ADC_RX_CH,
            &ADC_RX_SEND_CELL,
            &ADC_RX_RECV_CELL,
            &ADC_RX_SEND,
            &ADC_RX_RECV,
            [[0u32; ADC_BUFFER_SIZE]; DEPTH],
        );
        Self::init_pipe(
            &ADC_TX_BUF,
            &ADC_TX_CH,
            &ADC_TX_SEND_CELL,
            &ADC_TX_RECV_CELL,
            &ADC_TX_SEND,
            &ADC_TX_RECV,
            [[0u32; ADC_BUFFER_SIZE]; DEPTH],
        );
        Self::init_pipe(
            &MIC_BUF,
            &MIC_CH,
            &MIC_SEND_CELL,
            &MIC_RECV_CELL,
            &MIC_SEND,
            &MIC_RECV,
            [[32768u16; AUDIO_BUFFER_SIZE]; DEPTH],
        );
        Self::init_pipe(
            &USB_TX_BUF,
            &USB_TX_CH,
            &USB_TX_SEND_CELL,
            &USB_TX_RECV_CELL,
            &USB_TX_SEND,
            &USB_TX_RECV,
            [[32768u16; AUDIO_BUFFER_SIZE]; DEPTH],
        );
    }

    fn init_pipe<T: Copy>(
        buf_cell: &'static StaticCell<[T; DEPTH]>,
        ch_cell: &'static StaticCell<ZcChannel<T>>,
        send_cell: &'static StaticCell<ZcSender<T>>,
        recv_cell: &'static StaticCell<ZcReceiver<T>>,
        send_ptr: &'static AtomicPtr<ZcSender<T>>,
        recv_ptr: &'static AtomicPtr<ZcReceiver<T>>,
        initial: [T; DEPTH],
    ) {
        let buf = buf_cell.init(initial);
        let ch = ch_cell.init(Channel::new(buf));
        let (send, recv) = ch.split();
        let send = send_cell.init(send);
        let recv = recv_cell.init(recv);
        send_ptr.store(send as *mut ZcSender<T>, Ordering::Release);
        recv_ptr.store(recv as *mut ZcReceiver<T>, Ordering::Release);
    }

    fn sender<T>(ptr: &AtomicPtr<ZcSender<T>>) -> &'static mut ZcSender<T> {
        let p = ptr.load(Ordering::Acquire);
        if p.is_null() {
            panic!("AudioFrames not init");
        }
        unsafe { &mut *p }
    }

    fn receiver<T>(ptr: &AtomicPtr<ZcReceiver<T>>) -> &'static mut ZcReceiver<T> {
        let p = ptr.load(Ordering::Acquire);
        if p.is_null() {
            panic!("AudioFrames not init");
        }
        unsafe { &mut *p }
    }

    pub fn adc_rx_sender() -> &'static mut ZcSender<AdcFrame> {
        Self::sender(&ADC_RX_SEND)
    }

    pub fn adc_rx_receiver() -> &'static mut ZcReceiver<AdcFrame> {
        Self::receiver(&ADC_RX_RECV)
    }

    pub fn adc_tx_sender() -> &'static mut ZcSender<AdcFrame> {
        Self::sender(&ADC_TX_SEND)
    }

    pub fn adc_tx_receiver() -> &'static mut ZcReceiver<AdcFrame> {
        Self::receiver(&ADC_TX_RECV)
    }

    pub fn mic_sender() -> &'static mut ZcSender<PcmFrame> {
        Self::sender(&MIC_SEND)
    }

    pub fn mic_receiver() -> &'static mut ZcReceiver<PcmFrame> {
        Self::receiver(&MIC_RECV)
    }

    pub fn usb_tx_sender() -> &'static mut ZcSender<PcmFrame> {
        Self::sender(&USB_TX_SEND)
    }

    pub fn usb_tx_receiver() -> &'static mut ZcReceiver<PcmFrame> {
        Self::receiver(&USB_TX_RECV)
    }
}
