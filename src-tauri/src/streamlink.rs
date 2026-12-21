//! Resolves a channel/platform pair to something mpv can play: for Twitch, a
//! direct media URL via the `streamlink` CLI, so mpv never has to deal with
//! Twitch's page/iframe/ads; for YouTube, the page URL itself (see below).

use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn channel_url(platform: &str, channel: &str) -> Result<String, String> {
    match platform {
        // A VOD or clip link (see parse in AddStreamBar.vue) as it is.
        "twitch" if channel.starts_with("http") => Ok(channel.to_string()),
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

/// What mpv should load, plus the channel name/title when they're known up
/// front (Twitch, from streamlink). YouTube's arrive later, from mpv's ytdl
/// hook (see mpv::ytdl_metadata).
pub struct Resolved {
    pub url: String,
    pub author: Option<String>,
    pub title: Option<String>,
    /// Live stream (true) or video/VOD (false), when known here; YouTube
    /// video links find out from mpv's ytdl hook instead.
    pub live: Option<bool>,
}

/// Runs `streamlink --json <url> best` and returns the stream URL and its
/// metadata.
pub fn resolve_stream(platform: &str, channel: &str) -> Result<Resolved, String> {
    let url = channel_url(platform, channel)?;

    // streamlink's YouTube plugin breaks whenever YouTube changes things
    // (6.10 reports every live stream as "VOD"), and current YouTube live
    // streams only offer separate video/audio HLS tracks — no single URL to
    // return. mpv's built-in ytdl hook handles both: given the page URL it
    // runs yt-dlp (must be on PATH) and merges the tracks itself.
    if platform == "youtube" {
        if url.trim_end_matches('/').ends_with("/live") {
            return resolve_youtube_live(&url, channel);
        }
        return Ok(Resolved { url, author: None, title: None, live: None });
    }

    let mut cmd = Command::new("streamlink");
    cmd.arg("--json").arg(&url).arg("best");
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

    // With --json, both the result and errors ({"error": "..."}) are a JSON
    // object on stdout.
    let json: Option<serde_json::Value> = serde_json::from_slice(&output.stdout).ok();
    let str_field = |v: &serde_json::Value| v.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    if !output.status.success() {
        let msg = json
            .as_ref()
            .and_then(|j| str_field(&j["error"]))
            .or_else(|| {
                String::from_utf8_lossy(&output.stderr)
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| l.trim().to_string())
            })
            .unwrap_or_else(|| "channel is likely offline".to_string());
        if msg.contains("No playable streams found") {
            return Err(format!("{OFFLINE_PREFIX}{channel} is offline"));
        }
        return Err(format!("streamlink couldn't resolve {channel}: {msg}"));
    }

    let json = json.ok_or_else(|| format!("streamlink returned unreadable output for {channel}"))?;
    let resolved = str_field(&json["url"]).ok_or_else(|| format!("streamlink returned no URL for {channel}"))?;
    Ok(Resolved {
        url: resolved,
        author: str_field(&json["metadata"]["author"]),
        title: str_field(&json["metadata"]["title"]),
        // Only Twitch goes through streamlink: a channel is live, a VOD or
        // clip link (see channel_url) isn't.
        live: Some(!channel.starts_with("http")),
    })
}

/// Whether a channel is live, without opening it. Twitch and YouTube channel
/// pages (@handle or /live) resolve the same way opening them does; a video
/// link (YouTube video, Twitch VOD or clip) isn't a channel, so it's never
/// checked.
pub fn check_live(platform: &str, channel: &str) -> Result<Resolved, String> {
    let video = match platform {
        "youtube" => !channel_url(platform, channel)?.trim_end_matches('/').ends_with("/live"),
        _ => channel.starts_with("http"),
    };
    if video {
        return Err(format!("{channel} is a video, not a channel"));
    }
    resolve_stream(platform, channel)
}

/// A channel's /live page: ask yt-dlp which video is live right now, so an
/// offline channel is reported as offline (and rechecked) instead of mpv
/// failing to open it and the tile reconnecting forever. mpv still gets a
/// plain watch URL and resolves the media itself.
fn resolve_youtube_live(url: &str, channel: &str) -> Result<Resolved, String> {
    let mut cmd = Command::new("yt-dlp");
    cmd.args(["--no-update", "--no-warnings", "--encoding", "utf-8"])
        .args(["--print", "%(id)s\t%(is_live)s\t%(manifest_url)s\t%(uploader)s\t%(title)s"])
        .arg(url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("failed to run yt-dlp (is it installed / on PATH?): {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        // Not live yet also counts as offline: once a stream ends, /live
        // often points at the channel's next *scheduled* stream instead.
        if ["not currently live", "will begin in", "Premieres in"].iter().any(|m| msg.contains(m)) {
            return Err(format!("{OFFLINE_PREFIX}{channel} is offline"));
        }
        return Err(format!("yt-dlp couldn't resolve {channel}: {msg}"));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut fields = stdout.trim().splitn(5, '\t').map(|f| f.trim().to_string());
    let id = fields.next().filter(|f| !f.is_empty()).ok_or_else(|| format!("yt-dlp returned no video for {channel}"))?;
    let non_empty = |f: Option<String>| f.filter(|f| !f.is_empty() && f != "NA");
    let is_live = fields.next().as_deref() == Some("True");
    let manifest = non_empty(fields.next());
    // A live stream's master HLS manifest plays as-is (the same thing mpv's
    // ytdl hook would pick with use_manifests, see gpu_video.rs), which
    // saves running yt-dlp a second time inside mpv: about 3s per tile.
    let url = match manifest {
        Some(m) if is_live => m,
        _ => format!("https://www.youtube.com/watch?v={id}"),
    };
    Ok(Resolved {
        url,
        author: non_empty(fields.next()),
        title: non_empty(fields.next()),
        live: Some(is_live),
    })
}
