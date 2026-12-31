//! `announce phone` — text or call a phone number.
//!
//! Twilio does the work. A text that Twilio refuses (many accounts may not text
//! every country) is an error. Set `ANNOUNCE_MESSAGES_FALLBACK=1` to try Messages
//! on macOS instead; that sends from the owner's own number, so replies do not
//! come back here. Credentials come from the environment and are never printed:
//! `TWILIO_ACCOUNT_SID`, `TWILIO_AUTH_TOKEN` (or `TWILIO_API_KEY` and
//! `TWILIO_API_SECRET`), and optionally `TWILIO_FROM`. `ANNOUNCE_PHONE_TO` is
//! the number used when `--to` is missing.

use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use serde_json::Value;

const USAGE: &str =
    "usage: announce phone --msg|--call [--to <+number>] --text \"<message>\" [--dry-run]";
/// Twilio rejects longer spoken or texted bodies; ours are short alerts.
const MAX_CHARS: usize = 1000;

#[derive(Debug, PartialEq, Clone, Copy)]
enum Mode {
    Msg,
    Call,
}

#[derive(Debug, PartialEq)]
struct Request {
    mode: Mode,
    to: String,
    text: String,
    dry_run: bool,
}

fn parse(args: &[String], default_to: Option<String>) -> Result<Request, String> {
    let (mut mode, mut to, mut text, mut dry_run) = (None, None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--msg" | "--call" => {
                let m = if a == "--msg" { Mode::Msg } else { Mode::Call };
                if mode.is_some_and(|old| old != m) {
                    return Err("choose --msg or --call, not both".into());
                }
                mode = Some(m);
            }
            "--to" => to = Some(it.next().ok_or("--to needs a number")?.clone()),
            "--text" => text = Some(it.next().ok_or("--text needs a message")?.clone()),
            "--dry-run" => dry_run = true,
            other => return Err(format!("unknown option {other:?}\n{USAGE}")),
        }
    }
    let mode = mode.ok_or(USAGE)?;
    let text = text
        .filter(|t| !t.trim().is_empty())
        .ok_or("--text is required")?;
    if text.chars().count() > MAX_CHARS {
        return Err(format!("--text is longer than {MAX_CHARS} characters"));
    }
    let to = to
        .or(default_to)
        .ok_or("no number: pass --to or set ANNOUNCE_PHONE_TO")?;
    Ok(Request {
        mode,
        to: normalize(&to)?,
        text,
        dry_run,
    })
}

/// International format only: `+` and 8 to 15 digits. Spaces, dashes, dots and
/// parentheses are dropped.
fn normalize(raw: &str) -> Result<String, String> {
    let n: String = raw.chars().filter(|c| !" -.()".contains(*c)).collect();
    let ok = n.strip_prefix('+').is_some_and(|d| {
        (8..=15).contains(&d.len()) && !d.starts_with('0') && d.chars().all(|c| c.is_ascii_digit())
    });
    if ok {
        Ok(n)
    } else {
        Err(format!(
            "{raw:?} is not an international number like +15551234567"
        ))
    }
}

/// The spoken script: the message twice, so a late pickup still hears it.
fn twiml(text: &str) -> String {
    let t = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<Response><Pause length=\"1\"/><Say>{t}</Say><Pause length=\"1\"/><Say>{t}</Say></Response>"
    )
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() {
                T[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

struct Twilio {
    base: String,
    auth: String,
    from: Option<String>,
}

impl Twilio {
    fn from_env() -> Result<Twilio, String> {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let sid = get("TWILIO_ACCOUNT_SID").ok_or("TWILIO_ACCOUNT_SID is not set")?;
        let (user, pass) = match (
            get("TWILIO_API_KEY"),
            get("TWILIO_API_SECRET"),
            get("TWILIO_AUTH_TOKEN"),
        ) {
            (_, _, Some(token)) => (sid.clone(), token),
            (Some(key), Some(secret), None) => (key, secret),
            _ => {
                return Err("set TWILIO_AUTH_TOKEN, or TWILIO_API_KEY and TWILIO_API_SECRET".into());
            }
        };
        Ok(Twilio {
            base: format!("https://api.twilio.com/2010-04-01/Accounts/{sid}"),
            auth: format!("Basic {}", base64(format!("{user}:{pass}").as_bytes())),
            from: get("TWILIO_FROM"),
        })
    }

    fn send(&self, path: &str, form: Option<&[(&str, &str)]>) -> Result<Value, String> {
        let url = format!("{}{path}", self.base);
        let req = if form.is_some() {
            ureq::post(&url)
        } else {
            ureq::get(&url)
        }
        .set("Authorization", &self.auth)
        .timeout(Duration::from_secs(30));
        let res = match form {
            Some(f) => req.send_form(f),
            None => req.call(),
        };
        let body = |r: ureq::Response| {
            r.into_string()
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .unwrap_or(Value::Null)
        };
        match res {
            Ok(r) => Ok(body(r)),
            Err(ureq::Error::Status(code, r)) => {
                let b = body(r);
                Err(format!(
                    "Twilio refused (http {code}, error {}): {}",
                    b["code"],
                    b["message"].as_str().unwrap_or("no detail")
                ))
            }
            Err(e) => Err(format!("could not reach Twilio: {e}")),
        }
    }

    fn sender(&self) -> Result<String, String> {
        if let Some(f) = &self.from {
            return Ok(f.clone());
        }
        let v = self.send("/IncomingPhoneNumbers.json", None)?;
        v["incoming_phone_numbers"][0]["phone_number"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| "the Twilio account has no phone number; set TWILIO_FROM".into())
    }

    /// Starts the text or call and follows it to its final state.
    fn deliver(&self, r: &Request) -> Result<String, String> {
        let from = self.sender()?;
        let script = twiml(&r.text);
        let (kind, field, value) = match r.mode {
            Mode::Msg => ("Messages", "Body", r.text.as_str()),
            Mode::Call => ("Calls", "Twiml", script.as_str()),
        };
        let mut v = self.send(
            &format!("/{kind}.json"),
            Some(&[("To", &r.to), ("From", &from), (field, value)]),
        )?;
        let sid = v["sid"].as_str().ok_or("Twilio sent no id")?.to_string();
        // A call is followed while it rings and plays; a text for a few seconds.
        for _ in 0..if r.mode == Mode::Call { 30 } else { 8 } {
            match v["status"].as_str().unwrap_or("") {
                s @ ("completed" | "delivered") => return Ok(s.to_string()),
                s @ ("failed" | "undelivered" | "busy" | "no-answer" | "canceled") => {
                    return Err(format!("{s} (error {})", v["error_code"]));
                }
                _ => sleep(Duration::from_secs(3)),
            }
            v = self.send(&format!("/{kind}/{sid}.json"), None)?;
        }
        Ok(format!(
            "{}, not confirmed",
            v["status"].as_str().unwrap_or("unknown")
        ))
    }
}

/// Hands the text to Messages on this Mac. The number and text are arguments,
/// never part of the script, so nothing in them can run.
fn via_messages(to: &str, text: &str) -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("Messages is only on macOS".into());
    }
    const SCRIPT: &str = "on run argv\ntell application \"Messages\"\nset s to 1st account whose service type = SMS\nsend (item 2 of argv) to participant (item 1 of argv) of s\nend tell\nend run";
    let out = Command::new("osascript")
        .args(["-e", SCRIPT, to, text])
        .output()
        .map_err(|e| format!("osascript: {e}"))?;
    if out.status.success() {
        Ok("handed to Messages, not confirmed".into())
    } else {
        Err(format!(
            "Messages: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

pub fn run(args: &[String]) -> i32 {
    let req = match parse(args, std::env::var("ANNOUNCE_PHONE_TO").ok()) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("announce: {e}");
            return 2;
        }
    };
    if req.dry_run {
        println!(
            "would {} {}: {}",
            if req.mode == Mode::Msg {
                "text"
            } else {
                "call"
            },
            req.to,
            req.text
        );
        return 0;
    }
    let mut result = Twilio::from_env()
        .and_then(|t| t.deliver(&req))
        .map(|s| format!("twilio: {s}"));
    if let (Err(e), Mode::Msg) = (&result, req.mode) {
        if std::env::var("ANNOUNCE_MESSAGES_FALLBACK").as_deref() == Ok("1") {
            eprintln!("announce: twilio: {e}; trying Messages");
            result = via_messages(&req.to, &req.text);
        }
    }
    match result {
        Ok(s) => {
            println!("{s}");
            0
        }
        Err(e) => {
            eprintln!("announce: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_mode_number_and_text() {
        let r = parse(
            &args(&["--call", "--to", "+1 (555) 123-4567", "--text", "hi"]),
            None,
        )
        .unwrap();
        assert_eq!(
            (r.mode, r.to.as_str(), r.text.as_str()),
            (Mode::Call, "+15551234567", "hi")
        );
        let r = parse(
            &args(&["--msg", "--text", "hi"]),
            Some("+15551234567".into()),
        )
        .unwrap();
        assert_eq!(r.mode, Mode::Msg);
    }

    #[test]
    fn refuses_unclear_requests() {
        let to = || Some("+15551234567".to_string());
        assert!(parse(&args(&["--text", "hi"]), to()).is_err());
        assert!(parse(&args(&["--msg", "--call", "--text", "hi"]), to()).is_err());
        assert!(parse(&args(&["--msg", "--text", " "]), to()).is_err());
        assert!(parse(&args(&["--msg", "--text", "hi"]), None).is_err());
        assert!(parse(&args(&["--msg", "--txt", "hi"]), to()).is_err());
    }

    #[test]
    fn numbers_must_be_international() {
        for bad in [
            "5551234567",
            "+0551234567",
            "+1555",
            "+1555123456a",
            "+12345678901234567",
        ] {
            assert!(normalize(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn spoken_text_is_escaped() {
        let t = twiml("a <Dial>& b");
        assert!(t.contains("a &lt;Dial&gt;&amp; b") && !t.contains("<Dial>"));
    }

    #[test]
    fn base64_matches_known_values() {
        for (i, o) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(i.as_bytes()), o);
        }
    }
}
