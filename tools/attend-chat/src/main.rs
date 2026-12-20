// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

use std::io::{IsTerminal, Write};

use agent_theme::ColorDepth;
use agent_tui::screen::Screen;
use agent_tui::testkit;
use agent_tui::theme::Palette;
use attend_chat::app::Chat;
use attend_chat::{signal, theme, watcher};

const HELP: &str = "attend-chat — interactive chat TUI for attend (ADR-120)

usage: attend-chat [--snap WxH [--keys \"KEYS\"]] [--depth DEPTH]

  Ctrl-C                    exit; with a draft in the compose box, asks first,
                            and with a message waiting to send asks whether to
                            send it (s) or discard it (D). ≡ → Quit does the same
  Enter                     send to the foreground channel, after
                            attend.chat.send_delay seconds (5; 0 sends at once)
                            in which the message waits in the feed counting
                            down. Enter again to the same place joins it on a
                            new line and counts down again. Slash commands run
                            at once. Outside the compose box, the focused
                            element's menu (in the feed, the message's: Reply,
                            Quote, Address, Copy)
  Esc                       in the compose box, recall the newest message
                            waiting into the box, before the draft, unsent; ↑
                            in an empty box does the same, and a click on a
                            waiting message recalls that one. With
                            nothing waiting it clears the status line. Outside
                            the box it closes a menu, a question, the help or
                            the entry dialog, and with nothing open moves along
                            the Esc cycle: the ≡ menu, the tab or column row
                            last focused, the ≡ menu again. It never exits
  Alt+1..9, Alt+0           show the column's channel N (#open is 1), or with 0
                            the operator view ⋯all; again on the channel shown,
                            its menu. Konsole and GNOME Terminal keep Alt+digits
                            for their own tabs; F2 reaches the tabs everywhere
  Ctrl+1..9, Ctrl+0         the same, only where the terminal speaks the kitty
                            keyboard protocol (F1 says whether yours does):
                            without it Ctrl+3 arrives as Esc and the others as
                            other control keys
  F2 / Ctrl+T               the focus to the tab shown (reversed behind a ▸), and
                            again back to the compose box
  Shift+Tab, ↑ ↓            leave the compose box for the feed: Shift+Tab, the
                            Esc cycle's first step; with text, ↑ at the start of
                            its first line or ↓ at the end of its
                            last. Outside it Tab, →, Shift+Tab and ← walk the
                            tabs, the column, the feed and the box. In the feed a
                            character is typed in the box; on the tab bar and the
                            column ? and m work, q asks before quitting, and on a
                            channel's row a digit picks a channel by its number
  Ctrl+N                    ask for a new channel's name in a dialog under +; the
                            compose box and its draft are never borrowed
  Tab                       complete @name #channel /command; with nothing to
                            complete, leave the compose box
  tab menus                 ≡ (first, no number): Theme, Keybinding set, Mouse
                            at start, Settings, Quit. ⋯all (the operator view,
                            every channel together, pinned right): Hide
                            messages here. #open: Hide messages here, Delete
                            read messages for everyone…. A channel: Add agent,
                            Invite agent, Remove agent, Describe, Hide messages
                            here, Delete read messages for everyone…, Leave,
                            Seal, Delete channel. Add agent makes the agent a
                            member; Invite agent asks it to join, and it joins
                            itself; Seal waits on attend (ADR-404 D4) and is
                            set back. The + slot (or Ctrl+N) asks for a new
                            channel's name with no menu.
                            The bar holds one channel tab, the created channel
                            shown
  cleanup                   Hide messages here hides what the tab holds now, in
                            this chat only, kept across restarts. Delete read
                            messages for everyone… picks an age (Current
                            sessions, Today, All, Custom…); its question opens
                            at once, counting, fills in the count, counts down a
                            minute, and y runs `attend message delete`; Undo
                            delete follows it on the menu.
                            A DM view's row and tab and a claude's row carry the
                            pair for the DMs with it, and a dead claude's row
                            Tombstone…. A click on the Agents heading counts
                            the ended sessions and offers Tombstone ended
                            sessions… (N), then Undo tombstone for that batch.
                            Each asks first: y goes ahead
  Ctrl+X Ctrl+S             send now, to a quiet agent too, in any terminal
                            (Claude Code's chord; Ctrl+Enter does the same where
                            the terminal reports it)
  Shift-Enter / Alt-Enter   insert newline
  Left / Right / Home / End move cursor
  Backspace / Delete        edit
  PgUp / PgDn               scroll the messages
  Alt+m                     mouse on or off; on at the start (attend.chat.mouse);
                            off, the terminal selects text and middle-click pastes
  F1                        the keys
  mouse (on)                click a tab or a channel in the column to show it,
                            and again for its menu; a right click on a tab, a
                            column row or a sender's name opens its menu at
                            once; the destination flag, the menu of the
                            channel it names; a message to select it; the
                            compose box to place the cursor; a chip to complete it;
                            the wheel scrolls the messages; Shift-drag selects
                            text in most terminals

  The colours follow the agent-ways theme (`ways settings theme`). Which keys
  reach the tabs, and whether the mouse starts on, are attend.chat.* settings:
  /config lists and sets them, as does `ways settings`. ≡ → Settings lists
  them with mods.attend.listening and mods.attend.keepwarm, and sets each one
  where you pick: the user file, or a project's .agents/ways.yaml.

  --snap WxH     print one frame at W by H in agent-tui's frame format, headless
  --keys KEYS    keys for --snap, space separated (`text:hi enter tab esc alt-1 ctrl-3 f2` …),
                 and the mouse: `click:COL,ROW`, `wheel:up@COL,ROW` (from 0, top left);
                 a dry run: Enter sends nothing to the bus and runs no slash command
  --depth DEPTH  colour depth: truecolor, 256, 16 or none; the terminal's by default
";

/// What the command line asked for.
struct Args {
    snap: Option<(u16, u16)>,
    keys: Vec<String>,
    depth: Option<ColorDepth>,
}

fn usage(msg: &str) -> ! {
    eprintln!("attend-chat: {msg}");
    std::process::exit(2);
}

fn parse_args(args: &[String]) -> Args {
    let mut out = Args { snap: None, keys: Vec::new(), depth: None };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--snap" => {
                let v = it.next().unwrap_or_else(|| usage("--snap needs WxH"));
                let (w, h) = v.split_once('x').unwrap_or_else(|| usage("--snap needs WxH"));
                match (w.parse(), h.parse()) {
                    (Ok(w), Ok(h)) if w > 0 && h > 0 => out.snap = Some((w, h)),
                    _ => usage("--snap needs WxH"),
                }
            }
            "--keys" => out.keys = it.next().unwrap_or_else(|| usage("--keys needs keys")).split_whitespace().map(str::to_string).collect(),
            "--depth" => {
                out.depth = Some(match it.next().map(String::as_str) {
                    Some("truecolor") => ColorDepth::TrueColor,
                    Some("256") => ColorDepth::Ansi256,
                    Some("16") => ColorDepth::Ansi16,
                    Some("none") => ColorDepth::NoColor,
                    _ => usage("--depth: one of truecolor, 256, 16, none"),
                })
            }
            other => usage(&format!("unknown argument `{other}`; see --help")),
        }
    }
    if !out.keys.is_empty() && out.snap.is_none() {
        usage("--keys goes with --snap");
    }
    out
}

/// The test kit's script: keys, `alt-<c>`, and the mouse (`click:C,R`,
/// `wheel:up@C,R`).
fn events(tokens: &[String]) -> Vec<agent_tui::ratatui::crossterm::event::Event> {
    testkit::parse_events(tokens.iter().map(String::as_str)).unwrap_or_else(|e| usage(&format!("--keys: {e}")))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Only the print-and-exit answers take the default SIGPIPE. The screen
    // keeps Rust's: a failed write comes back as an error, so the terminal
    // is put back before the process ends.
    if args.iter().any(|a| matches!(a.as_str(), "--version" | "-V" | "--help" | "-h")) {
        agent_fmt::exit_quietly_on_closed_pipe();
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("attend-chat {} ({})", env!("CARGO_PKG_VERSION"), env!("ATTEND_CHAT_COMMIT"));
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return;
    }
    let args = parse_args(&args);
    // The composition root: Claude Code's adapter registers its running
    // sessions in attend's registry and judges their processes; the roster
    // and liveness read the registry.
    //
    // References:
    // - ADR-420 items 1 and 4.
    attend_presence::presence::install(vec![Box::new(harness_claude::ClaudeSessions::user())]);
    // The screen needs a terminal on both ends. Started anywhere else (a
    // Monitor, a pipe) it says so and exits, before it takes a terminal or
    // installs a signal handler.
    if args.snap.is_none() && !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        usage("needs a terminal; `attend message inbox` prints messages, `attend message send` sends one");
    }

    let (tx, rx) = std::sync::mpsc::channel::<watcher::Delivery>();
    let base = signal::signals_base();
    let own = signal::Own::here();
    if let Err(e) = watcher::spawn_watcher(base.clone(), own.tray, own.person, tx) {
        eprintln!("attend-chat: failed to start signal watcher: {e}");
        eprintln!("  signals base: {}", base.display());
        eprintln!("  (no point opening the TUI — nothing would stream in.)");
        std::process::exit(1);
    }

    let choice = theme::choice();
    let depth = args.depth.unwrap_or_else(ColorDepth::detect);
    let chat = Chat::new(Some(rx), Palette::terminal(depth), choice.shape).theme(choice.active.as_deref());

    if let Some((w, h)) = args.snap {
        // Headless: the backlog the watcher read at start, the keys, one
        // frame. No heartbeat: a snapshot is no presence. A dry run: Enter
        // sends nothing and runs no slash command.
        let mut chat = chat.heartbeat(false).dry_run(true);
        chat.tick();
        // A frame before each key, as the terminal draws one before it
        // reads the next: what a key does can depend on what was drawn,
        // such as a page's height.
        testkit::play(&mut chat, &events(&args.keys), Some((w, h)));
        let frame = testkit::frame(&testkit::render_screen(&mut chat, w, h));
        let _ = std::io::stdout().write_all(frame.as_bytes());
        std::process::exit(0);
    }

    // The shell's signal handler stays installed after it closes, so the
    // process ends here, with 128 plus the signal when one ended it.
    // The tab the last chat showed opens again, unless its channel is gone
    // or left. What the last chat kept unsent, at a hangup or Send and
    // quit, opens in the compose box, on that draft's own tab.
    // A panic keeps what waits and the draft, as the unasked end does, and
    // so does a forced exit, which ends the process without that end.
    attend::watch_startups();
    attend_chat::app::keep_on_panic();
    attend_chat::app::keep_on_forced_exit();
    let code = match agent_tui::run(chat.reopen_last_tab(attend_chat::hidden::state_dir()).restore_unsent().into_app()) {
        Ok(session) => session.signal.map_or(0, |sig| 128 + sig),
        Err(e) => {
            eprintln!("attend-chat: terminal: {e}");
            1
        }
    };
    // The person leaves with the chat: without this their heartbeat stays
    // fresh for its grace window, and an agent's send to a channel they
    // were the only other member of passes as read (ADR-170). A second
    // chat under the same name touches it again within its refresh.
    let _ = attend_presence::heartbeat::clear(&signal::human_member_id());
    std::process::exit(code);
}
