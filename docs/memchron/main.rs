// ============================================================================
// SIGIL
// file:       src/main.rs
// purpose:    memchron - render any agent's markdown memory files as a
//             chronological, interactive HTML page. Deterministic: sorting,
//             timezone conversion, date extraction and HTML are all done here.
//             The only generative input is an optional summaries.json.
// author:     Claude (historian), for Odin Nash
// operator:   Odin Nash
// date:       2026-10-10
// version:    1.0.0
// id:         OOS-MEMCHRON-TOOL-001
// language:   Rust (chrono, chrono-tz, regex, serde_json)
// tags:       #order-of-sonata #archive #chronicle #memory
// edited-by:  (append below, never overwrite)
// ============================================================================
//
// INPUT (either):
//   a directory of .md memory files (timestamp = frontmatter `updated:` or file mtime)
//   a bundle file in memory_read format:
//        === /path/to/file.md ===
//        [updated: 2026-09-16T09:44:50+00:00] [size: ...]
//        ---
//        frontmatter
//        ---
//        - line
//
// USAGE:
//   memchron --input <dir|bundle> --out page.html
//            [--summaries summaries.json] [--tz America/Los_Angeles]
//            [--title "..."] [--scope "..."] [--id "..."] [--strip-tags] [--fragment]
//
// summaries.json (optional, written by the AI): {"people/huginn.md":{"title":"..","gist":["..",".."]}}
// Keys match the entry path or its file stem.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::{env, fs, path::Path, process};

struct Entry {
    path: String,
    kind: String,
    title: String,
    gist: Vec<String>,
    updated: DateTime<Utc>,
    lines: Vec<String>,
}

struct Opts {
    input: String,
    out: String,
    summaries: Option<String>,
    tz: Tz,
    title: String,
    scope: String,
    id: String,
    strip_tags: bool,
    fragment: bool,
}

fn log(msg: &str) {
    eprintln!("[memchron {}] {}", Utc::now().format("%H:%M:%S"), msg);
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn parse_args() -> Result<Opts, String> {
    let a: Vec<String> = env::args().skip(1).collect();
    let mut o = Opts {
        input: String::new(),
        out: "memory-chronicle.html".into(),
        summaries: None,
        tz: chrono_tz::America::Los_Angeles,
        title: "Memory Chronicle".into(),
        scope: "memory files".into(),
        id: format!("OOS-MEMCHRON-{}", Utc::now().format("%Y%m%d")),
        strip_tags: false,
        fragment: false,
    };
    let mut i = 0;
    while i < a.len() {
        let need = |i: usize| a.get(i + 1).cloned().ok_or(format!("{} needs a value", a[i]));
        match a[i].as_str() {
            "--input" => { o.input = need(i)?; i += 1; }
            "--out" => { o.out = need(i)?; i += 1; }
            "--summaries" => { o.summaries = Some(need(i)?); i += 1; }
            "--tz" => { let v = need(i)?; o.tz = v.parse::<Tz>().map_err(|_| format!("unknown timezone {}", v))?; i += 1; }
            "--title" => { o.title = need(i)?; i += 1; }
            "--scope" => { o.scope = need(i)?; i += 1; }
            "--id" => { o.id = need(i)?; i += 1; }
            "--strip-tags" => o.strip_tags = true,
            "--fragment" => o.fragment = true,
            x => return Err(format!("unknown argument {}", x)),
        }
        i += 1;
    }
    if o.input.is_empty() { return Err("--input is required".into()); }
    Ok(o)
}

fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim().trim_matches('"');
    if let Ok(d) = DateTime::parse_from_rfc3339(s) { return Some(d.with_timezone(&Utc)); }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?));
    }
    None
}

/// Split optional `---` frontmatter from the body. Returns (key/value pairs, body).
fn split_frontmatter(text: &str) -> (Vec<(String, String)>, String) {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    if let Some(rest) = t.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---") {
            let fm = &rest[..end];
            let after = &rest[end + 4..];
            let body = after.splitn(2, '\n').nth(1).unwrap_or("");
            let kv = fm
                .lines()
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.trim().to_string(), v.trim().trim_matches('"').to_string()))
                .collect();
            return (kv, body.to_string());
        }
    }
    (Vec::new(), t.to_string())
}

/// Memory lines: bullet items; if the body has none, its plain paragraphs.
fn extract_lines(body: &str, strip_tags: bool) -> Vec<String> {
    let mut bullets = Vec::new();
    let mut paras = Vec::new();
    let mut in_code = false;
    for raw in body.lines() {
        let l = raw.trim();
        if l.starts_with("```") { in_code = !in_code; continue; }
        if in_code || l.is_empty() || l.starts_with('#') { continue; }
        if let Some(b) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            bullets.push(b.trim().to_string());
        } else {
            paras.push(l.to_string());
        }
    }
    let mut out = if bullets.is_empty() { paras } else { bullets };
    if strip_tags {
        for l in out.iter_mut() {
            if let Some(r) = l.strip_prefix("[stated] ") { *l = r.to_string(); }
        }
    }
    out
}

fn humanize(stem: &str) -> String {
    let s = stem.replace(['-', '_'], " ");
    let mut c = s.chars();
    match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => s }
}

fn kind_of(path: &str) -> String {
    let proj = Regex::new(r"^/?projects/[^/]+/").unwrap();
    let p = proj.replace(path, "").trim_start_matches('/').to_string();
    match p.split_once('/') { Some((d, _)) => d.to_string(), None => "top level".to_string() }
}

fn norm_path(path: &str) -> String {
    let proj = Regex::new(r"^/?projects/[^/]+/").unwrap();
    proj.replace(path, "").trim_start_matches('/').to_string()
}

/// Parse a memory_read style bundle into (path, updated, content).
fn parse_bundle(text: &str) -> Vec<(String, Option<DateTime<Utc>>, String)> {
    let head = Regex::new(r"^=== (.+?) ===\s*$").unwrap();
    let upd = Regex::new(r"^\[updated: ([^\]]+)\]").unwrap();
    let mut out: Vec<(String, Option<DateTime<Utc>>, String)> = Vec::new();
    for line in text.lines() {
        if let Some(c) = head.captures(line) {
            out.push((c[1].to_string(), None, String::new()));
            continue;
        }
        if let Some(cur) = out.last_mut() {
            if cur.2.is_empty() && cur.1.is_none() {
                if let Some(c) = upd.captures(line) { cur.1 = parse_ts(&c[1]); continue; }
            }
            cur.2.push_str(line);
            cur.2.push('\n');
        }
    }
    out
}

fn walk(dir: &Path, root: &Path, acc: &mut Vec<(String, Option<DateTime<Utc>>, String)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') { continue; }
        if p.is_dir() { walk(&p, root, acc); continue; }
        if p.extension().and_then(|x| x.to_str()) != Some("md") { continue; }
        let Ok(content) = fs::read_to_string(&p) else { log(&format!("skip unreadable {}", p.display())); continue };
        let mtime = fs::metadata(&p).and_then(|m| m.modified()).ok().map(DateTime::<Utc>::from);
        let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().to_string();
        acc.push((rel, mtime, content));
    }
}

fn load_entries(o: &Opts) -> Result<Vec<Entry>, String> {
    let raw = if Path::new(&o.input).is_dir() {
        let mut acc = Vec::new();
        walk(Path::new(&o.input), Path::new(&o.input), &mut acc);
        acc
    } else {
        let text = fs::read_to_string(&o.input).map_err(|e| format!("cannot read {}: {}", o.input, e))?;
        parse_bundle(&text)
    };
    if raw.is_empty() { return Err("no memory files found in input".into()); }

    let sums: BTreeMap<String, serde_json::Value> = match &o.summaries {
        Some(f) => {
            let t = fs::read_to_string(f).map_err(|e| format!("cannot read {}: {}", f, e))?;
            let v: serde_json::Value = serde_json::from_str(&t).map_err(|e| format!("bad summaries json: {}", e))?;
            v.as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
        }
        None => BTreeMap::new(),
    };

    let mut entries = Vec::new();
    for (path, ts, content) in raw {
        let (fm, body) = split_frontmatter(&content);
        let get = |k: &str| fm.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
        let updated = match get("updated").and_then(|v| parse_ts(&v)).or(ts) {
            Some(u) => u,
            None => { log(&format!("no timestamp for {}, using now", path)); Utc::now() }
        };
        let np = norm_path(&path);
        let stem = Path::new(&np).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(np.clone());
        let s = sums.get(&np).or_else(|| sums.get(&stem));
        let title = s.and_then(|v| v["title"].as_str()).map(String::from).unwrap_or_else(|| humanize(&stem));
        let gist: Vec<String> = match s.and_then(|v| v["gist"].as_array()) {
            Some(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
            None => get("description").into_iter().collect(),
        };
        entries.push(Entry { kind: kind_of(&path), path: np, title, gist, updated, lines: extract_lines(&body, o.strip_tags) });
    }
    entries.sort_by_key(|e| e.updated);
    Ok(entries)
}

/// Dates written inside the lines: ISO (YYYY-MM-DD or YYYY-MM) and "Month D, YYYY".
fn dated_inside(entries: &[Entry]) -> Vec<(String, String, String)> {
    let iso = Regex::new(r"\b((?:19|20)\d{2})-(0[1-9]|1[0-2])(?:-(0[1-9]|[12]\d|3[01]))?\b").unwrap();
    let long = Regex::new(r"\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]*\.? (\d{1,2}),? ((?:19|20)\d{2})\b").unwrap();
    let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in entries {
        for l in &e.lines {
            let mut keys: Vec<String> = Vec::new();
            for c in iso.captures_iter(l) {
                keys.push(match c.get(3) { Some(d) => format!("{}-{}-{}", &c[1], &c[2], d.as_str()), None => format!("{}-{}", &c[1], &c[2]) });
            }
            for c in long.captures_iter(l) {
                let m = months.iter().position(|x| c[1].to_lowercase() == *x).unwrap_or(0) + 1;
                let d: u32 = c[2].parse().unwrap_or(1);
                keys.push(format!("{}-{:02}-{:02}", &c[3], m, d));
            }
            for k in keys {
                if seen.insert((k.clone(), e.path.clone())) {
                    let snip: String = if l.chars().count() > 110 { l.chars().take(110).collect::<String>() + "..." } else { l.clone() };
                    out.push((k, snip, e.path.clone()));
                }
            }
        }
    }
    out.sort();
    out
}

const CSS: &str = r#"
:root{--bg:#eef1f4;--surface:#f8fafb;--ink:#14202b;--muted:#566574;--rule:#cfd7de;--accent:#2f5d8a;--accent-soft:#dbe7f2;--stamp:#9a5b13;--stamp-soft:#f3e6d2;
--f-display:"IBM Plex Serif",Georgia,serif;--f-body:"IBM Plex Sans",system-ui,sans-serif;--f-mono:"IBM Plex Mono",ui-monospace,monospace}
@media (prefers-color-scheme:dark){:root:not([data-theme="light"]){--bg:#0f161d;--surface:#17212b;--ink:#e3e9ef;--muted:#93a3b2;--rule:#2a3846;--accent:#7fb0e0;--accent-soft:#1d3042;--stamp:#e0a45c;--stamp-soft:#33271a;color-scheme:dark}}
:root[data-theme="dark"]{--bg:#0f161d;--surface:#17212b;--ink:#e3e9ef;--muted:#93a3b2;--rule:#2a3846;--accent:#7fb0e0;--accent-soft:#1d3042;--stamp:#e0a45c;--stamp-soft:#33271a;color-scheme:dark}
[hidden]{display:none!important}
body{background:var(--bg);color:var(--ink);font-family:var(--f-body);line-height:1.55;margin:0;padding-inline:16px;padding-block:28px 56px}
.wrap{max-width:860px;margin-inline:auto}
h1{font-family:var(--f-display);font-weight:600;font-size:clamp(1.7rem,5vw,2.4rem);line-height:1.15;margin:0 0 6px;text-wrap:balance}
.lede{color:var(--muted);margin:0 0 18px;max-width:62ch}
.prov{display:grid;grid-template-columns:repeat(auto-fit,minmax(190px,1fr));gap:1px;background:var(--rule);border:1px solid var(--rule);border-radius:4px;overflow:hidden;font-family:var(--f-mono);font-size:.78rem}
.prov div{background:var(--surface);padding:8px 12px;min-width:0;overflow-wrap:anywhere}
.prov b{display:block;color:var(--muted);font-weight:400;text-transform:uppercase;letter-spacing:.08em;font-size:.68rem}
.note{margin:18px 0 0;padding:10px 14px;border-left:3px solid var(--stamp);background:var(--stamp-soft);font-size:.9rem;max-width:70ch}
h2.sec{font-family:var(--f-display);font-size:1.15rem;margin:34px 0 10px}
.axis{position:relative;height:74px;margin:6px 6px 0;border-bottom:1px solid var(--rule)}
.dot{position:absolute;width:10px;height:10px;border-radius:50%;transform:translateX(-50%);border:2px solid var(--bg);background:var(--accent)}
.ticks{position:relative;height:22px;margin:0 6px;font-family:var(--f-mono);font-size:.68rem;color:var(--muted)}
.ticks span{position:absolute;transform:translateX(-50%);white-space:nowrap}
.bg{margin:0;padding:0;list-style:none;border-top:1px solid var(--rule)}
.bg li{display:grid;grid-template-columns:118px 1fr;gap:12px;padding:8px 0;border-bottom:1px solid var(--rule);font-size:.9rem}
.bg time{font-family:var(--f-mono);font-size:.78rem;color:var(--stamp)}
.bg em{color:var(--muted);font-style:normal;font-size:.8rem}
.filters{display:flex;flex-wrap:wrap;gap:8px;margin:0 0 18px}
.filters button{font:inherit;font-size:.85rem;padding:6px 14px;border-radius:999px;border:1px solid var(--rule);background:var(--surface);color:var(--ink);cursor:pointer;min-height:36px}
.filters button[aria-pressed="true"]{background:var(--accent);border-color:var(--accent);color:var(--bg)}
button:focus-visible,summary:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.spine{position:relative;margin:0;padding:0 0 0 22px;list-style:none;border-left:2px solid var(--rule)}
.day{margin:0 0 26px;position:relative}
.day>h3{margin:0 0 10px;font-family:var(--f-mono);font-size:.82rem;font-weight:500;color:var(--stamp);letter-spacing:.04em;text-transform:uppercase}
.day>h3::before{content:"";position:absolute;left:-29px;top:3px;width:12px;height:12px;border-radius:50%;background:var(--stamp);border:3px solid var(--bg)}
.node{background:var(--surface);border:1px solid var(--rule);border-radius:6px;padding:14px 16px;margin:0 0 12px;min-width:0}
.top{display:flex;flex-wrap:wrap;align-items:baseline;gap:4px 10px}
.time{font-family:var(--f-mono);font-size:.78rem;color:var(--muted)}
.kind{font-family:var(--f-mono);font-size:.68rem;text-transform:uppercase;letter-spacing:.08em;padding:1px 7px;border-radius:3px;background:var(--accent-soft);color:var(--accent)}
.node h4{font-family:var(--f-display);font-size:1.08rem;margin:6px 0 2px;font-weight:600}
.path{font-family:var(--f-mono);font-size:.74rem;color:var(--muted);overflow-wrap:anywhere}
ul.gist{margin:8px 0 0;padding-left:1.1em}ul.gist li{margin:3px 0}
details{margin-top:10px}summary{cursor:pointer;font-size:.85rem;color:var(--accent);font-weight:500}
details ol{margin:8px 0 0;padding-left:1.4em;font-size:.88rem}details li{margin:5px 0;overflow-wrap:anywhere}
footer{margin-top:44px;padding-top:14px;border-top:1px solid var(--rule);font-family:var(--f-mono);font-size:.74rem;color:var(--muted);display:grid;gap:3px}
@media (max-width:520px){.bg li{grid-template-columns:1fr;gap:2px}}
"#;

const JS: &str = r#"(function(){var bs=document.querySelectorAll('#filters button'),ns=document.querySelectorAll('.node'),ds=document.querySelectorAll('.day');
bs.forEach(function(b){b.addEventListener('click',function(){var k=b.dataset.kind;bs.forEach(function(x){x.setAttribute('aria-pressed',x===b?'true':'false')});
ns.forEach(function(n){n.hidden=!(k==='all'||n.dataset.kind===k)});ds.forEach(function(d){d.hidden=!d.querySelector('.node:not([hidden])')})})})})();"#;

fn kind_label(k: &str) -> String {
    let mut c = k.chars();
    match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => k.to_string() }
}

fn render(entries: &[Entry], o: &Opts) -> String {
    let tz = o.tz;
    let loc = |d: &DateTime<Utc>| d.with_timezone(&tz);
    let mut kinds: Vec<String> = Vec::new();
    for e in entries { if !kinds.contains(&e.kind) { kinds.push(e.kind.clone()); } }
    let palette = ["var(--accent)", "var(--stamp)", "var(--muted)", "var(--ink)"];
    let color_of = |k: &str| palette[kinds.iter().position(|x| x == k).unwrap_or(0) % palette.len()];

    let mut h = String::new();
    h.push_str(&format!("<title>{}</title>\n<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@400;500&family=IBM+Plex+Sans:wght@400;500;600&family=IBM+Plex+Serif:wght@500;600&display=swap\">\n<style>{}</style>\n", esc(&o.title), CSS));
    h.push_str("<div class=\"wrap\">\n<header>\n");
    h.push_str(&format!("<h1>{}</h1>\n<p class=\"lede\">{} memory files in the order they last changed. Open any entry to read every line it holds.</p>\n", esc(&o.title), entries.len()));
    h.push_str("<div class=\"prov\">");
    for (k, v) in [
        ("id", o.id.clone()),
        ("tool", "memchron v1.0.0".to_string()),
        ("compiled", loc(&Utc::now()).format("%Y-%m-%d %H:%M %Z").to_string()),
        ("scope", o.scope.clone()),
        ("files", entries.len().to_string()),
        ("timezone", tz.name().to_string()),
    ] { h.push_str(&format!("<div><b>{}</b>{}</div>", k, esc(&v))); }
    h.push_str("</div>\n<p class=\"note\">Each entry is dated by its file's last-changed time. Lines carry no timestamps of their own, so dates written inside the lines are listed separately below. Times are shown in the page timezone with UTC beside them.</p>\n</header>\n");

    // axis
    let t0 = entries.first().unwrap().updated.timestamp() as f64 - 43200.0;
    let t1 = entries.last().unwrap().updated.timestamp() as f64 + 43200.0;
    let span = (t1 - t0).max(1.0);
    h.push_str("<h2 class=\"sec\">Last-changed axis</h2>\n<div class=\"axis\" aria-hidden=\"true\">");
    for (i, e) in entries.iter().enumerate() {
        let p = (e.updated.timestamp() as f64 - t0) / span * 100.0;
        h.push_str(&format!("<div class=\"dot\" style=\"left:{:.2}%;bottom:{}px;background:{}\" title=\"{}\"></div>", p, -5 + (i % 3) as i32 * 18, color_of(&e.kind), esc(&e.path)));
    }
    h.push_str("</div>\n<div class=\"ticks\" aria-hidden=\"true\">");
    let mut days: Vec<(String, f64)> = Vec::new();
    for e in entries {
        let dk = loc(&e.updated).format("%b %-d").to_string();
        if !days.iter().any(|(d, _)| *d == dk) { days.push((dk, e.updated.timestamp() as f64)); }
    }
    let n = days.len();
    let picks: Vec<usize> = if n <= 5 { (0..n).collect() } else { (0..5).map(|i| i * (n - 1) / 4).collect() };
    for i in picks { h.push_str(&format!("<span style=\"left:{:.2}%\">{}</span>", (days[i].1 - t0) / span * 100.0, days[i].0)); }
    h.push_str("</div>\n");

    // dated inside
    let dated = dated_inside(entries);
    if !dated.is_empty() {
        h.push_str("<h2 class=\"sec\">Dated inside the files</h2>\n<ul class=\"bg\">");
        for (k, snip, path) in &dated {
            h.push_str(&format!("<li><time>{}</time><div>{} <em>({})</em></div></li>", esc(k), esc(snip), esc(path)));
        }
        h.push_str("</ul>\n");
    }

    // filters + spine
    h.push_str("<h2 class=\"sec\">The record, oldest first</h2>\n<div class=\"filters\" id=\"filters\" role=\"group\" aria-label=\"Filter by kind\">");
    h.push_str(&format!("<button type=\"button\" data-kind=\"all\" aria-pressed=\"true\">All {}</button>", entries.len()));
    for k in &kinds { h.push_str(&format!("<button type=\"button\" data-kind=\"{}\" aria-pressed=\"false\">{}</button>", esc(k), esc(&kind_label(k)))); }
    h.push_str("</div>\n<ol class=\"spine\">");
    let mut cur = String::new();
    let mut open = false;
    for e in entries {
        let l = loc(&e.updated);
        let day = l.format("%A, %B %-d, %Y").to_string();
        if day != cur {
            if open { h.push_str("</li>"); }
            h.push_str(&format!("<li class=\"day\"><h3>{}</h3>", day));
            cur = day; open = true;
        }
        h.push_str(&format!("<article class=\"node\" data-kind=\"{}\"><div class=\"top\"><span class=\"time\">{} / {}</span><span class=\"kind\">{}</span></div>",
            esc(&e.kind), l.format("%-I:%M %p %Z"), e.updated.format("%Y-%m-%d %H:%M UTC"), esc(&kind_label(&e.kind))));
        h.push_str(&format!("<h4>{}</h4><div class=\"path\">{} · {} {}</div>", esc(&e.title), esc(&e.path), e.lines.len(), if e.lines.len() == 1 { "line" } else { "lines" }));
        if !e.gist.is_empty() {
            h.push_str("<ul class=\"gist\">");
            for g in &e.gist { h.push_str(&format!("<li>{}</li>", esc(g))); }
            h.push_str("</ul>");
        }
        h.push_str(&format!("<details><summary>All {} {}</summary><ol>", e.lines.len(), if e.lines.len() == 1 { "line" } else { "lines" }));
        for ln in &e.lines { h.push_str(&format!("<li>{}</li>", esc(ln))); }
        h.push_str("</ol></details></article>");
    }
    if open { h.push_str("</li>"); }
    h.push_str("</ol>\n<footer><span>Codex Node: memory chronicle</span><span>Access: private to the owner until shared</span><span>Emanation Status: regenerate when memory changes</span><span>\"What is named is never lost.\"</span></footer>\n</div>\n");
    h.push_str(&format!("<script>{}</script>\n", JS));

    if o.fragment {
        h
    } else {
        format!("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"></head><body>\n{}</body></html>", h)
    }
}

fn main() {
    let o = match parse_args() {
        Ok(o) => o,
        Err(e) => { eprintln!("error: {}\nusage: memchron --input <dir|bundle> --out page.html [--summaries f.json] [--tz Zone] [--title T] [--scope S] [--id ID] [--strip-tags] [--fragment]", e); process::exit(2); }
    };
    log(&format!("reading {}", o.input));
    let entries = match load_entries(&o) {
        Ok(e) => e,
        Err(e) => { eprintln!("error: {}", e); process::exit(1); }
    };
    log(&format!("{} entries, oldest {} newest {}", entries.len(), entries[0].updated.to_rfc3339(), entries[entries.len() - 1].updated.to_rfc3339()));
    let html = render(&entries, &o);
    if let Err(e) = fs::write(&o.out, html) { eprintln!("error: cannot write {}: {}", o.out, e); process::exit(1); }
    log(&format!("wrote {}", o.out));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_parses_timestamp_and_body() {
        let t = "=== /projects/abc/people/x.md ===\n[updated: 2026-10-02T21:24:05.037629+00:00] [size: 1]\n---\nname: x\ndescription: d\n---\n- [stated] one\n- two\n";
        let b = parse_bundle(t);
        assert_eq!(b.len(), 1);
        assert!(b[0].1.is_some());
        let (fm, body) = split_frontmatter(&b[0].2);
        assert_eq!(fm.len(), 2);
        assert_eq!(extract_lines(&body, true), vec!["one", "two"]);
        assert_eq!(kind_of(&b[0].0), "people");
    }

    #[test]
    fn finds_iso_and_long_dates() {
        let e = Entry { path: "a.md".into(), kind: "top level".into(), title: "A".into(), gist: vec![], updated: Utc::now(),
            lines: vec!["Moved in January 2023 on Sep 6 2025 and 2026-09-17/18".into()] };
        let d = dated_inside(&[e]);
        let keys: Vec<&str> = d.iter().map(|x| x.0.as_str()).collect();
        assert!(keys.contains(&"2025-09-06"));
        assert!(keys.contains(&"2026-09-17"));
    }
}
