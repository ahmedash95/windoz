//! Running closures on the main thread via libdispatch's main queue.

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;

use crate::ffi;

type Job = Box<dyn FnOnce() + Send + 'static>;

unsafe extern "C" fn trampoline(ctx: *mut c_void) {
    // SAFETY: ctx was produced by Box::into_raw in `run_on_main*`.
    let job: Box<Job> = unsafe { Box::from_raw(ctx as *mut Job) };
    if catch_unwind(AssertUnwindSafe(job)).is_err() {
        tracing::error!("panic in main-thread job");
    }
}

pub fn is_main_thread() -> bool {
    // SAFETY: no preconditions.
    unsafe { ffi::pthread_main_np() != 0 }
}

/// Queue `f` on the main thread (asynchronously, even when already on it).
pub fn run_on_main<F: FnOnce() + Send + 'static>(f: F) {
    let job: Box<Job> = Box::new(Box::new(f));
    // SAFETY: the main queue is a valid static; trampoline takes ownership of ctx.
    unsafe {
        ffi::dispatch_async_f(
            &ffi::_dispatch_main_q,
            Box::into_raw(job) as *mut c_void,
            trampoline,
        );
    }
}

/// Queue `f` on the main thread after `delay`.
pub fn run_on_main_after<F: FnOnce() + Send + 'static>(delay: Duration, f: F) {
    let job: Box<Job> = Box::new(Box::new(f));
    let nanos = i64::try_from(delay.as_nanos()).unwrap_or(i64::MAX);
    // SAFETY: as above.
    unsafe {
        let when = ffi::dispatch_time(ffi::DISPATCH_TIME_NOW, nanos);
        ffi::dispatch_after_f(
            when,
            &ffi::_dispatch_main_q,
            Box::into_raw(job) as *mut c_void,
            trampoline,
        );
    }
}

/// Run `f` on the main thread and wait for the result. Runs inline when already on the main
/// thread. Returns `None` when the main thread doesn't get to it within `timeout`.
pub fn run_on_main_sync<R, F>(timeout: Duration, f: F) -> Option<R>
where
    R: Send + 'static,
    F: FnOnce() -> R + Send + 'static,
{
    if is_main_thread() {
        return Some(f());
    }
    let (tx, rx) = crossbeam_channel::bounded(1);
    run_on_main(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(timeout) {
        Ok(r) => Some(r),
        Err(_) => {
            tracing::warn!("main thread did not answer within {timeout:?}");
            None
        }
    }
}
