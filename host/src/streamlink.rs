//! Resolves a channel/platform pair to something mpv can play: for a Twitch
//! channel, streamlink relaying its stream (relay.rs); for a Twitch video,
//! the media URL from streamlink; for YouTube, see below.

use std::process::Command;

use crate::failure::{FATAL, OFFLINE};
use crate::quality;
use crate::relay::{self, OnAdBreak, Relay};

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Only a Twitch name, a YouTube handle, or a link to the platform's own site
/// gets as far as streamlink or yt-dlp, which would fetch any page they're
/// given. Links on this PC are the smoke test's videos.
pub fn channel_url(platform: &str, channel: &str) -> Result<String, String> {
    let (hosts, what): (&[&str], _) = match platform {
        "twitch" => (&["twitch.tv", "www.twitch.tv", "m.twitch.tv", "clips.twitch.tv"], "Twitch"),
        "youtube" => (&["youtube.com", "www.youtube.com", "m.youtube.com", "youtu.be"], "YouTube"),
        other => return Err(format!("unsupported platform: {other}")),
    };
    if channel.starts_with("http") {
        return match link_host(channel) {
            Some(host) if hosts.contains(&host.as_str()) || host == "127.0.0.1" => Ok(channel.to_string()),
            _ => Err(format!("{FATAL}Not a {what} link")),
        };
    }
    if platform == "twitch" {
        let name = channel.len() <= 25 && !channel.is_empty() && channel.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        return if name { Ok(format!("https://twitch.tv/{channel}")) } else { Err(format!("{FATAL}Not a Twitch name")) };
    }
    let handle = channel.trim_start_matches('@');
    if handle.is_empty() || handle.chars().any(|c| c.is_whitespace() || c.is_control() || "/\\?#%&:".contains(c)) {
        return Err(format!("{FATAL}Not a YouTube handle"));
    }
    Ok(format!("https://www.youtube.com/@{handle}/live"))
}

/// "https://www.twitch.tv/videos/1" -> "www.twitch.tv". None for anything
/// that isn't a plain http(s) link, such as one with a user name before the
/// host.
fn link_host(link: &str) -> Option<String> {
    let rest = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://"))?;
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if authority.contains(['@', '\\']) {
        return None;
    }
    Some(authority.split(':').next()?.to_ascii_lowercase())
}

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
    /// When a live stream began, in seconds since 1970, when known here.
    pub started: Option<f64>,
    /// The heights on offer, best first, when known here.
    pub qualities: Vec<u32>,
    /// For a playlist with several qualities: the bitrate of the one to play.
    pub bitrate: Option<u64>,
    /// What serves `url`, for as long as it plays.
    pub relay: Option<Relay>,
    /// A YouTube channel's live stream: its video, for its chat.
    pub video_id: Option<String>,
}

/// Finds what to play for a channel or link, in the best quality up to `cap`
/// lines (0: no limit), with streamlink or yt-dlp. With `on_ad_break`, a
/// Twitch channel plays through a relay, which says when ads start.
pub fn resolve_stream(platform: &str, channel: &str, cap: u32, on_ad_break: Option<OnAdBreak>) -> Result<Resolved, String> {
    let url = channel_url(platform, channel)?;

    // streamlink's YouTube plugin breaks whenever YouTube changes things
    // (6.10 reports every live stream as "VOD"), and current YouTube live
    // streams only offer separate video/audio HLS tracks — no single URL to
    // return. mpv's built-in ytdl hook handles both: given the page URL it
    // runs yt-dlp (must be on PATH) and merges the tracks itself.
    if platform == "youtube" {
        if url.trim_end_matches('/').ends_with("/live") {
            return resolve_youtube_live(&url, channel, cap);
        }
        return Ok(Resolved {
            url,
            author: None,
            title: None,
            live: None,
            started: None,
            qualities: Vec::new(),
            bitrate: quality::assumed_bitrate(cap),
            relay: None,
            video_id: None,
        });
    }

    // Started alongside the lookup below, which still finds out whether the
    // channel is live, its name, title and qualities.
    let relay = on_ad_break
        .filter(|_| !channel.starts_with("http"))
        .map(|on_ad_break| {
            let url = url.clone();
            std::thread::spawn(move || relay::start(&url, cap, on_ad_break))
        });

    let mut cmd = Command::new("streamlink");
    cmd.arg("--json").arg(&url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("failed to run streamlink (is it installed / on PATH?): {e}"))?;

    let mut resolved = parse_streamlink(channel, cap, output.status.success(), &output.stdout, &output.stderr)?;
    if let Some(relay) = relay {
        let (relay, address) = relay.join().map_err(|_| "streamlink's relay failed".to_string())??;
        resolved.url = address;
        resolved.relay = Some(relay);
    }
    Ok(resolved)
}

/// With --json, both the result and errors ({"error": "..."}) are a JSON
/// object on stdout.
fn parse_streamlink(channel: &str, cap: u32, success: bool, stdout: &[u8], stderr: &[u8]) -> Result<Resolved, String> {
    let json: Option<serde_json::Value> = serde_json::from_slice(stdout).ok();
    let str_field = |v: &serde_json::Value| v.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    if !success {
        let msg = json
            .as_ref()
            .and_then(|j| str_field(&j["error"]))
            .or_else(|| {
                String::from_utf8_lossy(stderr)
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .map(|l| l.trim().to_string())
            })
            .unwrap_or_else(|| "channel is likely offline".to_string());
        if msg.contains("No playable streams found") {
            if channel.starts_with("http") {
                return Err(format!("{FATAL}This video isn't available"));
            }
            return Err(format!("{OFFLINE}{channel} is offline"));
        }
        return Err(format!("streamlink couldn't resolve {channel}: {msg}"));
    }

    let json = json.ok_or_else(|| format!("streamlink returned unreadable output for {channel}"))?;
    // Every quality by name ("1080p60"), plus "best" for channels whose names
    // say nothing.
    let streams = json["streams"].as_object().cloned().unwrap_or_default();
    let heights = quality::sorted(streams.keys().filter_map(|name| quality::parse_name(name)).map(|(height, _)| height));
    let chosen = quality::pick(heights.iter().copied(), cap).and_then(|height| {
        let of_height = streams.iter().filter_map(|(name, s)| Some((quality::parse_name(name)?, s)));
        of_height.filter(|((h, _), _)| *h == height).max_by_key(|((_, fps), _)| *fps).map(|(_, s)| s)
    });
    let url = chosen.or_else(|| streams.get("best")).and_then(|s| str_field(&s["url"]));
    Ok(Resolved {
        url: url.ok_or_else(|| format!("streamlink returned no URL for {channel}"))?,
        author: str_field(&json["metadata"]["author"]),
        title: str_field(&json["metadata"]["title"]),
        // Only Twitch goes through streamlink: a channel is live, a VOD or
        // clip link (see channel_url) isn't.
        live: Some(!channel.starts_with("http")),
        started: None,
        qualities: heights,
        bitrate: None,
        relay: None,
        video_id: None,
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
    resolve_stream(platform, channel, 0, None)
}

/// What YouTube says about a video whose live stream or premiere hasn't
/// started (failure::SCHEDULED). mpv can't open it until then, so its tile
/// would know nothing else. starts: seconds since 1970.
pub fn upcoming_video(link: &str) -> Result<serde_json::Value, String> {
    let url = channel_url("youtube", link)?;
    let print = "%(live_status)s\t%(uploader)s\t%(channel_url)s\t%(thumbnail)s\t%(release_timestamp)s\t%(title)s";
    let output = yt_dlp(&["--skip-download", "--ignore-no-formats-error", "--print", print], &url)?;
    parse_upcoming(&output).ok_or_else(|| format!("yt-dlp knew nothing about {link}"))
}

/// What an offline YouTube channel's tile can show: its next scheduled
/// stream, which its /live page leads to, or else its avatar.
pub fn youtube_offline(channel: &str) -> Result<serde_json::Value, String> {
    let live = channel_url("youtube", channel)?;
    if let Some(next) = upcoming_video(&live).ok().filter(|next| next["upcoming"] == true) {
        return Ok(next);
    }
    let page = live.trim_end_matches('/').trim_end_matches("/live").to_string();
    let output = yt_dlp(&["--flat-playlist", "--playlist-items", "0", "-J"], &page)?;
    parse_channel_page(&output).ok_or_else(|| format!("yt-dlp knew nothing about {channel}"))
}

fn yt_dlp(args: &[&str], url: &str) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("yt-dlp");
    cmd.args(["--no-update", "--no-warnings", "--encoding", "utf-8"]).args(args).arg(url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().map_err(|e| format!("failed to run yt-dlp (is it installed / on PATH?): {e}"))?;
    Ok(output.stdout)
}

/// A channel page's name and avatar (yt-dlp -J).
fn parse_channel_page(json: &[u8]) -> Option<serde_json::Value> {
    let page: serde_json::Value = serde_json::from_slice(json).ok()?;
    let author = page["channel"].as_str().or(page["uploader"].as_str())?;
    let avatar = page["thumbnails"].as_array()?.iter().find(|t| t["id"] == "avatar_uncropped").and_then(|t| t["url"].as_str());
    Some(serde_json::json!({ "author": author, "avatar": avatar }))
}

fn parse_upcoming(stdout: &[u8]) -> Option<serde_json::Value> {
    let stdout = String::from_utf8_lossy(stdout);
    let mut fields = stdout.trim().splitn(6, '\t').map(|f| Some(f.trim()).filter(|f| !f.is_empty() && *f != "NA"));
    let mut next = || fields.next().flatten();
    let upcoming = next() == Some("is_upcoming");
    let (author, channel_url, thumbnail) = (next(), next(), next());
    let starts = next().and_then(|s| s.parse::<f64>().ok());
    let title = next();
    author.is_some().then(|| {
        serde_json::json!({
            "upcoming": upcoming,
            "author": author,
            "channelUrl": channel_url,
            "thumbnail": thumbnail,
            "starts": starts,
            "title": title,
        })
    })
}

/// A channel's /live page: ask yt-dlp which video is live right now, so an
/// offline channel is reported as offline (and rechecked) instead of mpv
/// failing to open it and the tile reconnecting forever. mpv still gets a
/// plain watch URL and resolves the media itself.
fn resolve_youtube_live(url: &str, channel: &str, cap: u32) -> Result<Resolved, String> {
    let mut cmd = Command::new("yt-dlp");
    cmd.args(["--no-update", "--no-warnings", "--encoding", "utf-8"])
        .args(["--print", "%(id)s\t%(is_live)s\t%(manifest_url)s\t%(formats.:.{height,tbr})j\t%(release_timestamp)s\t%(uploader)s\t%(title)s"])
        .arg(url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("failed to run yt-dlp (is it installed / on PATH?): {e}"))?;
    parse_youtube_live(channel, cap, output.status.success(), &output.stdout, &output.stderr)
}

/// Reads the tab-separated line resolve_youtube_live asks yt-dlp to print.
fn parse_youtube_live(channel: &str, cap: u32, success: bool, stdout: &[u8], stderr: &[u8]) -> Result<Resolved, String> {
    if !success {
        let stderr = String::from_utf8_lossy(stderr);
        let msg = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        // Not live yet also counts as offline: once a stream ends, /live
        // often points at the channel's next *scheduled* stream instead.
        if ["not currently live", "will begin in", "Premieres in"].iter().any(|m| msg.contains(m)) {
            return Err(format!("{OFFLINE}{channel} is offline"));
        }
        return Err(format!("yt-dlp couldn't resolve {channel}: {msg}"));
    }
    let stdout = String::from_utf8_lossy(stdout);
    let mut fields = stdout.trim().splitn(7, '\t').map(|f| f.trim().to_string());
    let id = fields.next().filter(|f| !f.is_empty()).ok_or_else(|| format!("yt-dlp returned no video for {channel}"))?;
    let non_empty = |f: Option<String>| f.filter(|f| !f.is_empty() && f != "NA");
    let is_live = fields.next().as_deref() == Some("True");
    let manifest = non_empty(fields.next());
    // The qualities in that manifest, which mpv tells apart by bitrate.
    let formats: Vec<serde_json::Value> = fields.next().and_then(|f| serde_json::from_str(&f).ok()).unwrap_or_default();
    let formats: Vec<(u32, f64)> =
        formats.iter().filter_map(|f| Some((f["height"].as_u64()? as u32, f["tbr"].as_f64()?))).collect();
    let started = non_empty(fields.next()).and_then(|s| s.parse().ok()).filter(|_| is_live);
    let height = quality::pick(formats.iter().map(|f| f.0), cap);
    let kbps = formats.iter().filter(|f| Some(f.0) == height).map(|f| f.1).fold(0.0, f64::max);
    // A live stream's master HLS manifest plays as-is (the same thing mpv's
    // ytdl hook would pick with use_manifests, see player.rs), which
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
        started,
        qualities: quality::sorted(formats.iter().map(|f| f.0)),
        // A little over, as the manifest's own figure isn't rounded.
        bitrate: (kbps > 0.0).then_some((kbps * 1000.0) as u64 + 1000),
        relay: None,
        video_id: Some(id),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(r: Result<Resolved, String>) -> String {
        r.err().expect("should fail")
    }

    #[test]
    fn channel_urls() {
        let url = |p, c| channel_url(p, c).unwrap();
        assert_eq!(url("twitch", "ludwig"), "https://twitch.tv/ludwig");
        assert_eq!(url("twitch", "https://www.twitch.tv/videos/1"), "https://www.twitch.tv/videos/1");
        assert_eq!(url("youtube", "@ludwig"), "https://www.youtube.com/@ludwig/live");
        assert_eq!(url("youtube", "https://youtu.be/abc"), "https://youtu.be/abc");
        assert!(channel_url("kick", "x").is_err());
    }

    #[test]
    fn only_twitch_and_youtube_get_through() {
        assert_eq!(channel_url("twitch", "https://clips.twitch.tv/Abc").unwrap(), "https://clips.twitch.tv/Abc");
        assert_eq!(channel_url("youtube", "https://www.youtube.com/@x/live").unwrap(), "https://www.youtube.com/@x/live");
        assert_eq!(channel_url("youtube", "@ホロライブ").unwrap(), "https://www.youtube.com/@ホロライブ/live");
        assert!(channel_url("youtube", "http://127.0.0.1:8080/video.mkv").is_ok());
        for (platform, channel) in [
            ("twitch", "https://example.com/"),
            ("twitch", "https://www.twitch.tv.example.com/x"),
            ("twitch", "https://www.twitch.tv@example.com/x"),
            ("youtube", "https://www.twitch.tv/x"),
            ("youtube", "file:///C:/x"),
            ("twitch", "https://youtu.be/abc"),
            ("twitch", "x/../y"),
            ("twitch", "--help"),
            ("twitch", ""),
            ("youtube", "@a/b"),
            ("youtube", "@"),
        ] {
            assert!(channel_url(platform, channel).unwrap_err().starts_with(FATAL), "{platform} {channel}");
        }
    }

    #[test]
    fn videos_are_not_checked_for_being_live() {
        for (platform, link) in [
            ("youtube", "https://www.youtube.com/watch?v=abc"),
            ("twitch", "https://www.twitch.tv/videos/1"),
        ] {
            assert!(err(check_live(platform, link)).contains("is a video"));
        }
    }

    #[test]
    fn streamlink_result() {
        let out = br#"{"streams": {"audio_only": {"url": "https://x/audio"}, "best": {"url": "https://x/source"},
            "1080p60": {"url": "https://x/source"}, "720p30": {"url": "https://x/slow"}, "720p60": {"url": "https://x/a.m3u8"}},
            "metadata": {"author": "Ludwig", "title": " hi "}}"#;
        let r = parse_streamlink("ludwig", 720, true, out, b"").unwrap();
        assert_eq!(r.url, "https://x/a.m3u8");
        assert_eq!(r.author.as_deref(), Some("Ludwig"));
        assert_eq!(r.title.as_deref(), Some("hi"));
        assert_eq!(r.live, Some(true));
        assert_eq!(r.qualities, [1080, 720]);
        let vod = parse_streamlink("https://www.twitch.tv/videos/1", 0, true, out, b"").unwrap();
        assert_eq!(vod.live, Some(false));
        assert_eq!(vod.url, "https://x/source");
        let unnamed = br#"{"streams": {"best": {"url": "https://x/live"}}}"#;
        assert_eq!(parse_streamlink("x", 360, true, unnamed, b"").unwrap().url, "https://x/live");
    }

    #[test]
    fn streamlink_errors() {
        let offline = br#"{"error": "No playable streams found on this URL: https://twitch.tv/x"}"#;
        assert_eq!(err(parse_streamlink("x", 0, false, offline, b"")), "offline: x is offline");
        let gone = err(parse_streamlink("https://www.twitch.tv/videos/1", 0, false, offline, b""));
        assert_eq!(gone, "fatal: This video isn't available");
        let other = err(parse_streamlink("x", 0, false, b"not json", b"first\nUnable to open URL\n\n"));
        assert_eq!(other, "streamlink couldn't resolve x: Unable to open URL");
        assert!(err(parse_streamlink("x", 0, true, b"{}", b"")).contains("no URL"));
        assert!(err(parse_streamlink("x", 0, true, b"oops", b"")).contains("unreadable"));
    }

    #[test]
    fn upcoming_video_details() {
        let out = "is_upcoming\thololive  - VTuber Group\thttps://www.youtube.com/channel/UC1\thttps://i.ytimg.com/vi/a/maxresdefault.jpg\t1798704000\tAR#\ttab\n";
        assert_eq!(
            parse_upcoming(out.as_bytes()).unwrap(),
            serde_json::json!({
                "upcoming": true,
                "author": "hololive  - VTuber Group",
                "channelUrl": "https://www.youtube.com/channel/UC1",
                "thumbnail": "https://i.ytimg.com/vi/a/maxresdefault.jpg",
                "starts": 1798704000.0,
                "title": "AR#\ttab",
            })
        );
        let unknown = parse_upcoming(b"was_live\tName\tNA\tNA\tNA\tTitle").unwrap();
        assert_eq!(unknown["upcoming"], false);
        assert_eq!(unknown["thumbnail"], serde_json::Value::Null);
        assert_eq!(unknown["starts"], serde_json::Value::Null);
        assert_eq!(parse_upcoming(b""), None);
    }

    #[test]
    fn channel_page_details() {
        let page = br#"{"channel": "Ina", "thumbnails": [{"id": "0", "url": "https://yt3/banner"}, {"id": "avatar_uncropped", "url": "https://yt3/avatar"}]}"#;
        assert_eq!(parse_channel_page(page).unwrap(), serde_json::json!({ "author": "Ina", "avatar": "https://yt3/avatar" }));
        assert_eq!(parse_channel_page(br#"{"uploader": "Ina", "thumbnails": []}"#).unwrap()["avatar"], serde_json::Value::Null);
        assert_eq!(parse_channel_page(b"not json"), None);
    }

    #[test]
    fn youtube_live_result() {
        let live = parse_youtube_live("@x", 720, true, "id1\tTrue\thttps://m/hls\t[{\"height\": 720, \"tbr\": 2447.97}, {\"height\": 1080, \"tbr\": 4561.1}, {\"height\": null, \"tbr\": null}]\t1797970000\tName\tA\tB 🎄\n".as_bytes(), b"").unwrap();
        assert_eq!(live.url, "https://m/hls");
        assert_eq!(live.live, Some(true));
        assert_eq!(live.started, Some(1_797_970_000.0));
        assert_eq!(live.qualities, [1080, 720]);
        assert_eq!(live.bitrate, Some(2_448_970));
        assert_eq!(live.title.as_deref(), Some("A\tB 🎄"));
        let other = parse_youtube_live("@x", 720, true, b"id1\tFalse\tNA\tNA\t1797970000\tNA\tTitle", b"").unwrap();
        assert_eq!(other.url, "https://www.youtube.com/watch?v=id1");
        assert_eq!(other.video_id.as_deref(), Some("id1"));
        assert_eq!(other.live, Some(false));
        assert_eq!(other.started, None, "only a live stream's start counts");
        assert_eq!(other.author, None);
        assert!(err(parse_youtube_live("@x", 720, true, b"", b"")).contains("no video"));
    }

    #[test]
    fn youtube_offline() {
        for msg in [
            "ERROR: [youtube:tab] @x: The channel is not currently live",
            "ERROR: [youtube] id: This live event will begin in 3 hours.",
            "ERROR: [youtube] id: Premieres in 2 days",
        ] {
            assert_eq!(err(parse_youtube_live("@x", 720, false, b"", msg.as_bytes())), "offline: @x is offline");
        }
        assert!(!err(parse_youtube_live("@x", 720, false, b"", b"ERROR: Sign in")).starts_with(OFFLINE));
    }
}
