//! The log file, %APPDATA%\hydra\hydra.log: what a bug report needs, since
//! release builds have no console. Use the `log!` macro.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

static FILE: Mutex<Option<File>> = Mutex::new(None);

/// Past this size the log is set aside (one old one is kept) at startup, and
/// a single run stops writing at five times it.
const ROTATE_AT: u64 = 1_000_000;

pub fn init(dir: &Path) {
    let path = dir.join("hydra.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > ROTATE_AT) {
        let _ = std::fs::rename(&path, dir.join("hydra.old.log"));
    }
    *FILE.lock().unwrap() = OpenOptions::new().create(true).append(true).open(path).ok();
}

pub fn write(message: &str) {
    let message = redact(message);
    eprintln!("{message}");
    let mut file = FILE.lock().unwrap();
    let Some(f) = file.as_mut() else { return };
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let _ = writeln!(
        f,
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {message}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    );
    if f.metadata().is_ok_and(|m| m.len() > ROTATE_AT * 5) {
        *file = None;
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(&format!($($t)*)) };
}

/// Cuts links down to their site, except pages anyone can open: media links
/// carry the viewer's IP address and access tokens, and logs get shared.
fn redact(message: &str) -> String {
    const PAGES: [&str; 4] = ["twitch.tv", "youtube.com", "youtu.be", "github.com"];
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(i) = rest.find("https://").into_iter().chain(rest.find("http://")).min() {
        let start = i + rest[i..].find("://").unwrap() + 3;
        let end = rest[start..].find(|c: char| c.is_whitespace() || "\"'<>)]}".contains(c)).map_or(rest.len(), |n| start + n);
        let host_end = rest[start..end].find(['/', '?', '#']).map_or(end, |n| start + n);
        let host = &rest[start..host_end];
        let page = PAGES.iter().any(|p| host == *p || host.strip_suffix(p).is_some_and(|sub| sub.ends_with('.')));
        out.push_str(&rest[..if page { end } else { host_end }]);
        if !page && host_end < end {
            out.push_str("/…");
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn media_links_lose_everything_but_the_site() {
        let line = r#"open "https://manifest.googlevideo.com/ip/1.2.3.4/x.m3u8?token=a" (and http://a.ttvnw.net/v1/b)"#;
        assert_eq!(redact(line), r#"open "https://manifest.googlevideo.com/…" (and http://a.ttvnw.net/…)"#);
        assert_eq!(redact("https://youtube.com.evil.net/ip/1.2.3.4"), "https://youtube.com.evil.net/…");
    }

    #[test]
    fn pages_and_plain_text_stay() {
        for line in ["https://www.twitch.tv/ludwig is offline", "see https://youtu.be/a?t=1", "no links", "https://"] {
            assert_eq!(redact(line), line);
        }
    }
}
