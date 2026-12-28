People can now read, in one place, how to connect their own notifier or dashboard to Craft Anything
without touching a project's files.

**What was missing.** `docs/extending.md` covers what runs inside Craft Anything (tools, plugins,
WASM components). A program that runs beside it can already do everything through
`craft-anything-cli`, but which calls to use, what a waiting question looks like, and who may answer
an approval could only be learned by reading `inbox.rs` and `project_tools.rs`.

**What changed.** One new section in `docs/extending.md`, "Companion programs: following builds from
outside": the five calls, how to page through a conversation, the fields of a waiting question, and
three rules (only the person decides an approval, notice when a question is gone, hide passwords
before text leaves the computer). No code changes.

**Why now.** I built a small companion that does exactly this — AnySwiss
(https://github.com/gnolnos/anyswiss): it sends a Telegram or Discord message only when a build
failed, the builder asks something, or the work is done, and takes the answer back from chat. It uses
only the CLI, so it needs no change in Craft Anything. Writing it, the calls above were the part I
had to work out from the source, which is what this section records.

**Checked.** Listing projects, reading conversations page by page and reading the question mode were
run against Craft Anything 0.7.0 on Windows. Answering was tested against a stand-in only; the fields
of a waiting question and the approval rule were read in the source. `cargo xtask ci` was not run:
the change is one Markdown file. macOS and Linux were not tried.

After review, the claims were rechecked in the source and in a run: the exit code and stderr line
of a usage error (`apps/craft-anything-cli/src/lib.rs`, and `project-list --nope` answering
`error: project-list has no option --nope` with exit code 2), the 200-item page and its cursor
(`crates/engine/src/tools/project_tools.rs`), an item that grows while `total` stays the same
(`crates/ai/src/rebuild/feed.rs`), and a question hidden by an unreadable file
(`crates/engine/src/inbox.rs`).
