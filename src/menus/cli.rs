//! `nirubar --menu ...`: the small jobs a panel row starts in a process of
//! its own, so a slow step never holds the bar.
//!
//!   memo KEY VALUE         remember a menu choice (`-` forgets it)
//!   copy TEXT              put TEXT on the clipboard
//!   copy-dictation         the newest NIRUDICTATE text on the clipboard
//!   mic-test               record 3 seconds, play them back, say how it sounded
//!   display LAYOUT         laptop, external, mirror or extend
//!   weather-place NAME     show the weather for a place from [weather] places

use std::io::Write;
use std::process::{Command, Stdio};

const USAGE: &str = "Usage: nirubar --menu memo KEY VALUE | copy TEXT | copy-dictation | mic-test | display LAYOUT | weather-place NAME";

pub fn main(args: &[String]) -> i32 {
    let rest = &args[args.len().min(1)..];
    match (args.first().map(String::as_str), rest) {
        (Some("memo"), [key, value]) if valid_key(key) => {
            let value = if value == "-" { "" } else { value.as_str() };
            match super::set_memo(key, value) {
                Ok(()) => 0,
                Err(e) => fail(&format!("cannot remember {key}: {e}")),
            }
        }
        (Some("copy"), [text]) => copy(text),
        (Some("copy-dictation"), []) => {
            let text =
                std::fs::read_to_string(super::extra::dictation_history()).unwrap_or_default();
            match super::extra::last_dictation(&text) {
                Some(last) => copy(&last),
                None => fail("no dictation yet"),
            }
        }
        (Some("mic-test"), []) => mic_test(),
        (Some("display"), _) => super::display::cli(rest),
        (Some("weather-place"), [name]) => weather_place(name),
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn fail(message: &str) -> i32 {
    eprintln!("nirubar: {message}");
    1
}

fn notify(summary: &str, body: &str) {
    let _ = Command::new("notify-send")
        .args(["-a", "NIRUX", "-t", "5000", summary, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The text goes to `xclip` on its standard input, never on a command line.
fn copy(text: &str) -> i32 {
    let child = Command::new("xclip")
        .args(["-selection", "clipboard", "-in"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return fail("copying needs xclip");
    };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(text.as_bytes()).is_err() {
            return fail("xclip did not take the text");
        }
    }
    match child.wait() {
        Ok(s) if s.success() => {
            let shown: String = text.chars().take(60).collect();
            notify("Copied", &shown);
            0
        }
        _ => fail("xclip failed"),
    }
}

/// The parts of `niructl audio mic-test --json` the test reports.
#[derive(Debug, PartialEq)]
pub struct MicTest {
    pub file: Option<String>,
    pub verdict: String,
    pub peak: Option<f64>,
}

pub fn parse_mic_test(text: &str) -> Option<MicTest> {
    let v: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    Some(MicTest {
        file: v.get("file").and_then(|f| f.as_str()).map(str::to_string),
        verdict: v.get("verdict")?.as_str()?.to_string(),
        peak: v.get("peak_dbfs").and_then(|p| p.as_f64()),
    })
}

fn mic_test() -> i32 {
    notify("Microphone test", "Speak now: recording 3 seconds.");
    let Some(out) = super::output(
        "niructl",
        &["audio", "mic-test", "3", "--keep", "--json"],
        20,
        16 * 1024,
    ) else {
        notify(
            "Microphone test failed",
            "niructl audio mic-test did not finish",
        );
        return 1;
    };
    let Some(test) = parse_mic_test(&out) else {
        return fail("niructl audio mic-test gave no answer");
    };
    if let Some(file) = &test.file {
        let player = ["pw-play", "paplay", "aplay"]
            .into_iter()
            .find(|p| super::present(p));
        if let Some(player) = player {
            let _ = Command::new(player)
                .arg(file)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = std::fs::remove_file(file);
    }
    let body = match test.peak {
        Some(peak) => format!("{} (peak {peak:.1} dBFS)", test.verdict),
        None => test.verdict.clone(),
    };
    notify("Microphone test", &body);
    println!("{body}");
    0
}

fn weather_place(name: &str) -> i32 {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        })
        .join("nirubar/config.toml");
    let text = std::fs::read_to_string(config).unwrap_or_default();
    if !super::extra::parse_places(&text)
        .iter()
        .any(|p| p.name == name)
    {
        return fail(&format!("{name} is not in [weather] places"));
    }
    let path = super::extra::place_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::write(&path, name) {
        Ok(()) => 0,
        Err(e) => fail(&format!("cannot save the place: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mic_test_json_parses() {
        let t = parse_mic_test("{\"schema\":1,\"seconds\":3,\"peak_dbfs\":-6.04,\"rms_dbfs\":-30.0,\"clipping\":false,\"verdict\":\"good level\",\"file\":\"/tmp/x.wav\"}\n").unwrap();
        assert_eq!(t.file.as_deref(), Some("/tmp/x.wav"));
        assert_eq!(t.verdict, "good level");
        assert_eq!(t.peak, Some(-6.04));
        let t = parse_mic_test("{\"verdict\":\"too quiet\",\"file\":null}").unwrap();
        assert_eq!(t.file, None);
        assert!(parse_mic_test("Peak: -3 dBFS").is_none());
    }

    #[test]
    fn memo_keys_are_plain_words() {
        assert!(valid_key("brightness-display"));
        assert!(!valid_key("../x"));
        assert!(!valid_key(""));
        assert_eq!(main(&["memo".into(), "../x".into(), "1".into()]), 2);
        assert_eq!(main(&["nonsense".into()]), 2);
    }
}
