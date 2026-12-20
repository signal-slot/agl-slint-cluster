// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Running part of a frame on a second CPU core.
//!
//! The renderer has no threads of its own (it is `no_std`). An application
//! with a second core to spare gives it a way to run a piece of work on two
//! cores at once with [`set_parallel_runner`]; without one the two halves run
//! one after the other, with the same result.
//!
//! Only work that touches nothing of Slint's own state runs this way: the
//! rasterisation of path masks and their painting into the frame buffer.

#![allow(unsafe_code)]

use crate::draw_functions::TargetPixel;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Runs `work(0)` and `work(1)`, on two cores at the same time if it can, and
/// returns when both have returned. See [`set_parallel_runner`].
pub type ParallelRunner = fn(work: &(dyn Fn(usize) + Sync));

static RUNNER: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Lets the software renderer use a second CPU core for path drawing.
///
/// `runner` is called from the thread that renders, with work that it must
/// call twice, as `work(0)` and `work(1)`, each exactly once -- typically
/// `work(0)` on the calling thread and `work(1)` on a thread kept ready on
/// another core -- and it must not return before both calls have. The work
/// does not call back into Slint.
pub fn set_parallel_runner(runner: ParallelRunner) {
    RUNNER.store(runner as *mut (), Ordering::Release);
}

/// Run `work(0)` and `work(1)`, in parallel when a runner is set.
pub(crate) fn run(work: &(dyn Fn(usize) + Sync)) {
    let runner = RUNNER.load(Ordering::Acquire);
    if runner.is_null() {
        work(0);
        work(1);
    } else {
        // Safety: only `set_parallel_runner` stores to RUNNER, and it stores a
        // `ParallelRunner`.
        let runner: ParallelRunner = unsafe { core::mem::transmute(runner) };
        runner(work);
    }
}

/// How many pieces `run` splits work into.
pub(crate) const WORKERS: usize = 2;

/// Something that is shared by the two workers although its type does not
/// allow it, because of how they use it (said where it is made).
pub(crate) struct Shared<T>(T);

unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    /// Safety: the caller sees to it that the workers' use of the value is
    /// free of data races.
    pub(crate) unsafe fn new(value: T) -> Self {
        Self(value)
    }

    pub(crate) fn get(&self) -> &T {
        &self.0
    }
}

/// A slot that one worker fills and that is read after `run` has returned.
pub(crate) struct Slot<T>(core::cell::UnsafeCell<Option<T>>);

unsafe impl<T> Sync for Slot<T> {}

impl<T> Slot<T> {
    pub(crate) fn empty() -> Self {
        Self(core::cell::UnsafeCell::new(None))
    }

    /// Safety: no other access to this slot at the same time.
    pub(crate) unsafe fn fill(&self, value: T) {
        unsafe { *self.0.get() = Some(value) }
    }

    pub(crate) fn into_inner(self) -> Option<T> {
        self.0.into_inner()
    }
}

/// Lines of a pixel buffer, fetched from it on the rendering thread, that a
/// worker draws into. Two workers each have one over the same lines and keep
/// to different lines.
pub(crate) struct Lines<'a, T> {
    /// (pixels, length) of the lines from `first` on.
    lines: &'a [(*mut T, usize)],
    first: usize,
    /// Lines in the whole buffer.
    total: usize,
}

impl<'a, T> Lines<'a, T> {
    /// Safety: for the life of the result, each line is only accessed through
    /// it, and by one worker.
    pub(crate) unsafe fn new(lines: &'a [(*mut T, usize)], first: usize, total: usize) -> Self {
        Self { lines, first, total }
    }
}

impl<T: TargetPixel> crate::target_pixel_buffer::TargetPixelBuffer for Lines<'_, T> {
    type TargetPixel = T;

    fn line_slice(&mut self, line_number: usize) -> &mut [T] {
        let (pixels, len) = self.lines[line_number - self.first];
        // Safety: see `new`.
        unsafe { core::slice::from_raw_parts_mut(pixels, len) }
    }

    fn num_lines(&self) -> usize {
        self.total
    }
}
