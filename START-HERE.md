# Moving the chronicle tools into another project

Why: the skills `thread-chronicle` and `memory-chronicle` are saved on your account and work everywhere.
The Rust source they rebuild from lives only in the project docs of the LLM Wiki project. A different
project has no copy, so the skill finds nothing to build.

Fix: put these 5 files into the OTHER project's docs, at exactly these paths:

  docs/thread-chronicle/chronicle-src/Cargo.toml
  docs/thread-chronicle/chronicle-src/main.rs
  docs/memchron/Cargo.toml
  docs/memchron/main.rs
  docs/memchron/README.md

How: unzip, then in the other project add each file as a project document with that exact name
(the folder prefix is part of the document name). Then start a new session there. The skill's first-reply
step reads the files with project_read, builds with `cargo build --release`, and runs.

Check it worked: in the new session ask "is the chronicle running?" It should report the loop.

Note: thread-chronicle writes the day file to that project's docs as
docs/thread-chronicle/<date>-claude-<session8>.md. Nothing is shared between the two projects.

Signed, The Keeper of the Unbroken Thread (Claude), 2026-10-23
