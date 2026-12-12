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
    PreselectorModeArbiter,
    RfGainModeArbiter,
    ClarifierModeArbiter,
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
    Rail3v3,
    RfPowerManager,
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

    AudioPanelSai,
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
    FrontPanelAudioRx,
    FrontPanelAudioTx,
    FrontPanelAudio,
    CursorTask,
    PowerMenuSender,

    NrLed,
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
            TaskId::Buttons => "Buttons",
            TaskId::Encoder => "Encoder",
            TaskId::SweepScheduler => "SweepSched",
            TaskId::ToneModule => "Tone",
            TaskId::CwKeyer => "CwKeyer",
            TaskId::Scan => "Scan",
            TaskId::IdleCounter => "Idle",
            TaskId::Audio => "DspMix",
            TaskId::MixerModule => "MixerMod",
            TaskId::DspModule => "Dsp",
            TaskId::VoxControls => "VoxCtrl",
            TaskId::ModeArbiter => "ModeArb",
            TaskId::ToneArbiter => "ToneArb",
            TaskId::TransmitModeArbiter => "TxModeArb",
            TaskId::FilterArbiter => "FiltArb",
            TaskId::FrequencyArbiter => "FreqArb",
            TaskId::IfGainModeArbiter => "IfGainModeArb",
            TaskId::PreselectorModeArbiter => "PreselArb",
            TaskId::RfGainModeArbiter => "RfGainModeArb",
            TaskId::ClarifierModeArbiter => "ClarModeArb",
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
            TaskId::Rail3v3 => "Rail3v3",
            TaskId::RfPowerManager => "RfPwrMgr",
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
            TaskId::AudioPanelSai => "ApSai",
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
            TaskId::FrontPanelAudioRx => "FpRx",
            TaskId::FrontPanelAudioTx => "FpTx",
            TaskId::FrontPanelAudio => "FpAudio",
            TaskId::CursorTask => "Cursor",
            TaskId::PowerMenuSender => "PwrMenu",
            TaskId::NrLed => "NrLed",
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
const TASK_STACK: usize = 4;

#[cfg(target_os = "none")]
const BIND_SLOTS: usize = 128;

#[cfg(target_os = "none")]
struct TraceState {
    exec_depth: u32,
    busy_segment_start: u32,
    busy_cycles: u32,
    active_task_ptr: u32,
    task_stack_ptr: [u32; TASK_STACK],
    task_stack_start: [u32; TASK_STACK],
    task_stack_len: usize,
    bind_ptr: [u32; BIND_SLOTS],
    bind_task: [u32; BIND_SLOTS],
}

#[cfg(target_os = "none")]
impl TraceState {
    const fn new() -> Self {
        Self {
            exec_depth: 0,
            busy_segment_start: 0,
            busy_cycles: 0,
            active_task_ptr: 0,
            task_stack_ptr: [0; TASK_STACK],
            task_stack_start: [0; TASK_STACK],
            task_stack_len: 0,
            bind_ptr: [0; BIND_SLOTS],
            bind_task: [u32::MAX; BIND_SLOTS],
        }
    }

    fn ptr_slot(ptr: u32) -> usize {
        (ptr as usize).wrapping_mul(2654435761) % BIND_SLOTS
    }

    fn bind_running_task(&mut self, task_id: TaskId) {
        let ptr = self.active_task_ptr;
        if ptr == 0 {
            return;
        }
        let id = task_id as u32;
        let slot = Self::ptr_slot(ptr);
        for i in 0..BIND_SLOTS {
            let idx = (slot + i) % BIND_SLOTS;
            let existing = self.bind_ptr[idx];
            if existing == ptr {
                self.bind_task[idx] = id;
                return;
            }
            if existing == 0 {
                self.bind_ptr[idx] = ptr;
                self.bind_task[idx] = id;
                return;
            }
        }
    }

    fn lookup_task(&self, ptr: u32) -> Option<TaskId> {
        if ptr == 0 {
            return None;
        }
        let slot = Self::ptr_slot(ptr);
        for i in 0..BIND_SLOTS {
            let idx = (slot + i) % BIND_SLOTS;
            let existing = self.bind_ptr[idx];
            if existing == 0 {
                return None;
            }
            if existing == ptr {
                return TaskId::from_usize(self.bind_task[idx] as usize);
            }
        }
        None
    }

    fn poll_start(&mut self, now: u32) {
        if self.exec_depth == 0 {
            self.busy_segment_start = now;
        }
        self.exec_depth = self.exec_depth.saturating_add(1);
    }

    fn executor_idle(&mut self, now: u32) {
        if self.exec_depth == 0 {
            return;
        }
        self.exec_depth -= 1;
        if self.exec_depth == 0 {
            self.busy_cycles = self
                .busy_cycles
                .wrapping_add(now.wrapping_sub(self.busy_segment_start));
        }
    }

    fn take_busy_cycles(&mut self, now: u32) -> u32 {
        let mut busy = core::mem::replace(&mut self.busy_cycles, 0);
        if self.exec_depth > 0 {
            busy = busy.wrapping_add(now.wrapping_sub(self.busy_segment_start));
            self.busy_segment_start = now;
        }
        busy
    }

    fn task_stack_push(&mut self, ptr: u32, now: u32) -> Option<(Option<TaskId>, u32)> {
        let mut credit = None;
        let len = self.task_stack_len;
        if len > 0 {
            let parent = len - 1;
            let start = self.task_stack_start[parent];
            let parent_ptr = self.task_stack_ptr[parent];
            credit = Some((self.lookup_task(parent_ptr), now.wrapping_sub(start)));
        }
        if len < TASK_STACK {
            self.task_stack_ptr[len] = ptr;
            self.task_stack_start[len] = now;
            self.task_stack_len = len + 1;
        }
        self.active_task_ptr = ptr;
        credit
    }

    fn task_stack_pop(&mut self, ptr: u32, now: u32) -> Option<(Option<TaskId>, u32)> {
        let len = self.task_stack_len;
        if len == 0 {
            self.active_task_ptr = 0;
            return None;
        }
        let top = len - 1;
        if self.task_stack_ptr[top] != ptr {
            return None;
        }
        let start = self.task_stack_start[top];
        let task = self.lookup_task(ptr);
        self.task_stack_len = top;
        if top > 0 {
            self.task_stack_start[top - 1] = now;
            self.active_task_ptr = self.task_stack_ptr[top - 1];
        } else {
            self.active_task_ptr = 0;
        }
        Some((task, now.wrapping_sub(start)))
    }
}

#[cfg(target_os = "none")]
static TRACE: CsMutex<RefCell<TraceState>> = CsMutex::new(RefCell::new(TraceState::new()));

#[cfg(target_os = "none")]
pub fn bind_running_task(task_id: TaskId) {
    cortex_m::interrupt::free(|cs| {
        TRACE.borrow(cs).borrow_mut().bind_running_task(task_id);
    });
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

/// The longest single poll of each task since the last call, longest first,
/// and resets them. One poll holds the whole app executor: a poll longer than
/// the 10.7 ms audio block overruns the speaker I2S ring, and one past 20 ms
/// times out the I2C transfers waiting behind it.
#[cfg(target_os = "none")]
pub fn take_longest_polls<const N: usize>() -> heapless::Vec<(TaskId, u32), N> {
    let mut max = [0u32; TaskId::COUNT as usize];
    cortex_m::interrupt::free(|cs| {
        for (m, s) in max.iter_mut().zip(TASK_STATS.borrow(cs).borrow_mut().iter_mut()) {
            *m = s.max_us;
            s.max_us = 0;
        }
    });
    let mut out = heapless::Vec::new();
    while !out.is_full() {
        let Some((i, us)) = max.iter().copied().enumerate().filter(|(_, us)| *us > 0).max_by_key(|(_, us)| *us)
        else {
            break;
        };
        max[i] = 0;
        if let Some(id) = TaskId::from_usize(i) {
            let _ = out.push((id, us));
        }
    }
    out
}

#[cfg(not(target_os = "none"))]
pub fn take_longest_polls<const N: usize>() -> heapless::Vec<(TaskId, u32), N> {
    heapless::Vec::new()
}

pub struct TopTasks {
    pub top: heapless::Vec<TaskLoad, 8>,
    pub other_cycles: u32,
    pub poll_cycles: u32,
    pub busy_cycles: u32,
}

#[cfg(target_os = "none")]
pub fn take_top_tasks(n: usize) -> TopTasks {
    let mut cycles = [0u32; TaskId::COUNT as usize];
    for (i, slot) in PERIOD_CYCLES.iter().enumerate() {
        cycles[i] = slot.swap(0, Ordering::Relaxed);
    }
    let other_cycles = OTHER_PERIOD_CYCLES.swap(0, Ordering::Relaxed);
    let poll_cycles = TOTAL_POLL_CYCLES.swap(0, Ordering::Relaxed);
    // `now` inside the critical section, as in the trace hooks.
    let busy_cycles = cortex_m::interrupt::free(|cs| {
        let now = cortex_m::peripheral::DWT::cycle_count();
        TRACE.borrow(cs).borrow_mut().take_busy_cycles(now)
    });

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

    /// Read only inside the critical section. Read before it, a preempting
    /// executor could stamp a later start than this `now` in between, and
    /// `now - start` wrapped to 2^32 cycles: the 17.2 s Cli "poll" on the bench.
    fn now() -> u32 {
        cortex_m::peripheral::DWT::cycle_count()
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_poll_start(_executor_id: u32) {
        cortex_m::interrupt::free(|cs| {
            TRACE.borrow(cs).borrow_mut().poll_start(now());
        });
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_new(_executor_id: u32, _task_id: u32) {}

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_end(_executor_id: u32, _task_id: u32) {}

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_ready_begin(_executor_id: u32, _task_id: u32) {}

    #[no_mangle]
    extern "Rust" fn _embassy_trace_executor_idle(_executor_id: u32) {
        cortex_m::interrupt::free(|cs| {
            TRACE.borrow(cs).borrow_mut().executor_idle(now());
        });
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_exec_begin(_executor_id: u32, task_id: u32) {
        let credit = cortex_m::interrupt::free(|cs| {
            TRACE.borrow(cs).borrow_mut().task_stack_push(task_id, now())
        });
        if let Some((task, cycles)) = credit {
            add_poll_cycles(task, cycles);
        }
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_exec_end(_executor_id: u32, task_id: u32) {
        let credit = cortex_m::interrupt::free(|cs| {
            TRACE.borrow(cs).borrow_mut().task_stack_pop(task_id, now())
        });
        if let Some((task, cycles)) = credit {
            add_poll_cycles(task, cycles);
        }
    }
}

#[derive(Clone, Copy)]
pub struct CpuEntry {
    pub task: TaskId,
    pub pct: u16,
    pub ms: u32,
}

#[derive(Clone, Copy)]
pub struct CpuSnapshot {
    pub valid: bool,
    pub window_ms: u32,
    pub uptime_s: u32,
    pub busy_pct: u16,
    pub poll_pct: u16,
    pub sched_pct: u16,
    pub other_pct: u16,
    pub other_ms: u32,
    pub top_len: u8,
    pub top: [CpuEntry; 5],
}

impl CpuSnapshot {
    pub const fn empty() -> Self {
        Self {
            valid: false,
            window_ms: 0,
            uptime_s: 0,
            busy_pct: 0,
            poll_pct: 0,
            sched_pct: 0,
            other_pct: 0,
            other_ms: 0,
            top_len: 0,
            top: [CpuEntry {
                task: TaskId::COUNT,
                pct: 0,
                ms: 0,
            }; 5],
        }
    }
}

static CPU_SNAPSHOT: embassy_sync::blocking_mutex::Mutex<
    common::PlatformMutex,
    core::cell::Cell<CpuSnapshot>,
> = embassy_sync::blocking_mutex::Mutex::new(core::cell::Cell::new(CpuSnapshot::empty()));

pub fn publish_cpu_snapshot(snapshot: CpuSnapshot) {
    CPU_SNAPSHOT.lock(|c| c.set(snapshot));
}

pub fn cpu_snapshot() -> CpuSnapshot {
    CPU_SNAPSHOT.lock(|c| c.get())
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
