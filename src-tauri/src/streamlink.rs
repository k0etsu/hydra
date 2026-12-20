//! Resolves a channel/platform pair to something mpv can play: for Twitch, a
//! direct media URL via the `streamlink` CLI, so mpv never has to deal with
//! Twitch's page/iframe/ads; for YouTube, the page URL itself (see below).

use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn channel_url(platform: &str, channel: &str) -> Result<String, String> {
    match platform {
        "twitch" => Ok(format!("https://twitch.tv/{channel}")),
        "youtube" => Ok(if channel.starts_with("http") {
            channel.to_string()
        } else {
            let handle = channel.trim_start_matches('@');
            format!("https://www.youtube.com/@{handle}/live")
        }),
        other => Err(format!("unsupported platform: {other}")),
    }
}

/// Prefix of the error returned when the channel simply isn't live, so the
/// frontend can tell "offline" apart from a real failure (see isOffline in
/// useTiles.ts).
pub const OFFLINE_PREFIX: &str = "offline: ";

/// Runs `streamlink --stream-url <url> best` and returns the resolved URL.
pub fn resolve_stream_url(platform: &str, channel: &str) -> Result<String, String> {
    let url = channel_url(platform, channel)?;

    // streamlink's YouTube plugin breaks whenever YouTube changes things
    // (6.10 reports every live stream as "VOD"), and current YouTube live
    // streams only offer separate video/audio HLS tracks — no single URL to
    // return. mpv's built-in ytdl hook handles both: given the page URL it
    // runs yt-dlp (must be on PATH) and merges the tracks itself.
    if platform == "youtube" {
        return Ok(url);
    }

    let mut cmd = Command::new("streamlink");
    cmd.arg("--stream-url").arg(&url).arg("best");
    if platform == "twitch" {
        cmd.arg("--twitch-disable-ads");
        cmd.arg("--twitch-low-latency");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("failed to run streamlink (is it installed / on PATH?): {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let msg = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .or_else(|| stdout.lines().rev().find(|l| !l.trim().is_empty()))
            .unwrap_or("channel is likely offline")
            .trim()
            .to_string();
        if msg.contains("No playable streams found") {
            return Err(format!("{OFFLINE_PREFIX}{channel} is offline"));
        }
        return Err(format!("streamlink couldn't resolve {channel}: {msg}"));
    }

    let resolved = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if resolved.is_empty() {
        return Err(format!("streamlink returned no URL for {channel}"));
    }
    Ok(resolved)
}
