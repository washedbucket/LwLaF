//! The shared Tokio runtime, under Tauri's names.

pub use lwlaf::host::{block_on, spawn_blocking};

/// Starts a future on the shared runtime.
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    lwlaf::host::spawn(future)
}

pub use lwlaf::host::JoinHandle;
