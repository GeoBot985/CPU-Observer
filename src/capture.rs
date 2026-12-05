#[cfg(windows)]
mod windows_etw;

#[cfg(windows)]
pub use windows_etw::{
    LoadedImageMapping, Sample, diagnostics, loaded_images_snapshot, queue_overflow_count,
    request_stop, run, run_with_samples, token_report,
};
