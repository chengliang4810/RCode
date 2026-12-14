fn download_release(
    target: &DownloadTarget<'_>,
    signed: bool,
    cancel: &AbortSignal,
    mut progress: impl FnMut(u64, Option<u64>) -> bool,
    verify: impl Fn(&std::path::Path) -> Result<(), String>,
) -> Result<(), String> {
    let Some(origin) = verified_release(target.url, signed, target.sha256, target.size) else {
        return download_with_retry(target, RetryPolicy::DEFAULT, cancel, progress, verify);
    };
    let direct = DownloadTarget { url: origin, ..*target };
    // A custom transport may attach credentials. Keep it on the configured origin.
    if updater_transport().is_none() && !target.part.exists() {
        let _lock = lock_part(target.part)?;
        if !target.part.exists() {
            for prefix in GCODE_MIRRORS {
                if cancel.aborted() { return Err("download cancelled".to_owned()); }
                let url = format!("{prefix}{origin}");
                let candidate = DownloadTarget { url: &url, ..*target };
                let mut stopped = false;
                let result = download_locked(&candidate, |n, total| {
                    stopped = cancel.aborted() || !progress(n, total);
                    !stopped
                }, &verify);
                if result.is_ok() { return Ok(()); }
                // Never combine a failed mirror's partial bytes with the next source.
                match std::fs::remove_file(target.part) {
                    Ok(()) => (),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                    Err(e) => return Err(e.to_string()),
                }
                if stopped || cancel.aborted() { return Err("download cancelled".to_owned()); }
            }
        }
    }
    download_with_retry(&direct, RetryPolicy::DEFAULT, cancel, progress, verify)
}
