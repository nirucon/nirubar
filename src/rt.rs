//! The bar's one D-Bus stack: a single Tokio runtime for the whole process.
//!
//! Every source that talks D-Bus (BlueZ, power profiles, UDisks, MPRIS, the
//! tray host and watcher, calendar reminders) used to build its own
//! current-thread runtime, each with its own driver and blocking pool. Now one
//! current-thread runtime is driven by one thread, `nirubar-rt`, which only
//! waits in the bus sockets and runs the long-lived tasks (the tray host and
//! watcher, the zbus readers). Synchronous callers on their own threads use
//! `handle().block_on`: their futures are polled where they are, while the driver
//! thread delivers socket readiness and timers.
//!
//! Nothing here may block the driver thread: tasks spawned with [`spawn`] must
//! only await, and a blocking call inside one goes through
//! `tokio::task::spawn_blocking`.

use std::future::Future;
use std::sync::OnceLock;
use tokio::runtime::Handle;

static HANDLE: OnceLock<Option<Handle>> = OnceLock::new();

/// The shared runtime, started on first use. `None` only when the runtime or
/// its thread could not be created; callers then behave as without a bus.
pub fn handle() -> Option<&'static Handle> {
    HANDLE
        .get_or_init(|| {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .thread_name("nirubar-block")
                // Only short helpers (starting the tray watcher, a bus
                // address lookup) block, and their threads do not linger.
                .max_blocking_threads(2)
                .thread_keep_alive(std::time::Duration::from_secs(2))
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("nirubar: cannot start the D-Bus runtime: {error}");
                    return None;
                }
            };
            let handle = runtime.handle().clone();
            let started = std::thread::Builder::new()
                .name("nirubar-rt".into())
                .spawn(move || runtime.block_on(std::future::pending::<()>()));
            match started {
                Ok(_) => Some(handle),
                Err(error) => {
                    eprintln!("nirubar: cannot start the D-Bus thread: {error}");
                    None
                }
            }
        })
        .as_ref()
}

/// Run a long-lived task on the shared runtime. False without a runtime.
pub fn spawn<F>(future: F) -> bool
where
    F: Future<Output = ()> + Send + 'static,
{
    match handle() {
        Some(handle) => {
            handle.spawn(future);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    #[test]
    fn threads_share_one_runtime_with_working_timers() {
        let workers: Vec<_> = (0..3)
            .map(|_| {
                std::thread::spawn(|| {
                    super::handle().unwrap().block_on(async {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        true
                    })
                })
            })
            .collect();
        assert!(workers.into_iter().all(|w| w.join().unwrap()));
    }

    #[test]
    fn spawned_tasks_run_without_a_waiting_caller() {
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(super::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx.send(());
        }));
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
    }
}
