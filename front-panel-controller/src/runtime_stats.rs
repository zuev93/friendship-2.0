use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering};
use cortex_m::interrupt::Mutex as CsMutex;

#[repr(usize)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskId {
    Monitor,
    Buttons,
    EncodersQei,
    EncodersSoft,
    Leds,
    HeadphonesDetect,
    MicCodec,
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
            TaskId::MicCodec => "MicCodec",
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

const TASK_STACK: usize = 4;
const BIND_SLOTS: usize = 64;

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

    fn task_stack_push(&mut self, ptr: u32, now: u32) {
        let len = self.task_stack_len;
        if len > 0 {
            let parent = len - 1;
            let start = self.task_stack_start[parent];
            let parent_ptr = self.task_stack_ptr[parent];
            let task = self.lookup_task(parent_ptr);
            add_poll_cycles(task, now.wrapping_sub(start));
        }
        if len < TASK_STACK {
            self.task_stack_ptr[len] = ptr;
            self.task_stack_start[len] = now;
            self.task_stack_len = len + 1;
        }
        self.active_task_ptr = ptr;
    }

    fn task_stack_pop(&mut self, ptr: u32, now: u32) {
        let len = self.task_stack_len;
        if len == 0 {
            self.active_task_ptr = 0;
            return;
        }
        let top = len - 1;
        if self.task_stack_ptr[top] != ptr {
            return;
        }
        let start = self.task_stack_start[top];
        let task = self.lookup_task(ptr);
        add_poll_cycles(task, now.wrapping_sub(start));
        self.task_stack_len = top;
        if top > 0 {
            self.task_stack_start[top - 1] = now;
            self.active_task_ptr = self.task_stack_ptr[top - 1];
        } else {
            self.active_task_ptr = 0;
        }
    }
}

static TRACE: CsMutex<RefCell<TraceState>> = CsMutex::new(RefCell::new(TraceState::new()));

pub static HEARTBEATS: [AtomicU32; TaskId::COUNT as usize] = {
    const ZERO: AtomicU32 = AtomicU32::new(0);
    [ZERO; TaskId::COUNT as usize]
};

pub fn heartbeat(task_id: TaskId) {
    HEARTBEATS[task_id as usize].fetch_add(1, Ordering::Relaxed);
}

pub fn bind_running_task(task_id: TaskId) {
    cortex_m::interrupt::free(|cs| {
        TRACE.borrow(cs).borrow_mut().bind_running_task(task_id);
    });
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

pub fn take_top_tasks(n: usize) -> TopTasks {
    let mut cycles = [0u32; TaskId::COUNT as usize];
    for (i, slot) in PERIOD_CYCLES.iter().enumerate() {
        cycles[i] = slot.swap(0, Ordering::Relaxed);
    }
    let other_cycles = OTHER_PERIOD_CYCLES.swap(0, Ordering::Relaxed);
    let poll_cycles = TOTAL_POLL_CYCLES.swap(0, Ordering::Relaxed);
    let now = cortex_m::peripheral::DWT::cycle_count();
    let busy_cycles = cortex_m::interrupt::free(|cs| {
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

mod embassy_trace {
    use super::*;

    #[no_mangle]
    extern "Rust" fn _embassy_trace_poll_start(_executor_id: u32) {
        let now = cortex_m::peripheral::DWT::cycle_count();
        cortex_m::interrupt::free(|cs| {
            TRACE.borrow(cs).borrow_mut().poll_start(now);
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
        let now = cortex_m::peripheral::DWT::cycle_count();
        cortex_m::interrupt::free(|cs| {
            TRACE.borrow(cs).borrow_mut().executor_idle(now);
        });
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_exec_begin(_executor_id: u32, task_id: u32) {
        let now = cortex_m::peripheral::DWT::cycle_count();
        cortex_m::interrupt::free(|cs| {
            TRACE.borrow(cs).borrow_mut().task_stack_push(task_id, now);
        });
    }

    #[no_mangle]
    extern "Rust" fn _embassy_trace_task_exec_end(_executor_id: u32, task_id: u32) {
        let now = cortex_m::peripheral::DWT::cycle_count();
        cortex_m::interrupt::free(|cs| {
            TRACE.borrow(cs).borrow_mut().task_stack_pop(task_id, now);
        });
    }
}
