# C.A.S.A.K. — Craft Anything's Swiss Army Knife

*A companion program for Craft Anything. Written for the person who builds with it, offered to the
author as a support tool.*

## In one paragraph

Craft Anything is good at building things while you watch. C.A.S.A.K. is the small program that runs
beside it and carries the chores you'd otherwise do by hand: it tells your phone when a build fails,
when the builder asks something, or when the work is done — and it takes your answer back from the
same chat. Everything it does sits on top of `craft-anything-cli`. Nothing in Craft Anything needs
to change for it to work.

## Why "Swiss Army Knife"

Because the notifier is only the first blade. The same window and the same chat also hold the small
things you reach for every day:

| Blade | What it does |
|---|---|
| Alerts | Only three kinds of news reach the chat: a failure, a question, a finished build. Steps and chatter are filtered out. |
| Answers | A question arrives whole, with its choices; you answer with a button, in your own words, or `/answer 12 Blue`. |
| Pictures | The screenshots Craft Anything took. A built website that was never photographed is opened out of sight and photographed for desktop and phone. |
| Builder & model | `/builder`, `/model`, `/effort` read and write Craft Anything's own settings, so a project can be moved to another AI from the phone. |
| Handover | `/followup 15 …` passes more work into a project — off unless you turn it on, and it asks first. |
| Plugin | Switched on in Options, C.A.S.A.K. becomes an MCP plugin of Craft Anything with two tools, `notify` and `status`, so a builder can leave the person a short note. |

## What it asks of Craft Anything

Nothing. It calls the CLI the way any program on the machine would; it never edits a project's
files, its database or its settings beyond the builder, model and effort switches the person asks
for. If Craft Anything's CLI changes shape, C.A.S.A.K. breaks — which is a fair trade for shipping
without touching your tree.

The one thing worth having upstream is the section in `docs/extending.md` that comes with the
companion pull request: which five CLI calls a companion needs, how to page a conversation, what a
waiting question looks like, and the three rules (only the person decides an approval, a question
that disappears is not an answered one, secrets are hidden before text leaves the computer). Those
were the parts I had to work out from the source; a paragraph in the docs would have saved the
afternoon.

## How it behaves, honestly

- **Written on Windows.** Built with Rust and egui, `cargo build`, one binary. Installers for
  macOS and Linux are built and opened by GitHub's machines; nobody has yet run them beside a real
  Craft Anything there. Hiding by the clock and starting with the computer are Windows only.
- **The window is Vietnamese.** Long is Vietnamese; the messages and the window are in his language.
  The code and the comments are in English.
- **Two channels, one pairing.** Telegram or Discord, paired with the person who owns the machine,
  and nobody else in that chat can drive it. Permission requests are shown but decided inside Craft
  Anything unless the person explicitly turns that on.
- **Tested against a stand-in server**, not against a live bot, so that a test never messages a real
  person. The HTTP shapes are the documented Bot API and webhook shapes.
- **MIT OR Apache-2.0**, an independent project, not part of Craft Anything.

## Where to look

- Repository: https://github.com/gnolnos/casak
- The docs suggestion that goes with it: the "Companion programs" section in `docs/extending.md`
  (pull request on `storytold/craft-anything`).
