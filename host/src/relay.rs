//! A Twitch live stream relayed by streamlink to mpv over local HTTP. mpv
//! could read Twitch's playlist itself, but streamlink can do two things it
//! can't: low latency (it fetches the next parts of the stream before
//! they're listed, like Twitch's own player) and skipping ads.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// How long streamlink gets to find the stream and start its server.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// Called when Twitch starts an ad break: its length in seconds, 0 if not
/// known. streamlink leaves the ads out, so the stream stops until it's over.
pub type OnAdBreak = Box<dyn Fn(u32) + Send>;

/// Dropping it stops streamlink.
pub struct Relay {
    child: Child,
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts streamlink for a channel page in the best quality up to `cap`
/// lines (0: no limit). Returns it with the address mpv plays.
pub fn start(url: &str, cap: u32, on_ad_break: OnAdBreak) -> Result<(Relay, String), String> {
    let mut cmd = Command::new("streamlink");
    cmd.args(["--player-external-http", "--player-external-http-interface", "127.0.0.1"])
        // Ends with the stream, rather than waiting for the next viewer.
        .args(["--player-external-http-continuous", "no", "--twitch-low-latency"]);
    if cap > 0 {
        // 720p60 is the most there is of 720p.
        cmd.arg("--stream-sorting-excludes").arg(format!(">{cap}p60"));
    }
    // worst-unfiltered: when every quality is over the cap.
    cmd.arg(url).arg("best,worst-unfiltered");
    // Its messages as they happen, not when a buffer fills up.
    cmd.env("PYTHONUNBUFFERED", "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::streamlink::CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| format!("failed to run streamlink: {e}"))?;
    #[cfg(windows)]
    stop_with_hydra(&child);
    let stdout = child.stdout.take().ok_or("streamlink has no output")?;
    let relay = Relay { child };

    let (found, address) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            match read_line(&line) {
                Some(Message::Address(a)) => {
                    let _ = found.send(a);
                }
                Some(Message::AdBreak(seconds)) => on_ad_break(seconds),
                Some(Message::Problem) => crate::log!("[relay] {line}"),
                None => {}
            }
        }
    });
    let address = address.recv_timeout(START_TIMEOUT).map_err(|_| "streamlink couldn't start the stream".to_string())?;
    Ok((relay, address))
}

#[derive(Debug, PartialEq)]
enum Message {
    Address(String),
    AdBreak(u32),
    /// A warning or error, for the log.
    Problem,
}

fn read_line(line: &str) -> Option<Message> {
    let text = line.trim();
    if let Some(address) = text.strip_prefix("[cli][info]").map(str::trim).filter(|a| a.starts_with("http://127.0.0.1:")) {
        return Some(Message::Address(address.to_string()));
    }
    if let Some(rest) = text.split("Detected advertisement break of ").nth(1) {
        return Some(Message::AdBreak(rest.split(' ').next()?.parse().ok()?));
    }
    if text.contains("Waiting for pre-roll ads to finish") {
        return Some(Message::AdBreak(0));
    }
    let problem = text.contains("][warning]") || text.contains("][error]") || text.starts_with("error:");
    (problem && !text.contains("deprecation")).then_some(Message::Problem)
}

/// Puts streamlink in a job that Windows closes along with Hydra, so it
/// doesn't keep running if Hydra is ended some other way than closing it.
#[cfg(windows)]
fn stop_with_hydra(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::*;

    struct Job(HANDLE);
    // Only ever used to add processes to it.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}
    static JOB: OnceLock<Option<Job>> = OnceLock::new();
    let job = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = std::mem::size_of_val(&limits) as u32;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as _, size).ok()?;
        Some(Job(job))
    });
    if let Some(job) = job {
        if let Err(e) = unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) } {
            crate::log!("[relay] couldn't tie streamlink to Hydra: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_streamlink_says() {
        let read = |line| read_line(line);
        assert_eq!(read("[cli][info]  http://127.0.0.1:55258/"), Some(Message::Address("http://127.0.0.1:55258/".into())));
        assert_eq!(read("[cli][info]  http://192.168.0.2:55258/"), None);
        assert_eq!(read("[plugins.twitch][info] Detected advertisement break of 90 seconds"), Some(Message::AdBreak(90)));
        assert_eq!(read("[plugins.twitch][info] Waiting for pre-roll ads to finish, be patient"), Some(Message::AdBreak(0)));
        assert_eq!(read("[stream.hls][warning] Failed to reload playlist"), Some(Message::Problem));
        assert_eq!(read("[streamlinkdeprecation][warning] The --twitch-disable-ads plugin argument has been disabled"), None);
        assert_eq!(read("[cli][info] Available streams: audio_only, 160p30 (worst), 720p60 (best)"), None);
    }
}
