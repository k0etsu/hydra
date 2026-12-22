// Stands in for streamlink in the smoke test (built by app.mjs): answers with
// the JSON in $HYDRA_FAKE_STREAMS/<last part of the link>.json, or that the
// channel is offline if there's no such file. As a relay
// (--player-external-http), it gives the "best" stream's URL as its own, and
// says there's an ad break if the JSON has "adBreak" (seconds).
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let link = args.iter().find(|a| a.starts_with("http")).expect("no link");
    let name = link.split('?').next().unwrap().rsplit('/').next().unwrap();
    let dir = std::env::var("HYDRA_FAKE_STREAMS").expect("HYDRA_FAKE_STREAMS not set");
    let answer = std::fs::read_to_string(format!("{dir}/{name}.json"))
        .unwrap_or_else(|_| format!(r#"{{"error": "No playable streams found on this URL: {link}"}}"#));
    let failed = answer.contains("\"error\"");
    if !args.iter().any(|a| a == "--player-external-http") {
        println!("{answer}");
        std::process::exit(failed as i32);
    }
    if failed {
        println!("error: No playable streams found on this URL: {link}");
        std::process::exit(1);
    }
    let field = |key: &str| {
        let rest = &answer[answer.find(&format!("\"{key}\""))? + key.len() + 2..];
        let rest = rest.trim_start_matches([':', ' ']);
        Some(rest.split(['"', ',', '}']).find(|s| !s.trim().is_empty())?.trim().to_string())
    };
    let best = answer.find("\"best\"").map(|i| &answer[i..]).expect("no best stream");
    let url = best.split("\"url\"").nth(1).and_then(|r| r.split('"').nth(1)).expect("no url");
    println!("[cli][info] Available streams: best");
    println!("[cli][info] Starting server, access with one of:");
    println!("[cli][info]  {url}");
    if let Some(seconds) = field("adBreak") {
        std::thread::sleep(std::time::Duration::from_secs(1));
        println!("[plugins.twitch][info] Detected advertisement break of {seconds} seconds");
    }
    std::thread::sleep(std::time::Duration::from_secs(3600));
}
