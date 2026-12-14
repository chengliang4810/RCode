use std::sync::{Arc, atomic::AtomicBool};

#[cfg(windows)]
mod sapi;

#[cfg(all(test, windows))]
pub(crate) fn test_audio() -> Option<Vec<u8>> {
    if !languages().iter().any(|tag| tag == "zh-CN") {
        return None;
    }
    sapi::worker(std::time::Duration::from_secs(10), |_| sapi::sample()).ok()
}

pub fn match_language(languages: &[String], language: &str) -> Option<String> {
    let requested = language.trim().replace('_', "-");
    if requested.is_empty() || requested.eq_ignore_ascii_case("auto") {
        return languages.first().cloned();
    }
    languages
        .iter()
        .find(|tag| tag.eq_ignore_ascii_case(&requested))
        .or_else(|| {
            languages.iter().find(|tag| {
                tag.split('-')
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&requested))
            })
        })
        .cloned()
}

#[cfg(windows)]
pub fn languages() -> Vec<String> {
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };
    static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, tags)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(60)
    {
        return tags.clone();
    }
    match sapi::worker(Duration::from_secs(5), |_| sapi::languages()) {
        Ok(tags) => {
            *cache = Some((Instant::now(), tags.clone()));
            tags
        }
        Err("busy") => cache
            .as_ref()
            .map(|(_, tags)| tags.clone())
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

#[cfg(windows)]
pub fn transcribe_cancelable(
    pcm: &[u8],
    language: &str,
    cancel: Arc<AtomicBool>,
) -> Result<String, &'static str> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err("cancelled");
    }
    if pcm.is_empty()
        || !pcm.len().is_multiple_of(2)
        || pcm.len() > crate::volcengine_voice::ASR_MAX_BYTES
    {
        return Err("invalid_audio");
    }
    let language = match_language(&languages(), language).ok_or("local_unsupported")?;
    let pcm = pcm.to_vec();
    sapi::worker(std::time::Duration::from_secs(60), move |deadline| {
        sapi::recognize(&pcm, &language, deadline, &cancel)
    })
}

#[cfg(not(windows))]
pub fn languages() -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn transcribe_cancelable(
    _: &[u8],
    _: &str,
    _: Arc<AtomicBool>,
) -> Result<String, &'static str> {
    Err("local_unsupported")
}
