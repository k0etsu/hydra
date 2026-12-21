//! Video quality: a height in lines (1080, 720...), and a cap on it that the
//! page sends with every load (its own for a channel, or the default from
//! Settings; 0 for no cap).

/// The best height within the cap, or the smallest there is if all are over.
pub fn pick(heights: impl IntoIterator<Item = u32> + Clone, cap: u32) -> Option<u32> {
    let within = heights.clone().into_iter().filter(|&h| cap == 0 || h <= cap).max();
    within.or_else(|| heights.into_iter().min())
}

/// Height and frame rate from streamlink's name for a Twitch quality:
/// "1080p60", "720p30", "1080p". None for "audio_only", "best" and the like.
pub fn parse_name(name: &str) -> Option<(u32, u32)> {
    let (height, rest) = name.split_once('p')?;
    let fps = rest.chars().take_while(char::is_ascii_digit).collect::<String>();
    Some((height.parse().ok()?, fps.parse().unwrap_or(0)))
}

/// For the menu: each height once, best first.
pub fn sorted(heights: impl IntoIterator<Item = u32>) -> Vec<u32> {
    let mut list: Vec<u32> = heights.into_iter().collect();
    list.sort_unstable_by(|a, b| b.cmp(a));
    list.dedup();
    list
}

/// What mpv's ytdl hook should ask yt-dlp for.
pub fn ytdl_format(cap: u32) -> String {
    if cap == 0 {
        return "bestvideo+bestaudio/best".into();
    }
    format!("bestvideo[height<=?{cap}]+bestaudio/best[height<=?{cap}]/worstvideo+bestaudio/best")
}

/// A bitrate limit standing in for the cap where only bitrates tell the
/// qualities of a playlist apart and they aren't known yet: a YouTube video
/// link that turns out to be live. Between YouTube's usual bitrates.
pub fn assumed_bitrate(cap: u32) -> Option<u64> {
    Some(match cap {
        0 => return None,
        1..=360 => 1_100_000,
        361..=480 => 2_000_000,
        481..=720 => 4_400_000,
        721..=1080 => 9_000_000,
        1081..=1440 => 18_000_000,
        _ => return None,
    })
}

/// The heights in yt-dlp's JSON for a video. Storyboards aren't video.
pub fn from_ytdl(json: &serde_json::Value) -> Vec<u32> {
    let formats = json["formats"].as_array().map(Vec::as_slice).unwrap_or_default();
    sorted(formats.iter().filter(|f| f["vcodec"] != "none").filter_map(|f| f["height"].as_u64()).map(|h| h as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_best_within_the_cap() {
        let offered = [160, 360, 480, 720, 1080];
        assert_eq!(pick(offered, 0), Some(1080));
        assert_eq!(pick(offered, 720), Some(720));
        assert_eq!(pick(offered, 1000), Some(720));
        assert_eq!(pick([1080], 360), Some(1080), "only one quality offered");
        assert_eq!(pick([], 360), None);
    }

    #[test]
    fn reads_quality_names() {
        assert_eq!(parse_name("1080p60"), Some((1080, 60)));
        assert_eq!(parse_name("1080p"), Some((1080, 0)));
        assert_eq!(parse_name("720p60_alt"), Some((720, 60)));
        for other in ["best", "worst", "audio_only", ""] {
            assert_eq!(parse_name(other), None, "{other}");
        }
    }

    #[test]
    fn lists_ytdl_heights_once_without_storyboards() {
        let json = serde_json::json!({ "formats": [
            { "height": 90, "vcodec": "none" }, { "height": null, "vcodec": "none" },
            { "height": 360, "vcodec": "avc1" }, { "height": 1080, "vcodec": "vp9" }, { "height": 1080, "vcodec": "av01" },
        ]});
        assert_eq!(from_ytdl(&json), [1080, 360]);
        assert!(from_ytdl(&serde_json::json!({})).is_empty());
    }
}
