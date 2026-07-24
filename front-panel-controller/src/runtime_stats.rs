use core::sync::atomic::{AtomicU32, Ordering};

#[repr(usize)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskId {
    Monitor,
    Buttons,
    EncodersQei,
    EncodersSoft,
    Leds,
    HeadphonesDetect,
    Wm8940,
    Displays,
    SpiPrepareTx,
    SpiLink,
    FwErase,
    Menu,
    RenderMeter,
    RenderSpectrum,
    RenderMain,
    ErrorDisplay,
    Fps,
    COUNT,
}

impl TaskId {
    pub const fn name(self) -> &'static str {
        match self {
            TaskId::Monitor => "Monitor",
            TaskId::Buttons => "Buttons",
            TaskId::EncodersQei => "EncQei",
            TaskId::EncodersSoft => "EncSoft",
            TaskId::Leds => "Leds",
            TaskId::HeadphonesDetect => "HpDet",
            TaskId::Wm8940 => "Wm8940",
            TaskId::Displays => "Displays",
            TaskId::SpiPrepareTx => "SpiPrep",
            TaskId::SpiLink => "SpiLink",
            TaskId::FwErase => "FwErase",
            TaskId::Menu => "Menu",
            TaskId::RenderMeter => "RMeter",
            TaskId::RenderSpectrum => "RSpect",
            TaskId::RenderMain => "RMain",
            TaskId::ErrorDisplay => "ErrDisp",
            TaskId::Fps => "Fps",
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
pub struct TaskLoad {
    pub task: TaskId,
    pub cycles: u32,
}

pub struct TopTasks {
    pub top: heapless::Vec<TaskLoad, 8>,
    pub other_cycles: u32,
    pub poll_cycles: u32,
    pub busy_cycles: u32,
}

static PERIOD_CYCLES: [AtomicU32; TaskId::COUNT as usize] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; TaskId::COUNT as usize]
};

static OTHER_PERIOD_CYCLES: AtomicU32 = AtomicU32::new(0);
static TOTAL_POLL_CYCLES: AtomicU32 = AtomicU32::new(0);
static EXECUTOR_BUSY_CYCLES: AtomicU32 = AtomicU32::new(0);
static ACTIVE_TASK_PTR: AtomicU32 = AtomicU32::new(0);

const EXEC_SLOTS: usize = 4;
static EXEC_ID: [AtomicU32; EXEC_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; EXEC_SLOTS]
};
static EXEC_START: [AtomicU32; EXEC_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; EXEC_SLOTS]
};

const BIND_SLOTS: usize = 64;
static BIND_PTR: [AtomicU32; BIND_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; BIND_SLOTS]
};
static BIND_TASK: [AtomicU32; BIND_SLOTS] = {
    const NONE: AtomicU32 = AtomicU32::new(u32::MAX);
    [NONE; BIND_SLOTS]
};
static POLL_START_PTR: [AtomicU32; BIND_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; BIND_SLOTS]
};
static POLL_START_CYC: [AtomicU32; BIND_SLOTS] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; BIND_SLOTS]
};

pub static HEARTBEATS: [AtomicU32; TaskId::COUNT as usize] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; TaskId::COUNT as usize]
};

pub fn heartbeat(task_id: TaskId) {
    HEARTBEATS[task_id as usize].fetch_add(1, Ordering::Relaxed);
}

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

fn ptr_slot(ptr: u32) -> usize {
    (ptr as usize).wrapping_mul(2654435761) % BIND_SLOTS
}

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

fn add_poll_cycles(task: Option<TaskId>, cycles: u32) {
    if cycles == 0 {
        return;
    }
    TOTAL_POLL_CYCLES.fetch_add(cycles, Ordering::Relaxed);
    match task {
        Some(id) => {
            PERIOD_CYCLES[id as usize].fetch_add(cycles, Ordering::Relaxed);
        }
        None => {
            OTHER_PERIOD_CYCLES.fetch_add(cycles, Ordering::Relaxed);
        }
    }
}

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
        let _ = ACTIVE_TASK_PTR.compare_exchange(task_id, 0, Ordering::Relaxed, Ordering::Relaxed);
    }
}
