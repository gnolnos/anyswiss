# C.A.S.A.K.

**Craft Anything's Swiss Army Knife** — a small background companion for Craft Anything that keeps
several everyday chores in one place.

The main one: it watches every project and sends a message to Telegram or Discord only when
something needs you — a build failed, the AI has a question, or the work is done. Steps, commands
and chatter are left out.

The others sit beside it: pictures of the latest build on request, which AI builds which project,
which model it runs, how hard it thinks, and a way to hand over more work from the chat.

## What it tells you

- **The whole question reaches the chat**: its text, its context and its choices, each with a number.
- **One message for projects that fail together**: when several projects stop for the very same
  reason within twenty minutes, the chat gets one message naming them instead of one per project
  ("Cùng lúc đó cũng y như vậy: …"); a project that fails the same way later updates that message.
- **One message for builds that finish together**: three builds ending within a quarter of an hour
  arrive as one message, the others listed under it with the line each of them said
  ("Cùng lúc đó cũng xong: …"), so a quiet morning is not five green ticks.
- **"Thôi báo lỗi này"** on every error: one tap and that kind of error stops arriving — the same
  words on another day, with another time and another limit, count as the same error. Questions
  and finished work keep coming. Turn it back on in the window, under *Lỗi đã tắt tiếng*.
- **Answer from the chat** with a button, a reply in your own words, or a slash command:

  | Command | What it does |
  |---|---|
  | `/questions` | Every question that is waiting, in full |
  | `/answer 12 Blue` | Answers question 12 (a choice's number works too) |
  | `/allow 12`, `/deny 12` | Decides a permission request, this once (off by default) |
  | `/status` | How every project is doing |
  | `/ask` | Choose which projects stop to ask instead of deciding themselves |
  | `/screenshot My app` | Sends pictures of the latest build ("send a picture" in plain Vietnamese works too) |
  | `/builder` | Which AI builds which project; change it for one project or for all |
  | `/model sonnet` | Changes the model an AI uses |
  | `/effort high` | Changes how hard an AI thinks |
  | `/followup 15 Make it green` | Hands over more work (off by default, always asks first) |

## What else is in the knife

- **Pictures come by themselves**: when a build is done, its pictures follow the message (one switch
  turns that off). Until they arrive they stay in a list on disk: a lost connection is tried again,
  a picture that's refused is sent lighter or as a file, and pictures you asked for move to the other
  channel when the first one can't take them. A one-way Discord webhook gets them too.
- **Pictures of the build**: the ones Craft Anything took when it checked the build. For a website it
  never photographed, C.A.S.A.K. opens the built files in Edge or Chrome out of sight, with an empty
  profile, and takes a desktop and a phone picture. An app that was never photographed has none.
- **Builder, model and thinking** are saved in Craft Anything's own settings and count from the next
  build. A Craft Anything window that is already open may need a restart to see a new model.
- **A question that stops being listed isn't called answered.** Craft Anything also hides a question
  whose file can't be read at that moment, so the chat says it is no longer listed and keeps the
  buttons, instead of claiming it was dealt with.
- **Permission requests** are shown with what is being asked. Unless you turn it on, they are decided
  in Craft Anything itself; a request too long to show in full can never be allowed from the chat.
- **Safe by default**: only the paired person, in the paired chat, can control it. Bot keys are locked
  to the Windows account. Passwords and keys of common shapes are hidden in messages; unusual ones
  can slip through, and one switch leaves all content out.
- **Works inside Craft Anything**: switch it on in Options and C.A.S.A.K. becomes a plugin (`--mcp`)
  with two tools, `notify` and `status`, so a builder can send you a short note. Craft Anything asks
  before each call.
- It uses Craft Anything's own command line and never changes its files; it only reads the pictures and
  the built website it was asked to show.

## Getting it

Ready-made files sit on the [Releases](https://github.com/gnolnos/casak/releases) page, built by
GitHub from this tree: a Windows installer, a macOS disk image (Apple silicon and Intel), and a
`.deb`, an `.rpm` and a `.tar.gz` for Linux. None of them is signed with a paid certificate, so
Windows SmartScreen and macOS ask once before the first start.

## Running it

Built with Rust and egui: `cargo build`, then `target/debug/casak`. The window is in Vietnamese.
Windows is where it was written and tried; the macOS and Linux files are built and opened on
GitHub's machines, not yet beside a real Craft Anything there.

For a picture of the window without taking focus: `casak --screenshot shots/now.png`.

Repository: https://github.com/gnolnos/casak

Licensed under MIT or Apache-2.0, at your option. An independent project, not part of Craft Anything.
