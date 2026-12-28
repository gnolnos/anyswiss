# AnySwiss

A small background companion for Craft Anything. It watches every project and sends a message to
Telegram or Discord only when something needs you: a build failed, the AI has a question, or the
work is done. Steps, commands and chatter are left out.

- **The whole question reaches the chat**: its text, its context and its choices, each with a number.
- **Answer from the chat** with a button, a reply in your own words, or a slash command:

  | Command | What it does |
  |---|---|
  | `/questions` | Every question that is waiting, in full |
  | `/answer 12 Blue` | Answers question 12 (a choice's number works too) |
  | `/allow 12`, `/deny 12` | Decides a permission request, this once (off by default) |
  | `/status` | How every project is doing |
  | `/ask` | Choose which projects stop to ask instead of deciding themselves |
  | `/followup 15 Make it green` | Hands over more work (off by default, always asks first) |

- **A question that stops being listed isn't called answered.** Craft Anything also hides a question
  whose file can't be read at that moment, so the chat says it is no longer listed and keeps the
  buttons, instead of claiming it was dealt with.
- **Permission requests** are shown with what is being asked. Unless you turn it on, they are decided
  in Craft Anything itself; a request too long to show in full can never be allowed from the chat.
- **Safe by default**: only the paired person, in the paired chat, can control it. Bot keys are locked
  to the Windows account. Passwords and keys of common shapes are hidden in messages; unusual ones
  can slip through, and one switch leaves all content out.
- **Works inside Craft Anything**: switch it on in Options and AnySwiss becomes a plugin (`--mcp`)
  with two tools, `notify` and `status`, so a builder can send you a short note. Craft Anything asks
  before each call.
- It uses Craft Anything's own command line and never touches its files.

Built with Rust and egui: `cargo build`. The window is in Vietnamese. Tested on Windows only.

Repository: https://github.com/gnolnos/anyswiss

Licensed under MIT or Apache-2.0, at your option. An independent project, not part of Craft Anything.
