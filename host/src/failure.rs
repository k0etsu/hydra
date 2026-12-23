//! Turns what streamlink, yt-dlp and mpv say when a stream won't load into
//! something the tile can show, and decides whether trying again can help.
//! Sent to the page as a string with one of these prefixes (failure.ts).

/// The channel simply isn't live: rechecked every minute.
pub const OFFLINE: &str = "offline: ";
/// A scheduled live stream or premiere that hasn't started: rechecked every
/// minute too. The reason after it says when it starts.
pub const SCHEDULED: &str = "scheduled: ";
/// Trying again won't help.
pub const FATAL: &str = "fatal: ";
/// Worth trying again. The reason after it may be empty.
pub const RETRY: &str = "retry: ";

/// (what the error contains, what to show, whether trying again is pointless)
const KNOWN: &[(&str, &str, bool)] = &[
    ("confirm your age", "Age-restricted: YouTube wants you to sign in", true),
    ("inappropriate for some users", "Age-restricted: YouTube wants you to sign in", true),
    ("not a bot", "YouTube wants this connection to sign in", false),
    ("Private video", "This video is private", true),
    ("private video", "This video is private", true),
    ("members-only", "For channel members only", true),
    ("Join this channel", "For channel members only", true),
    ("available to this channel's members", "For channel members only", true),
    ("vod_manifest_restricted", "For subscribers only", true),
    ("in your country", "Not available in your country", true),
    ("Video unavailable", "This video isn't available", true),
    ("video is not available", "This video isn't available", true),
    ("has been removed", "This video isn't available", true),
    ("no longer available", "This video isn't available", true),
    ("failed to run streamlink", "Hydra's streamlink is missing. Extract Hydra again.", true),
    ("failed to run yt-dlp", "Hydra's yt-dlp is missing. Extract Hydra again.", true),
    ("getaddrinfo failed", "No connection", false),
    ("NameResolutionError", "No connection", false),
    ("Failed to resolve", "No connection", false),
];

/// For the page. Anything already prefixed stays as it is.
pub fn describe(error: &str) -> String {
    if [OFFLINE, SCHEDULED, FATAL, RETRY].iter().any(|p| error.starts_with(p)) {
        return error.to_string();
    }
    if let Some(when) = not_started(error) {
        return format!("{SCHEDULED}{when}");
    }
    match KNOWN.iter().find(|(text, ..)| error.contains(text)) {
        Some((_, message, true)) => format!("{FATAL}{message}"),
        Some((_, message, false)) => format!("{RETRY}{message}"),
        None => RETRY.to_string(),
    }
}

/// When yt-dlp says a video's live stream or premiere starts: "This live
/// event will begin in 19 minutes." or "Premieres in 2 hours".
fn not_started(error: &str) -> Option<String> {
    let (at, says) = [("will begin in ", "Starts in "), ("Premieres in ", "Premieres in ")]
        .into_iter()
        .find_map(|(text, says)| error.find(text).map(|i| (i + text.len(), says)))?;
    let when = error[at..].split(['.', '\n']).next()?.trim();
    (!when.is_empty()).then(|| format!("{says}{when}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_errors_are_explained() {
        let age = "ERROR: [youtube] 6wQmK1-BjJ8: Sign in to confirm your age. Use --cookies-from-browser";
        assert_eq!(describe(age), "fatal: Age-restricted: YouTube wants you to sign in");
        assert_eq!(describe("streamlink couldn't resolve x: getaddrinfo failed"), "retry: No connection");
    }

    #[test]
    fn scheduled_streams_wait() {
        let scheduled = "ytdl_hook: ERROR: [youtube] Ih6RAX_TftY: This live event will begin in 19 minutes.\n";
        assert_eq!(describe(scheduled), "scheduled: Starts in 19 minutes");
        assert_eq!(describe("ERROR: [youtube] abc: Premieres in 2 hours"), "scheduled: Premieres in 2 hours");
        assert_eq!(describe("This live event will begin in a few moments."), "scheduled: Starts in a few moments");
        assert_eq!(describe("will begin in "), "retry: ");
    }

    #[test]
    fn unknown_errors_are_retried() {
        assert_eq!(describe("something odd"), "retry: ");
        assert_eq!(describe("offline: x is offline"), "offline: x is offline");
    }
}
