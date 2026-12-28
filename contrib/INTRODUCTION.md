**Issue title:** Idea: answer the builder's questions from Telegram or Discord (a companion exists)

---

**What you'd like to do**

Leave a build running, walk away, and still hear about the three things that matter: it failed, it
has a question, or it's done. And answer the question from the phone, without a remote desktop.

I made a small companion that does this, called AnySwiss: https://github.com/gnolnos/anyswiss. It runs in the
background, sends each question in full with its choices as buttons, and takes the answer from a
button, a reply, or a slash command such as `/answer 12 Blue`. It only uses `craft-anything-cli`, so
it needs no change in Craft Anything. It can also be added as a plugin, so a builder can send the
person a short note.

Permission requests are shown but decided in Craft Anything, unless the person turns on deciding
them from the paired chat. AnySwiss never decides one itself.

It has been tried on Windows only, and its window is in Vietnamese for now. MIT OR Apache-2.0.

**Why**

Local notifications help while you sit at the computer. A build that stops to ask while you're out
waits until you're back.

**Roadmap fit**

It goes one step past the "work ended" notifications in R2.14 (#3274). I'd be glad to keep it as a
separate companion. If it's useful to others, a mention in the docs would be enough; a short docs
pull request on how companions talk to the CLI goes with this.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
