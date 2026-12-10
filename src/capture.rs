#[cfg(windows)]
mod windows_etw;

#[cfg(windows)]
pub use windows_etw::{
    LoadedImageMapping, Sample, diagnostics, is_active_image_mapping, is_active_process_generation,
    is_active_thread_lifetime, loaded_images_snapshot, process_generation_at, queue_overflow_count,
    refresh_sample_identity, request_stop, run, run_with_samples, token_report,
};
