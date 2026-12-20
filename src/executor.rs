use crate::arch::interrupts::TICKS;
use crate::arch::x86::hlt;
use crate::mutex::Mutex;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::task::Wake;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::Ordering;
use core::task::Context;
use core::task::Poll;
use core::task::Waker;

/// One future the executor can poll.
pub struct Task {
    future: UnsafeCell<Pin<Box<dyn Future<Output = ()>>>>,
    woken: AtomicBool,
    /// Set once the future returned `Ready`; the executor must not poll it again.
    finished: AtomicBool,
}

impl Task {
    fn new(future: impl Future<Output = ()> + 'static) -> Self {
        Self {
            future: UnsafeCell::new(Box::pin(future)),
            woken: AtomicBool::new(true),
            finished: AtomicBool::new(false),
        }
    }

    /// Polls the future once and reports whether the task ran. A finished task
    /// is never polled again: the state machine must not be resumed after it
    /// returned `Ready`.
    fn poll(self: &Arc<Self>) -> bool {
        if self.finished.load(Ordering::Acquire) {
            return false;
        }
        let waker = Waker::from(self.clone());
        let mut context = Context::from_waker(&waker);
        // SAFETY: the executor polls a task from one place at a time, and the
        // future is pinned, so handing out `&mut` here cannot alias a poll.
        let future = unsafe { &mut *self.future.get() };
        if future.as_mut().poll(&mut context).is_ready() {
            self.finished.store(true, Ordering::Release);
        }
        true
    }
}

// SAFETY: `future` is only touched by `poll`, which the executor calls from one
// thread at a time; everything else is atomic.
unsafe impl Send for Task {}
// SAFETY: as above; there is no OS thread that could race with the executor.
unsafe impl Sync for Task {}

impl Wake for Task {
    fn wake(self: Arc<Self>) {
        self.woken.store(true, Ordering::Release);
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.woken.store(true, Ordering::Release);
    }
}

/// Runs `async` tasks one at a time, in spawn order, whenever they are woken.
pub struct Executor {
    tasks: Mutex<Vec<Arc<Task>>>,
}

impl Default for Executor {
    fn default() -> Self {
        Self::new()
    }
}

impl Executor {
    pub const fn new() -> Self {
        Self {
            tasks: Mutex::new(Vec::new()),
        }
    }

    /// Adds a future and returns the task that owns it.
    pub fn spawn(&self, future: impl Future<Output = ()> + 'static) -> Arc<Task> {
        let task = Arc::new(Task::new(future));
        self.tasks.lock().push(task.clone());
        task
    }

    /// Marks every task as woken, so the next round polls all of them. The timer
    /// interrupt calls this: time has moved on, so a `sleep` may have expired
    /// even though nobody woke it.
    pub fn wake_all(&self) {
        for task in self.tasks.lock().iter() {
            task.woken.store(true, Ordering::Release);
        }
    }

    /// Polls every task that has been woken and reports how many ran.
    pub fn run_ready(&self) -> usize {
        // Move the list out while polling: a task that spawns another one takes
        // the lock, and finished tasks must not stay in it. Nothing is cloned.
        let mut tasks = core::mem::take(&mut *self.tasks.lock());
        let mut ran = 0;
        for task in &tasks {
            if task.woken.swap(false, Ordering::AcqRel) && task.poll() {
                ran += 1;
            }
        }
        tasks.retain(|task| !task.finished.load(Ordering::Acquire));
        let mut tasks_now = self.tasks.lock();
        tasks.extend(core::mem::take(&mut *tasks_now));
        *tasks_now = tasks;
        ran
    }

    /// Runs tasks forever. A timer tick marks every task woken, because time may
    /// have passed a `sleep` deadline; when nothing is ready the CPU sleeps
    /// until the next interrupt instead of spinning.
    pub fn run(&self) -> ! {
        let mut last_ticks = TICKS.load(Ordering::Relaxed);
        loop {
            let ticks = TICKS.load(Ordering::Relaxed);
            if ticks != last_ticks {
                last_ticks = ticks;
                self.wake_all();
            }
            self.run_ready();
            // Nothing can make progress until time moves: sleep until the timer
            // (or any other interrupt) arrives.
            if TICKS.load(Ordering::Relaxed) == ticks {
                hlt();
            }
        }
    }
}

/// The executor the OS runs its tasks on.
static EXECUTOR: Executor = Executor::new();

/// Adds a future to the global executor.
pub fn spawn(future: impl Future<Output = ()> + 'static) -> Arc<Task> {
    EXECUTOR.spawn(future)
}

/// Hands the CPU to the global executor, forever.
pub fn run() -> ! {
    EXECUTOR.run()
}

/// A future that returns `Pending` once, waking itself, so that the executor
/// gets to poll the other tasks first.
pub struct YieldNow {
    yielded: bool,
}

impl Future for YieldNow {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if self.yielded {
            Poll::Ready(())
        } else {
            self.yielded = true;
            context.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

/// Gives the other tasks a chance to run.
pub fn yield_now() -> YieldNow {
    YieldNow { yielded: false }
}
