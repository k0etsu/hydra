// Stands in for streamlink in the smoke test (built by app.mjs): answers with
// the JSON in $HYDRA_FAKE_STREAMS/<last part of the link>.json, or that the
// channel is offline if there's no such file.
fn main() {
    let link = std::env::args().find(|a| a.starts_with("http")).expect("no link");
    let name = link.split('?').next().unwrap().rsplit('/').next().unwrap();
    let dir = std::env::var("HYDRA_FAKE_STREAMS").expect("HYDRA_FAKE_STREAMS not set");
    let answer = std::fs::read_to_string(format!("{dir}/{name}.json"))
        .unwrap_or_else(|_| format!(r#"{{"error": "No playable streams found on this URL: {link}"}}"#));
    println!("{answer}");
    std::process::exit(answer.contains("\"error\"") as i32);
}
