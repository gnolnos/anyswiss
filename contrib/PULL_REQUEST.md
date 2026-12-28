**Branch:** `docs/companion-programs`
**Title:** Explain how a companion program follows builds and answers questions

---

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

**Checked.** Written while building a small companion that uses these calls against Craft Anything
0.7.0 on Windows. Listing projects, reading conversations page by page and reading the question mode
were run against the real app. Answering was tested against a stand-in only; the fields of a waiting
question and the approval rule were read in the source. `cargo xtask ci` was not run: the change is
one Markdown file. macOS and Linux were not tried.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
