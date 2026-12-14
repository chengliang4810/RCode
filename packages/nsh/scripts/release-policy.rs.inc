
fn release_origin(url: &str) -> Option<&str> {
    let origin = GCODE_MIRRORS.iter().find_map(|prefix| url.strip_prefix(prefix)).unwrap_or(url);
    let path = origin.strip_prefix(GCODE_RELEASE)?;
    let filename = if let Some(name) = path.strip_prefix("latest/download/") {
        name
    } else {
        let (tag, name) = path.strip_prefix("download/")?.split_once('/')?;
        if !matches!(tag, "nsh-stable" | "nsh-beta") && !release_version(tag) {
            return None;
        }
        name
    };
    if filename.len() > 255 || !filename.as_bytes().first()?.is_ascii_alphanumeric()
        || !filename.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
    {
        return None;
    }
    Some(origin)
}

fn release_version(tag: &str) -> bool {
    let digits = |number: &str| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    let Some(version) = tag.strip_prefix('v') else { return false };
    let core = match version.split_once("-beta.") {
        Some((core, build)) if digits(build) => core,
        Some(_) => return false,
        None => version,
    };
    core.split('.').count() == 3 && core.split('.').all(digits)
}

fn verified_release<'a>(url: &'a str, signed: bool, hash: &str, size: Option<u64>) -> Option<&'a str> {
    if !signed || hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit())
        || !matches!(size, Some(1..)) {
        return None;
    }
    release_origin(url)
}
