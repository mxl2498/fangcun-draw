//! Helper threads that never take the program down when the system has
//! none left to give. A 32-bit build has a small address space, and a
//! large drawing can leave too little of it for another thread's stack:
//! starting one then failed with "out of memory" and the program stopped
//! while text was typed (#5081). A task whose thread cannot start runs on
//! the calling thread instead, more slowly but to the same result.

use std::sync::{Arc, Mutex};
use std::thread::{Scope, ScopedJoinHandle};

/// A task started by [`spawn_scoped`]: on its own thread, or already done
/// on the calling one.
pub enum ScopedTask<'scope, T> {
    /// Running on its own thread (which finds the task gone only if it
    /// ran here first, which cannot happen once the thread started).
    Thread(ScopedJoinHandle<'scope, Option<T>>),
    Done(std::thread::Result<T>),
}

impl<T> ScopedTask<'_, T> {
    /// The task's result, as [`ScopedJoinHandle::join`] gives it.
    pub fn join(self) -> std::thread::Result<T> {
        match self {
            ScopedTask::Thread(h) => h
                .join()
                .and_then(|r| r.ok_or_else(|| Box::new("task already taken") as _)),
            ScopedTask::Done(r) => r,
        }
    }
}

/// Run `f` on a new thread of `scope`, or on this one when no thread can
/// be started.
pub fn spawn_scoped<'scope, 'env, T, F>(scope: &'scope Scope<'scope, 'env>, f: F) -> ScopedTask<'scope, T>
where
    F: FnOnce() -> T + Send + 'scope,
    T: Send + 'scope,
{
    let slot = Arc::new(Mutex::new(Some(f)));
    let theirs = Arc::clone(&slot);
    let started = std::thread::Builder::new().spawn_scoped(scope, move || {
        let f = theirs.lock().unwrap_or_else(|e| e.into_inner()).take();
        // The slot is filled until this thread takes it.
        f.map(|f| f())
    });
    match started {
        Ok(h) => ScopedTask::Thread(h),
        Err(_) => {
            let f = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            ScopedTask::Done(match f {
                Some(f) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)),
                None => Err(Box::new("task already taken")),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_give_their_results() {
        let v = [1, 2, 3, 4];
        let sums: Vec<i32> = std::thread::scope(|sc| {
            let tasks: Vec<_> = v.chunks(2).map(|c| spawn_scoped(sc, move || c.iter().sum())).collect();
            tasks.into_iter().map(|t| t.join().unwrap_or(0)).collect()
        });
        assert_eq!(sums, [3, 7]);
        // A task done on the calling thread gives its result the same way.
        let done: ScopedTask<'_, i32> = ScopedTask::Done(Ok(5));
        assert_eq!(done.join().ok(), Some(5));
    }
}
