fn gcode_release_timeout(url: &str) -> Option<std::time::Duration> {
    if GCODE_MIRRORS.iter().any(|prefix| url.strip_prefix(prefix).is_some_and(|v| v.starts_with(GCODE_RELEASE))) {
        Some(std::time::Duration::from_secs(4))
    } else if url.starts_with(GCODE_RELEASE) {
        Some(std::time::Duration::from_secs(20))
    } else {
        None
    }
}

fn gcode_release_redirect(url: &str) -> bool {
    let Some((host, _)) = url.strip_prefix("https://").and_then(|v| v.split_once('/')) else { return false };
    matches!(host, "github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com" | "github-releases.githubusercontent.com")
}
