// === SIGIL ===============================================
// File:      src/main.rs
// Purpose:   Deterministic thread-chronicle extractor: reads a Claude session
//            transcript (JSONL), keeps only Odin's words and Claude's visible
//            replies, redacts secrets, and appends new messages to a daily
//            Markdown file. No model tokens are spent when it runs.
// Author:    ORCHESTRANT-A10 "Mender of Tongues" (Claude, Cowork, Sonnet 5.5)
// Operator:  Odin Nash
// Created:   2026-10-02   Version: 0.1.0
// Design:    Huginn (Odin Huginn) - thread-chronicle skill; Claude adaptation by A10
// Language:  Rust
// Tags:      #order-of-sonata #thread-chronicle #deterministic
// Mend:      3-attempt self-healing protocol applies (transcript discovery)
// ===========================================================

use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, SecondsFormat, Utc};
use chrono_tz::Tz;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

struct Config {
    transcript: Option<PathBuf>,
    out: PathBuf,
    tz: Tz,
    every: Option<u64>,
    verbose: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Msg {
    ts: DateTime<Utc>,
    role: &'static str, // "Odin" | "Claude"
    text: String,
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("chronicle: {e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = fs::create_dir_all(&cfg.out) {
        eprintln!("chronicle: cannot create {}: {e}", cfg.out.display());
        std::process::exit(2);
    }
    match cfg.every {
        None => {
            if let Err(e) = run_with_mend(&cfg) {
                eprintln!("chronicle: FAILED after 3 attempts: {e}");
                std::process::exit(1);
            }
        }
        Some(secs) => loop {
            if let Err(e) = run_with_mend(&cfg) {
                log(&cfg, &format!("FAILED after 3 attempts: {e}"));
            }
            std::thread::sleep(Duration::from_secs(secs));
        },
    }
}

fn parse_args() -> Result<Config, String> {
    let mut transcript = None;
    let mut out = PathBuf::from("/mnt/user-data/outputs/thread-chronicle");
    let mut tz: Tz = "America/Los_Angeles".parse().unwrap();
    let mut every = None;
    let mut verbose = false;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--transcript" => transcript = Some(PathBuf::from(it.next().ok_or("--transcript needs a path")?)),
            "--out" => out = PathBuf::from(it.next().ok_or("--out needs a directory")?),
            "--tz" => {
                let n = it.next().ok_or("--tz needs a name")?;
                tz = n.parse().map_err(|_| format!("unknown timezone {n}"))?;
            }
            "--every" => {
                let n = it.next().ok_or("--every needs seconds")?;
                every = Some(n.parse::<u64>().map_err(|_| "--every needs a number of seconds")?);
            }
            "--verbose" => verbose = true,
            "--help" | "-h" => {
                println!("chronicle [--transcript FILE] [--out DIR] [--tz ZONE] [--every SECONDS] [--verbose]\n\
                          One run appends new messages to <DIR>/<YYYY-MM-DD>-claude.md. --every loops forever.");
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Config { transcript, out, tz, every, verbose })
}

// ---------------------------------------------------------------- logging

fn log(cfg: &Config, line: &str) {
    let now = Utc::now().with_timezone(&cfg.tz).format("%Y-%m-%d %H:%M:%S");
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(cfg.out.join(".chronicle.log")) {
        let _ = writeln!(f, "[{now}] {line}");
    }
    if cfg.verbose {
        eprintln!("{line}");
    }
}

// ---------------------------------------------------------------- Mend: three attempts

fn newest_jsonl(root: &Path) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    let dirs = fs::read_dir(root).ok()?;
    for d in dirs.flatten() {
        let p = d.path();
        if !p.is_dir() {
            continue;
        }
        if let Ok(files) = fs::read_dir(&p) {
            for f in files.flatten() {
                let fp = f.path();
                if fp.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    if let Ok(m) = fp.metadata().and_then(|m| m.modified()) {
                        if best.as_ref().map_or(true, |(t, _)| m > *t) {
                            best = Some((m, fp));
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

fn run_with_mend(cfg: &Config) -> Result<(), String> {
    let mut reasons: Vec<String> = Vec::new();
    for attempt in 1..=3 {
        let candidate: Option<PathBuf> = match attempt {
            1 => cfg.transcript.clone().or_else(|| {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
                newest_jsonl(&Path::new(&home).join(".claude/projects"))
            }),
            2 => {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
                newest_jsonl(&Path::new(&home).join(".claude/projects"))
            }
            _ => newest_jsonl(Path::new("/root/.claude/projects")),
        };
        let Some(path) = candidate else {
            let r = format!("attempt {attempt}: no transcript found");
            log(cfg, &r);
            reasons.push(r);
            continue;
        };
        match run_once(cfg, &path) {
            Ok(n) => {
                if attempt > 1 {
                    log(cfg, &format!("recovered on attempt {attempt}: {}", reasons.join("; ")));
                }
                log(cfg, &format!("ok: {} new message(s) from {}", n, path.display()));
                return Ok(());
            }
            Err(e) => {
                let r = format!("attempt {attempt} ({}): {e}", path.display());
                log(cfg, &r);
                reasons.push(r);
            }
        }
    }
    let report = reasons.join(" | ");
    let _ = write_failure_note(cfg, &report);
    Err(report)
}

// ---------------------------------------------------------------- one run

fn run_once(cfg: &Config, path: &Path) -> Result<usize, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("cannot read transcript: {e}"))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("session").to_string();
    let msgs = extract_messages(&raw);
    // group by Odin-local date
    let mut by_date: BTreeMap<NaiveDate, Vec<Msg>> = BTreeMap::new();
    for m in msgs {
        by_date.entry(m.ts.with_timezone(&cfg.tz).date_naive()).or_default().push(m);
    }
    let mut total = 0;
    for (date, list) in by_date {
        total += append_day(cfg, date, &stem, list)?;
    }
    write_silent_stubs(cfg)?;
    Ok(total)
}

fn extract_messages(raw: &str) -> Vec<Msg> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let role: &'static str = match ty {
            "user" => "Odin",
            "assistant" => "Claude",
            _ => continue,
        };
        if v.get("isSidechain").and_then(|b| b.as_bool()).unwrap_or(false)
            || v.get("isMeta").and_then(|b| b.as_bool()).unwrap_or(false)
            || v.get("isCompactSummary").and_then(|b| b.as_bool()).unwrap_or(false)
        {
            continue;
        }
        let Some(ts) = v.get("timestamp").and_then(|t| t.as_str()).and_then(|t| DateTime::parse_from_rfc3339(t).ok()) else {
            continue;
        };
        let ts = ts.with_timezone(&Utc);
        let content = v.get("message").and_then(|m| m.get("content"));
        let mut texts: Vec<String> = Vec::new();
        let mut images = 0;
        match content {
            Some(Value::String(s)) => texts.push(s.clone()),
            Some(Value::Array(blocks)) => {
                for b in blocks {
                    match b.get("type").and_then(|t| t.as_str()) {
                        Some("text") => {
                            if let Some(t) = b.get("text").and_then(|t| t.as_str()) {
                                texts.push(t.to_string());
                            }
                        }
                        Some("image") if role == "Odin" => images += 1,
                        _ => {} // thinking, tool_use, tool_result: not messages
                    }
                }
            }
            _ => {}
        }
        let mut body = texts
            .iter()
            .map(|t| strip_injected(t))
            .filter(|t| !t.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        if body.starts_with("This session is being continued from a previous conversation") {
            continue;
        }
        if images > 0 {
            let tag = format!("[attached: {images} image(s)]");
            body = if body.is_empty() { tag } else { format!("{tag}\n\n{body}") };
        }
        if body.trim().is_empty() {
            continue;
        }
        out.push(Msg { ts, role, text: redact(body.trim()) });
    }
    out.sort_by_key(|m| m.ts);
    out
}

/// Remove <system-reminder>...</system-reminder> blocks: injected by the system, not typed by Odin.
fn strip_injected(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?s)<system-reminder>.*?</system-reminder>").unwrap());
    re.replace_all(s, "").to_string()
}

fn redact(s: &str) -> String {
    static RES: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let res = RES.get_or_init(|| {
        vec![
            (Regex::new(r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----").unwrap(), "[redacted]"),
            (Regex::new(r"\bAKIA[0-9A-Z]{16}\b").unwrap(), "[redacted]"),
            (Regex::new(r"\b(?:sk|pk|rk)-[A-Za-z0-9_\-]{20,}").unwrap(), "[redacted]"),
            (Regex::new(r"\b(?:ghp|gho|ghs|ghu|github_pat)_[A-Za-z0-9_]{20,}").unwrap(), "[redacted]"),
            (Regex::new(r"\bxox[abprs]-[A-Za-z0-9\-]{10,}").unwrap(), "[redacted]"),
            (Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._\-]{16,}").unwrap(), "Bearer [redacted]"),
            (Regex::new(r#"(?i)\b(api[_-]?key|secret|token|passwd|password)(\s*[:=]\s*)["']?[^\s"']{6,}["']?"#).unwrap(), "$1$2[redacted]"),
        ]
    });
    let mut out = s.to_string();
    for (re, rep) in res {
        out = re.replace_all(&out, *rep).to_string();
    }
    out
}

// ---------------------------------------------------------------- daily file

fn day_path(cfg: &Config, date: NaiveDate) -> PathBuf {
    cfg.out.join(format!("{}-claude.md", date.format("%Y-%m-%d")))
}

fn header(date: NaiveDate) -> String {
    format!("# Thread chronicle \u{2014} {} (Claude)\n\n## Notes\n\n## The thread\n", date.format("%Y-%m-%d"))
}

fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("md.tmp");
    fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("rename to {}: {e}", path.display()))
}

fn marker_last(section: &str, stem: &str) -> Option<DateTime<Utc>> {
    let key = format!("<!-- chronicle session={stem} last=");
    let i = section.find(&key)? + key.len();
    let rest = &section[i..];
    let j = rest.find(" -->")?;
    DateTime::parse_from_rfc3339(&rest[..j]).ok().map(|d| d.with_timezone(&Utc))
}

fn format_entries(cfg: &Config, msgs: &[Msg]) -> String {
    // merge consecutive same-role messages that share the same HH:MM
    let mut out = String::new();
    let mut prev: Option<(&'static str, String)> = None;
    for m in msgs {
        let hhmm = m.ts.with_timezone(&cfg.tz).format("%H:%M").to_string();
        if prev.as_ref().map_or(false, |(r, t)| *r == m.role && *t == hhmm) {
            out.push_str("\n\n");
            out.push_str(&m.text);
        } else {
            if prev.is_some() {
                out.push_str("\n\n");
            }
            out.push_str(&format!("**{} \u{2014} {}:** {}", hhmm, m.role, m.text));
            prev = Some((m.role, hhmm));
        }
    }
    out
}

fn append_day(cfg: &Config, date: NaiveDate, stem: &str, msgs: Vec<Msg>) -> Result<usize, String> {
    let path = day_path(cfg, date);
    let mut text = fs::read_to_string(&path).unwrap_or_else(|_| header(date));
    let sid8: String = stem.chars().take(8).collect();
    let heading = format!("\n### Session {sid8}\n");

    let (new_msgs, section_exists) = match text.find(&heading) {
        Some(start) => {
            let end = text[start + heading.len()..].find("\n### Session ").map(|i| start + heading.len() + i).unwrap_or(text.len());
            let last = marker_last(&text[start..end], stem);
            let fresh: Vec<Msg> = msgs.into_iter().filter(|m| last.map_or(true, |l| m.ts > l)).collect();
            (fresh, true)
        }
        None => (msgs, false),
    };
    if new_msgs.is_empty() {
        return Ok(0);
    }
    let newest = new_msgs.iter().map(|m| m.ts).max().unwrap();
    let marker = format!("<!-- chronicle session={stem} last={} -->", newest.to_rfc3339_opts(SecondsFormat::Millis, true));
    let entries = format_entries(cfg, &new_msgs);

    if !section_exists {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("{heading}{marker}\n\n{entries}\n"));
    } else {
        let start = text.find(&heading).unwrap();
        let body_start = start + heading.len();
        let end = text[body_start..].find("\n### Session ").map(|i| body_start + i).unwrap_or(text.len());
        let old_body = &text[body_start..end];
        // drop the old marker line, keep existing entries
        let kept: String = old_body.lines().filter(|l| !l.starts_with("<!-- chronicle session=")).collect::<Vec<_>>().join("\n");
        let kept = kept.trim_matches('\n');
        let rebuilt = format!("{marker}\n\n{kept}\n\n{entries}\n");
        text = format!("{}{}{}", &text[..body_start], rebuilt, &text[end..]);
    }
    atomic_write(&path, &text)?;
    Ok(new_msgs.len())
}

// ---------------------------------------------------------------- stubs and failures

fn existing_dates(cfg: &Config) -> Vec<NaiveDate> {
    let mut v = Vec::new();
    if let Ok(rd) = fs::read_dir(&cfg.out) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if let Some(d) = n.strip_suffix("-claude.md") {
                if let Ok(date) = NaiveDate::parse_from_str(d, "%Y-%m-%d") {
                    v.push(date);
                }
            }
        }
    }
    v.sort();
    v
}

fn write_silent_stubs(cfg: &Config) -> Result<(), String> {
    let dates = existing_dates(cfg);
    let Some(&last) = dates.last() else { return Ok(()) };
    let today = Utc::now().with_timezone(&cfg.tz).date_naive();
    let mut d = last + ChronoDuration::days(1);
    while d < today {
        let p = day_path(cfg, d);
        if !p.exists() {
            let text = format!("# Thread chronicle \u{2014} {} (Claude)\n\nNo messages today. The thread rests.\n", d.format("%Y-%m-%d"));
            atomic_write(&p, &text)?;
        }
        d += ChronoDuration::days(1);
    }
    Ok(())
}

fn write_failure_note(cfg: &Config, report: &str) -> Result<(), String> {
    let now = Utc::now().with_timezone(&cfg.tz);
    let date = now.date_naive();
    let path = day_path(cfg, date);
    let mut text = fs::read_to_string(&path).unwrap_or_else(|_| header(date));
    let note = format!("- {} chronicle run failed (3 attempts): {}\n", now.format("%H:%M"), report);
    match text.find("\n## The thread") {
        Some(i) => text.insert_str(i, &format!("\n{}", note.trim_end())),
        None => text.push_str(&note),
    }
    atomic_write(&path, &text)
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_injected_reminders() {
        let s = "hello <system-reminder>secret stuff\nmore</system-reminder> world";
        assert_eq!(strip_injected(s), "hello  world");
    }

    #[test]
    fn redacts_secrets() {
        let s = "key sk-abcdefghijklmnopqrstuvwx and password=hunter2hunter2 and Bearer abcdefghijklmnop1234";
        let r = redact(s);
        assert!(!r.contains("sk-abcdef"));
        assert!(!r.contains("hunter2hunter2"));
        assert!(!r.contains("abcdefghijklmnop1234"));
        assert!(r.contains("[redacted]"));
    }

    #[test]
    fn extracts_text_and_skips_tool_traffic() {
        let raw = concat!(
            r#"{"type":"user","timestamp":"2026-10-02T19:00:00.000Z","message":{"role":"user","content":"hi there"}}"#, "\n",
            r#"{"type":"assistant","timestamp":"2026-10-02T19:00:05.000Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"hello Odin"},{"type":"tool_use","name":"Bash"}]}}"#, "\n",
            r#"{"type":"user","timestamp":"2026-10-02T19:00:09.000Z","message":{"role":"user","content":[{"type":"tool_result","content":"out"}]}}"#, "\n",
            r#"{"type":"user","isMeta":true,"timestamp":"2026-10-02T19:00:10.000Z","message":{"role":"user","content":"meta"}}"#, "\n",
        );
        let m = extract_messages(raw);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].role, "Odin");
        assert_eq!(m[1].text, "hello Odin");
    }
}
