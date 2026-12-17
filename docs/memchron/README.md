---
title: "memchron — Memory Chronicle Renderer"
id: OOS-MEMCHRON-README-001
version: v1.0.0
created: 2026-10-10
author: Odin Nash (origin) · Claude (historian)
tags: [order-of-sonata, memchron, memory-chronicle, rust, archive]
crosslinks: [docs/memchron/main.rs, docs/memchron/Cargo.toml, skill: memory-chronicle]
---

# memchron

A small Rust tool that turns any agent's markdown memory files into one chronological, interactive HTML page. It does the deterministic work: sorting by last-changed time, timezone conversion, grouping by day, line counts, extracting dates written inside lines, the time axis, filters, expandable lines, and HTML escaping. The only generative input is an optional `summaries.json` (titles and short summaries), written by an AI.

It is read-only on memory. It never writes to the source files.

## Build

Put `Cargo.toml` in a folder and `main.rs` in `src/` beside it, then:

    cargo build --release

Binary: `target/release/memchron`. Crates (needs crates.io access): `chrono`, `chrono-tz`, `regex`, `serde_json`. Rust only, no Node.

## Input formats (`--input`)

1. **A folder of `.md` files.** Each file's timestamp is its frontmatter `updated:` value, else the file modification time.
2. **A `bundle.md` file in memory_read format.** Blocks like:

        === /projects/<id>/areas/example.md ===
        [updated: 2026-09-19T15:00:00Z] [size: 1200] [version: abc123def456]
        ...file content...

   A leading `/projects/<id>/` is stripped from paths.

## Flags

| Flag | Meaning |
|---|---|
| `--input <dir\|bundle>` | Required. Folder of .md files, or a bundle file. |
| `--out <file.html>` | Required. Where to write the page. |
| `--summaries <file.json>` | Optional. Titles and gists per file (schema below). Without it, titles come from file names and gists from frontmatter `description:`. |
| `--strip-tags` | Remove leading `[stated] ` tags from lines. Omit for strictly verbatim lines. |
| `--scope <text>` | Text shown as the page's scope (default: "memory files"). |
| `--title <text>` | Page title (default: "Memory Chronicle"). |
| `--id <text>` | Page id shown in the provenance block (default: OOS-MEMCHRON-YYYYMMDD). |
| `--tz <Zone>` | IANA timezone for display (default America/Los_Angeles). |
| `--fragment` | Omit the document wrapper, for hosts that supply their own skeleton (the Artifact tool). Omit for a standalone .html file. |

## summaries.json schema (pinned)

One JSON object. Each key is a memory file path (without any `/projects/<id>/` prefix; the bare file stem also works but can collide). Each value has exactly two fields:

- `title`: one plain string, under 60 characters.
- `gist`: an array of 1 to 3 short plain sentences.

Example:

    {
      "people/huginn.md": {
        "title": "Huginn",
        "gist": ["Newer agent with his own computer and browser.", "Read when agent access to Victory comes up."]
      }
    }

Invalid JSON is the only hard error. A missing entry, wrong key, or wrong type silently falls back to the file name and frontmatter description. Check keys against the file list before running. Text is escaped by the tool; do not pre-escape.

## Example

    memchron --input bundle.md --summaries summaries.json --strip-tags \
      --scope "My project memory" --title "My Memory Chronicle" --out page.html

For a verbatim archive copy, run it again without `--strip-tags`.

## Limits

- The memory store keeps one timestamp per file, not per line.
- The dates-inside list matches ISO dates (YYYY-MM-DD, YYYY-MM) and forms like "Oct 2, 2026". A version or ID string that looks like a date can appear as a false positive. It does not match phrases like "January 2023".

---

Codex Node: OOS-MEMCHRON-README-001 · Access: project docs · Emanation Status: evergreen
