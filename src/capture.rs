#[cfg(windows)]
mod windows_etw;

#[cfg(windows)]
pub use windows_etw::{diagnostics, run};
