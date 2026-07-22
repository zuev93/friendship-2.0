use core::sync::atomic::{AtomicU32, Ordering};

#[cfg(not(target_os = "none"))]
pub const CPU_MHZ: u32 = 250;

#[cfg(target_os = "none")]
use core::cell::RefCell;
#[cfg(target_os = "none")]
use cortex_m::interrupt::Mutex as CsMutex;
#[cfg(target_os = "none")]
pub const CPU_MHZ: u32 = 250;

#[repr(usize)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskId {
    Alc,
    Buttons,
    Encoder,
    SweepScheduler,
    ToneModule,
    CwKeyer,
    Scan,
    IdleCounter,
    Audio,
    MixerModule,
    DspModule,
    VoxControls,

    ModeArbiter,
    ToneArbiter,
    TransmitModeArbiter,
    FilterArbiter,
    FrequencyArbiter,
    IfGainModeArbiter,
    RfGainModeArbiter,
    ClarifierModeArbiter,
    NbArbiter,
    NrArbiter,
    AnfArbiter,
    DspFilterArbiter,
    CwPeakArbiter,
    AudioAgcArbiter,
    DspBandwidthArbiter,
    DspShiftArbiter,
    CwPeakWidthArbiter,
    CwPitchArbiter,
    TxEqArbiter,
    RxEqArbiter,
    CompressionArbiter,
    VoxArbiter,
    ScanArbiter,
    CwKeyerArbiter,
    VolumeArbiter,
    MicrophoneArbiter,
    RfPowerArbiter,
    IfGainArbiter,
    ClarifierValueArbiter,
    SquelchArbiter,
    NbLevelArbiter,
    NrLevelArbiter,

    Mixer,
    CrystalFilter,
    NbActivity,
    IfAmplifier,
    RssiRead,

    AudioPanelSaiRx,
    AudioPanelSaiTx,
    AudioPanel,

    Bpf,
    Lpf,
    LpfData,
    HfAmp,
    HfAmpThermal,

    PowerControl,
    PowerMonitor,
    AudioI2sSpeakers,
    ControlBoardAudio,
    UcpdTask,
    StatusLed,
    Fan,
    Ptt,

    UsbDevice,
    CatTask,
    CliTask,
    SpeakerTask,
    MicTask,

    SpiReceiver,
    RadioState,
    WaterfallSender,
    MenuSender,
    FrontPanelAudioMic,
    FrontPanelAudioHeadphones,
    FrontPanelAudio,
    CursorTask,
    PowerMenuSender,

    RitModeLed,
    RfGainModeLed,
    TransmitModeLed,
    TransmitLed,
    ToneLed,
    ModeLed,
    AgcModeLed,

    StatsTask,
    LogTask,
    Watchdog,

    COUNT,
}

impl TaskId {
    pub const fn name(self) -> &'static str {
        match self {
            TaskId::Alc => "Alc",
            TaskId::Buttons => "Buttons",
            TaskId::Encoder => "Encoder",
            TaskId::SweepScheduler => "SweepSched",
            TaskId::ToneModule => "Tone",
            TaskId::CwKeyer => "CwKeyer",
            TaskId::Scan => "Scan",
            TaskId::IdleCounter => "Idle",
            TaskId::Audio => "Audio",
            TaskId::MixerModule => "MixerMod",
            TaskId::DspModule => "Dsp",
            TaskId::VoxControls => "VoxCtrl",
            TaskId::ModeArbiter => "ModeArb",
            TaskId::ToneArbiter => "ToneArb",
            TaskId::TransmitModeArbiter => "TxModeArb",
            TaskId::FilterArbiter => "FiltArb",
            TaskId::FrequencyArbiter => "FreqArb",
            TaskId::IfGainModeArbiter => "IfGainModeArb",
            TaskId::RfGainModeArbiter => "RfGainModeArb",
            TaskId::ClarifierModeArbiter => "ClarModeArb",
            TaskId::NbArbiter => "NbArb",
            TaskId::NrArbiter => "NrArb",
            TaskId::AnfArbiter => "AnfArb",
            TaskId::DspFilterArbiter => "DspFiltArb",
            TaskId::CwPeakArbiter => "CwPeakArb",
            TaskId::AudioAgcArbiter => "AgcArb",
            TaskId::DspBandwidthArbiter => "DspBwArb",
            TaskId::DspShiftArbiter => "DspShiftArb",
            TaskId::CwPeakWidthArbiter => "CwPeakWArb",
            TaskId::CwPitchArbiter => "CwPitchArb",
            TaskId::TxEqArbiter => "TxEqArb",
            TaskId::RxEqArbiter => "RxEqArb",
            TaskId::CompressionArbiter => "CompArb",
            TaskId::VoxArbiter => "VoxArb",
            TaskId::ScanArbiter => "ScanArb",
            TaskId::CwKeyerArbiter => "CwKeyArb",
            TaskId::VolumeArbiter => "VolArb",
            TaskId::MicrophoneArbiter => "MicArb",
            TaskId::RfPowerArbiter => "RfPwrArb",
            TaskId::IfGainArbiter => "IfGainArb",
            TaskId::ClarifierValueArbiter => "ClarValArb",
            TaskId::SquelchArbiter => "SqlArb",
            TaskId::NbLevelArbiter => "NbLvlArb",
            TaskId::NrLevelArbiter => "NrLvlArb",
            TaskId::Mixer => "Mixer",
            TaskId::CrystalFilter => "XtalFilt",
            TaskId::NbActivity => "NbAct",
            TaskId::IfAmplifier => "IfAmp",
            TaskId::RssiRead => "Rssi",
            TaskId::AudioPanelSaiRx => "ApSaiRx",
            TaskId::AudioPanelSaiTx => "ApSaiTx",
            TaskId::AudioPanel => "ApCtrl",
            TaskId::Bpf => "Bpf",
            TaskId::Lpf => "Lpf",
            TaskId::LpfData => "LpfData",
            TaskId::HfAmp => "HfAmp",
            TaskId::HfAmpThermal => "HfAmpTh",
            TaskId::PowerControl => "PwrCtrl",
            TaskId::PowerMonitor => "PwrMon",
            TaskId::AudioI2sSpeakers => "SpkI2s",
            TaskId::ControlBoardAudio => "CbAudio",
            TaskId::UcpdTask => "Ucpd",
            TaskId::StatusLed => "StatLed",
            TaskId::Fan => "Fan",
            TaskId::Ptt => "Ptt",
            TaskId::UsbDevice => "Usb",
            TaskId::CatTask => "Cat",
            TaskId::CliTask => "Cli",
            TaskId::SpeakerTask => "SpkUsb",
            TaskId::MicTask => "MicUsb",
            TaskId::SpiReceiver => "SpiRx",
            TaskId::RadioState => "RadioSt",
            TaskId::WaterfallSender => "WfSend",
            TaskId::MenuSender => "MenuSend",
            TaskId::FrontPanelAudioMic => "FpMic",
            TaskId::FrontPanelAudioHeadphones => "FpHp",
            TaskId::FrontPanelAudio => "FpAudio",
            TaskId::CursorTask => "Cursor",
            TaskId::PowerMenuSender => "PwrMenu",
            TaskId::RitModeLed => "RitLed",
            TaskId::RfGainModeLed => "RfGainLed",
            TaskId::TransmitModeLed => "TxModeLed",
            TaskId::TransmitLed => "TxLed",
            TaskId::ToneLed => "ToneLed",
            TaskId::ModeLed => "ModeLed",
            TaskId::AgcModeLed => "AgcLed",
            TaskId::StatsTask => "Stats",
            TaskId::LogTask => "Log",
            TaskId::Watchdog => "Wdg",
            TaskId::COUNT => "?",
        }
    }

    pub const fn from_usize(i: usize) -> Option<Self> {
        if i >= TaskId::COUNT as usize {
            return None;
        }
        Some(unsafe { core::mem::transmute(i) })
    }
}

#[derive(Clone, Copy)]
pub struct TaskStats {
    pub last_us: u32,
    pub max_us: u32,
    pub avg_us: u32,
    pub call_count: u32,
    pub period_cycles: u32,
}

impl TaskStats {
    pub const fn new() -> Self {
        Self {
            last_us: 0,
            max_us: 0,
            avg_us: 0,
            call_count: 0,
            period_cycles: 0,
        }
    }

    #[cfg(target_os = "none")]
    fn record(&mut self, cycles: u32) {
        let us = cycles / CPU_MHZ;
        self.last_us = us;
        if us > self.max_us {
            self.max_us = us;
        }
        self.avg_us = self.avg_us - self.avg_us / 8 + us / 8;
        self.call_count = self.call_count.wrapping_add(1);
        self.period_cycles = self.period_cycles.saturating_add(cycles);
    }
}

#[derive(Clone, Copy)]
pub struct TaskLoad {
    pub task: TaskId,
    pub cycles: u32,
}

#[cfg(target_os = "none")]
pub static TASK_STATS: CsMutex<RefCell<[TaskStats; TaskId::COUNT as usize]>> =
    CsMutex::new(RefCell::new([TaskStats::new(); TaskId::COUNT as usize]));

#[cfg(target_os = "none")]
static PERIOD_CYCLES: [AtomicU32; TaskId::COUNT as usize] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; TaskId::COUNT as usize]
};

#[cfg(target_os = "none")]
static OTHER_PERIOD_CYCLES: AtomicU32 = AtomicU32::new(0);

#[cfg(target_os = "none")]
static TOTAL_POLL_CYCLES: AtomicU32 = AtomicU32::new(0);

#[cfg(target_os = "none")]
static EXECUTOR_BUSY_CYCLES: AtomicU32 = AtomicU32::new(0);

#[cfg(target_os = "none")]
const EXEC_SLOTS: usize = 4;

#[cfg(target_os = "none")]
static EXEC_ID: [AtomicU32; EXEC_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; EXEC_SLOTS]
};

#[cfg(target_os = "none")]
static EXEC_START: [AtomicU32; EXEC_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; EXEC_SLOTS]
};

#[cfg(target_os = "none")]
static ACTIVE_TASK_PTR: AtomicU32 = AtomicU32::new(0);

#[cfg(target_os = "none")]
const BIND_SLOTS: usize = 128;

#[cfg(target_os = "none")]
static BIND_PTR: [AtomicU32; BIND_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; BIND_SLOTS]
};

#[cfg(target_os = "none")]
static BIND_TASK: [AtomicU32; BIND_SLOTS] = {
    const NONE: AtomicU32 = AtomicU32::new(u32::MAX);
    [NONE; BIND_SLOTS]
};

#[cfg(target_os = "none")]
static POLL_START_PTR: [AtomicU32; BIND_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; BIND_SLOTS]
};

#[cfg(target_os = "none")]
static POLL_START_CYC: [AtomicU32; BIND_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; BIND_SLOTS]
};

#[cfg(target_os = "none")]
fn ptr_slot(ptr: u32) -> usize {
    (ptr as usize).wrapping_mul(2654435761) % BIND_SLOTS
}

#[cfg(target_os = "none")]
fn store_poll_start(ptr: u32, cycles: u32) {
    if ptr == 0 {
        return;
    }
    let slot = ptr_slot(ptr);
    for i in 0..BIND_SLOTS {
        let idx = (slot + i) % BIND_SLOTS;
        let existing = POLL_START_PTR[idx].load(Ordering::Relaxed);
        if existing == ptr || existing == 0 {
            POLL_START_PTR[idx].store(ptr, Ordering::Relaxed);
            POLL_START_CYC[idx].store(cycles, Ordering::Relaxed);
            return;
        }
    }
}

#[cfg(target_os = "none")]
fn take_poll_start(ptr: u32) -> Option<u32> {
    if ptr == 0 {
        return None;
    }
    let slot = ptr_slot(ptr);
    for i in 0..BIND_SLOTS {
        let idx = (slot + i) % BIND_SLOTS;
        let existing = POLL_START_PTR[idx].load(Ordering::Relaxed);
        if existing == 0 {
            return None;
        }
        if existing == ptr {
            let start = POLL_START_CYC[idx].load(Ordering::Relaxed);
            POLL_START_PTR[idx].store(0, Ordering::Relaxed);
            return Some(start);
        }
    }
    None
}

#[cfg(target_os = "none")]
pub fn bind_running_task(task_id: TaskId) {
    let ptr = ACTIVE_TASK_PTR.load(Ordering::Relaxed);
    if ptr == 0 {
        return;
    }
    let id = task_id as u32;
    let slot = ptr_slot(ptr);
    for i in 0..BIND_SLOTS {
        let idx = (slot + i) % BIND_SLOTS;
        let existing = BIND_PTR[idx].load(Ordering::Relaxed);
        if existing == ptr {
            BIND_TASK[idx].store(id, Ordering::Relaxed);
            return;
        }
        if existing == 0
            && BIND_PTR[idx]
                .compare_exchange(0, ptr, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            BIND_TASK[idx].store(id, Ordering::Relaxed);
            return;
        }
    }
}

#[cfg(target_os = "none")]
fn lookup_task(ptr: u32) -> Option<TaskId> {
    if ptr == 0 {
        return None;
    }
    let slot = ptr_slot(ptr);
    for i in 0..BIND_SLOTS {
        let idx = (slot + i) % BIND_SLOTS;
        let existing = BIND_PTR[idx].load(Ordering::Relaxed);
        if existing == 0 {
            return None;
        }
        if existing == ptr {
            let id = BIND_TASK[idx].load(Ordering::Relaxed);
            return TaskId::from_usize(id as usize);
        }
    }
    None
}

#[cfg(target_os = "none")]
fn add_poll_cycles(task: Option<TaskId>, cycles: u32) {
    if cycles == 0 {
        return;
    }
    TOTAL_POLL_CYCLES.fetch_add(cycles, Ordering::Relaxed);
    match task {
        Some(id) => {
            PERIOD_CYCLES[id as usize].fetch_add(cycles, Ordering::Relaxed);
            cortex_m::interrupt::free(|cs| {
                TASK_STATS.borrow(cs).borrow_mut()[id as usize].record(cycles);
            });
        }
        None => {
            OTHER_PERIOD_CYCLES.fetch_add(cycles, Ordering::Relaxed);
        }
    }
}

pub struct TopTasks {
    pub top: heapless::Vec<TaskLoad, 8>,
    pub other_cycles: u32,
    pub poll_cycles: u32,
    pub busy_cycles: u32,
}

#[cfg(target_os = "none")]
fn store_exec_start(executor_id: u32, cycles: u32) {
    if executor_id == 0 {
        return;
    }
    let slot = (executor_id as usize) % EXEC_SLOTS;
    for i in 0..EXEC_SLOTS {
        let idx = (slot + i) % EXEC_SLOTS;
        let existing = EXEC_ID[idx].load(Ordering::Relaxed);
        if existing == executor_id || existing == 0 {
            EXEC_ID[idx].store(executor_id, Ordering::Relaxed);
            EXEC_START[idx].store(cycles, Ordering::Relaxed);
            return;
        }
    }
}

#[cfg(target_os = "none")]
fn take_exec_start(executor_id: u32) -> Option<u32> {
    if executor_id == 0 {
        return None;
    }
    let slot = (executor_id as usize) % EXEC_SLOTS;
    for i in 0..EXEC_SLOTS {
        let idx = (slot + i) % EXEC_SLOTS;
        let existing = EXEC_ID[idx].load(Ordering::Relaxed);
        if existing == 0 {
            return None;
        }
        if existing == executor_id {
            let start = EXEC_START[idx].load(Ordering::Relaxed);
            EXEC_ID[idx].store(0, Ordering::Relaxed);
            return Some(start);
        }
    }
    None
}

#[cfg(target_os = "none")]
pub fn take_top_tasks(n: usize) -> TopTasks {
    let mut cycles = [0u32; TaskId::COUNT as usize];
    for (i, slot) in PERIOD_CYCLES.iter().enumerate() {
        cycles[i] = slot.swap(0, Ordering::Relaxed);
    }
    let other_cycles = OTHER_PERIOD_CYCLES.swap(0, Ordering::Relaxed);
    let poll_cycles = TOTAL_POLL_CYCLES.swap(0, Ordering::Relaxed);
    let busy_cycles = EXECUTOR_BUSY_CYCLES.swap(0, Ordering::Relaxed);

    let mut top: heapless::Vec<TaskLoad, 8> = heapless::Vec::new();
    let limit = n.min(8);
    for (i, &c) in cycles.iter().enumerate() {
        if c == 0 {
            continue;
        }
        let Some(task) = TaskId::from_usize(i) else {
            continue;
        };
        let entry = TaskLoad { task, cycles: c };
        let mut placed = false;
        for j in 0..top.len() {
            if c > top[j].cycles {
                if top.len() < limit {
                    let _ = top.push(entry);
                }
                let end = top.len().saturating_sub(1);
                for k in (j..end).rev() {
                    top[k + 1] = top[k];
                }
                if j < top.len() {
                    top[j] = entry;
                }
                placed = true;
                break;
            }
        }
        if !placed && top.len() < limit {
            let _ = top.push(entry);
        }
    }

    TopTasks {
        top,
        other_cycles,
        poll_cycles,
        busy_cycles,
    }
}

#[cfg(target_os = "none")]
mod embassy_trace {
    use super::*;

    #[no_mangle]
    extern "Rust" fn _embassy_trace_poll_start(executor_id: u32) {
        store_exec_start(executor_id, cortex_m::peripheral::DWT::cycle_count());
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_new(_executor_id: u32, _task_id: u32) {}

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_end(_executor_id: u32, _task_id: u32) {}

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_ready_begin(_executor_id: u32, _task_id: u32) {}

    #[no_mangle]
    extern "Rust" fn _embassy_trace_executor_idle(executor_id: u32) {
        let end = cortex_m::peripheral::DWT::cycle_count();
        if let Some(start) = take_exec_start(executor_id) {
            EXECUTOR_BUSY_CYCLES.fetch_add(end.wrapping_sub(start), Ordering::Relaxed);
        }
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_exec_begin(_executor_id: u32, task_id: u32) {
        ACTIVE_TASK_PTR.store(task_id, Ordering::Relaxed);
        store_poll_start(task_id, cortex_m::peripheral::DWT::cycle_count());
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_exec_end(_executor_id: u32, task_id: u32) {
        let end = cortex_m::peripheral::DWT::cycle_count();
        if let Some(start) = take_poll_start(task_id) {
            let elapsed = end.wrapping_sub(start);
            let task = lookup_task(task_id);
            add_poll_cycles(task, elapsed);
        }
        let _ = ACTIVE_TASK_PTR.compare_exchange(
            task_id,
            0,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
    }
}

#[cfg(not(target_os = "none"))]
pub static TASK_STATS: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

#[cfg(not(target_os = "none"))]
pub fn bind_running_task(_task_id: TaskId) {}

#[cfg(not(target_os = "none"))]
pub fn take_top_tasks(_n: usize) -> TopTasks {
    TopTasks {
        top: heapless::Vec::new(),
        other_cycles: 0,
        poll_cycles: 0,
        busy_cycles: 0,
    }
}

#[cfg(not(target_os = "none"))]
mod embassy_trace_host {
    #[no_mangle]
    extern "Rust" fn _embassy_trace_poll_start(_executor_id: u32) {}
    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_new(_executor_id: u32, _task_id: u32) {}
    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_end(_executor_id: u32, _task_id: u32) {}
    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_ready_begin(_executor_id: u32, _task_id: u32) {}
    #[no_mangle]
    extern "Rust" fn _embassy_trace_executor_idle(_executor_id: u32) {}
    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_exec_begin(_executor_id: u32, _task_id: u32) {}
    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_exec_end(_executor_id: u32, _task_id: u32) {}
}

pub static IDLE_CAL: AtomicU32 = AtomicU32::new(1);

pub static UPTIME_SECS: AtomicU32 = AtomicU32::new(0);

pub static HEARTBEATS: [AtomicU32; TaskId::COUNT as usize] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; TaskId::COUNT as usize]
};

pub fn heartbeat(task_id: TaskId) {
    HEARTBEATS[task_id as usize].fetch_add(1, Ordering::Relaxed);
}

pub const MONITORED_TASKS: [TaskId; 2] = [TaskId::IdleCounter, TaskId::StatsTask];

pub struct RamStats {
    pub data_bytes: usize,
    pub bss_bytes: usize,
    pub static_used: usize,
    pub total_ram: usize,
}

impl Clone for RamStats {
    fn clone(&self) -> Self {
        *self
    }
}

impl Copy for RamStats {}

#[cfg(target_os = "none")]
extern "C" {
    static __sdata: u8;
    static __edata: u8;
    static __sbss: u8;
    static __ebss: u8;
}

#[cfg(target_os = "none")]
pub fn ram_stats() -> RamStats {
    let data_bytes = unsafe { &__edata as *const u8 as usize - &__sdata as *const u8 as usize };
    let bss_bytes = unsafe { &__ebss as *const u8 as usize - &__sbss as *const u8 as usize };
    RamStats {
        data_bytes,
        bss_bytes,
        static_used: data_bytes + bss_bytes,
        total_ram: 640 * 1024,
    }
}

#[cfg(not(target_os = "none"))]
pub fn ram_stats() -> RamStats {
    RamStats {
        data_bytes: 0,
        bss_bytes: 0,
        static_used: 0,
        total_ram: 640 * 1024,
    }
}
