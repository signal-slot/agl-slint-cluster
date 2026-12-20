// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 Signal Slot Inc.

//! A thread kept ready on the ESP32-P4's second core, for the half of the path
//! drawing that Slint's software renderer hands out (`set_parallel_runner`, a
//! change in `vendor/`). Slint itself stays on the thread that renders: the
//! work it hands out is rasterising and painting, and touches none of its
//! state.
//!
//! Plain `std`, so the workstation check (`check/`) runs the same code on two
//! threads.

use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Condvar, Mutex};

type Work<'a> = &'a (dyn Fn(usize) + Sync);

/// The work the other thread is to do next, or null: a pointer to the `Work`
/// in `run`'s stack frame, which lives until the work is finished.
static NEXT: AtomicPtr<Work<'static>> = AtomicPtr::new(std::ptr::null_mut());
/// Whether the other thread has finished what it was last given.
static FINISHED: AtomicBool = AtomicBool::new(true);
/// Whether the other thread has gone to sleep (on WAKE) for lack of work.
static ASLEEP: AtomicBool = AtomicBool::new(false);
static SLEEP: Mutex<()> = Mutex::new(());
static WAKE: Condvar = Condvar::new();

/// How long the other thread looks for more work before it goes to sleep, in
/// turns of a loop of a few instructions: a fraction of a millisecond. Work
/// comes in bursts -- a batch of arcs is two pieces, one right after the other
/// -- and waking a sleeping thread costs more than such a piece is worth. But
/// between frames it has to sleep, or the core's idle task never runs.
const SPINS_BEFORE_SLEEP: u32 = 5_000;

/// Start the thread and let the renderer use it.
pub fn start() {
    // On the board, the thread goes to core 1 (the main task and so Slint are
    // on core 0), at the main task's priority.
    #[cfg(target_os = "espidf")]
    unsafe {
        let mut config = esp_idf_sys::esp_pthread_get_default_config();
        config.pin_to_core = 1;
        config.prio = esp_idf_sys::uxTaskPriorityGet(core::ptr::null_mut()) as _;
        let err = esp_idf_sys::esp_pthread_set_cfg(&config);
        assert_eq!(err, esp_idf_sys::ESP_OK, "configure the second core's thread");
    }
    std::thread::Builder::new()
        .name("render-2".into())
        // The rasteriser keeps its working storage on the stack; as much as
        // the main task has (CONFIG_ESP_MAIN_TASK_STACK_SIZE).
        .stack_size(64 * 1024)
        .spawn(other_thread)
        .expect("start the second core's thread");
    slint::platform::software_renderer::set_parallel_runner(run);
    STARTED.store(true, Ordering::Relaxed);
}

/// Whether `start` has been called.
static STARTED: AtomicBool = AtomicBool::new(false);

/// Run `work(0)` and `work(1)`: on the two cores at once after `start`, one
/// after the other before. Called from the rendering thread only.
pub fn on_both_cores(work: &(dyn Fn(usize) + Sync)) {
    if STARTED.load(Ordering::Relaxed) {
        run(work);
    } else {
        work(0);
        work(1);
    }
}

/// The renderer's side: `work(1)` goes to the other thread, `work(0)` is done
/// here, and both are over when this returns.
fn run(work: &(dyn Fn(usize) + Sync)) {
    let mut work = work;
    FINISHED.store(false, Ordering::SeqCst);
    // Safety (of the other thread's use): `work` stays where it is until
    // FINISHED is set, which is waited for below, and the other thread does
    // not touch it after setting FINISHED.
    NEXT.store((&raw mut work).cast(), Ordering::SeqCst);
    // Either the other thread sees NEXT before it sleeps, or this sees ASLEEP.
    if ASLEEP.load(Ordering::SeqCst) {
        let _sleep = SLEEP.lock().unwrap();
        WAKE.notify_one();
    }
    work(0);
    // The other half is as long as this one was: it is nearly done.
    while !FINISHED.load(Ordering::Acquire) {
        std::hint::spin_loop();
    }
}

fn other_thread() {
    loop {
        let work = next_work();
        // Safety: see `run`.
        unsafe { (*work)(1) };
        FINISHED.store(true, Ordering::Release);
    }
}

/// Take the next work, waiting for it.
fn next_work() -> *mut Work<'static> {
    // Looked at before it is taken: a read does not disturb the other core,
    // an atomic swap repeated in a loop does.
    let take = || {
        if NEXT.load(Ordering::SeqCst).is_null() {
            return None;
        }
        let work = NEXT.swap(std::ptr::null_mut(), Ordering::SeqCst);
        (!work.is_null()).then_some(work)
    };
    for _ in 0..SPINS_BEFORE_SLEEP {
        if let Some(work) = take() {
            return work;
        }
        std::hint::spin_loop();
    }
    let mut sleep = SLEEP.lock().unwrap();
    ASLEEP.store(true, Ordering::SeqCst);
    let work = loop {
        if let Some(work) = take() {
            break work;
        }
        sleep = WAKE.wait(sleep).unwrap();
    };
    ASLEEP.store(false, Ordering::SeqCst);
    work
}
