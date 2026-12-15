// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The chat screen through `agent-tui`'s test kit (ADR-504 §12): golden
//! frames of the tab strip, the legend, the message feed, the slash input
//! and the theme, at 80x25 and the reference size, and the keys driven
//! through the real key handler.
//!
//! Every test runs against one fixture home: `HOME` and the XDG
//! directories point into a temp directory set up once, before any test
//! reads them, so the real attend cache and agent-ways config are never
//! read or written. Frames pin the clock and the UTC offset.
//!
//! `AGENT_TUI_BLESS=1` records the frames for review; `AGENT_TUI_DUMP=<dir>`
//! writes every frame checked.

#[allow(dead_code)]
mod support;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, UNIX_EPOCH};

use agent_theme::ColorDepth;
use agent_tui::ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use agent_tui::screen::Screen;
use agent_tui::testkit::{self, Goldens};
use agent_tui::theme::{Palette, Shape};
use attend_chat::app::Chat;
use attend_chat::signal::{Channel, Signal};
use attend_chat::tabs::Tab;

/// 2026-10-02 14:00 UTC.
const NOW: u64 = 1_790_949_600;

/// Two claudes, one of them in `#deploy`, and a human.
const ALPHA: &str = "/work/alpha";
const BETA: &str = "/work/beta";
const ALPHA_SID: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const BETA_SID: &str = "bbbbbbbb-0000-4000-8000-000000000002";

struct Fixture {
    root: PathBuf,
}

/// A file a message attaches. Its path is in the frame, so it is one
/// every Unix test host has, not one under the fixture's temp directory.
const SHOT: &str = "/bin/sh";

fn fixture() -> &'static Fixture {
    static F: OnceLock<Fixture> = OnceLock::new();
    F.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("attend-chat-screen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home", "config", "cache", "state", "data"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        // Set once, before any test reads them: every test calls this first.
        std::env::set_var("HOME", root.join("home"));
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
        std::env::set_var("XDG_STATE_HOME", root.join("state"));
        std::env::set_var("XDG_DATA_HOME", root.join("data"));
        std::env::set_var("USER", "aaron");
        // Enter sends at once, as before the send delay; the delay's own
        // frames set it (`Chat::send_delay`).
        attend_chat::settings::set("send_delay", "0", &attend_config::user_path(), &root).unwrap();
        remove_at_exit(&root);
        let base = attend_chat::signal::signals_base();
        std::fs::create_dir_all(&base).unwrap();
        let g = attend_groups::Groups::new(&base, BETA_SID);
        g.join("deploy", true).unwrap();
        g.set_description("deploy", "rollout coordination").unwrap();
        attend_groups::Groups::new(&base, "").create("infra", None).unwrap();
        // gamma invited to #deploy four minutes before the frames' clock:
        // the column lists it there, set back, under beta (ADR-405,
        // amendment of 2026-10-15).
        std::fs::write(base.join(format!("@deploy/{GAMMA_SID}.invite")), format!("by: aaron\nat: {}\n", NOW - 240)).unwrap();
        // gamma last beat an hour ago: quiet, and not gone, so the prune
        // of invitations to sessions that have gone keeps its invitation.
        attend_presence::heartbeat::touch(GAMMA_SID).unwrap();
        let beat = std::fs::File::options().write(true).open(attend_presence::heartbeat::heartbeat_path(GAMMA_SID)).unwrap();
        beat.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
        // A channel `_groups.yaml` still names after its directory was
        // swept: the left column lists it, set back (ADR-405).
        attend_groups::Groups::new(&base, ALPHA_SID).join("archive", false).unwrap();
        let _ = std::fs::remove_dir_all(base.join("@archive"));
        for sid in [ALPHA_SID, BETA_SID] {
            attend_presence::heartbeat::touch(sid).unwrap();
        }
        assert!(Path::new(SHOT).is_file(), "the attachment the frames show");
        Fixture { root }
    })
}

/// Remove the fixture's directory when the process exits: the fixture is a
/// static, which is never dropped.
#[cfg(unix)]
fn remove_at_exit(root: &Path) {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    extern "C" fn remove() {
        if let Some(root) = ROOT.get() {
            let _ = std::fs::remove_dir_all(root);
        }
    }
    let _ = ROOT.set(root.to_path_buf());
    // SAFETY: `remove` is a plain function with no arguments, as atexit
    // takes; it touches only the static set above.
    unsafe {
        libc::atexit(remove);
    }
}

#[cfg(not(unix))]
fn remove_at_exit(_root: &Path) {}

fn sig(from: &str, cwd: &str, ago: u64, channel: Channel, message: &str) -> Signal {
    support::hold_name(from, cwd);
    Signal {
        id: format!("t-{ago}"),
        from: from.into(),
        project: cwd.rsplit('/').next().unwrap_or("").into(),
        cwd: cwd.into(),
        reply_to: None,
        message: message.into(),
        ts: NOW - ago,
        channel,
        tray: String::new(),
        beside_post: false,
        sender: None,
    }
}

/// The transcript the frames show: broadcast, a channel message, a human
/// with a dropped file, and a long message that wraps.
fn transcript() -> Vec<Signal> {
    vec![
        sig(&format!("claude:{ALPHA_SID}"), ALPHA, 600, Channel::Open, "starting the theme port; the legend moves first"),
        sig(&format!("claude:{BETA_SID}"), BETA, 300, Channel::Group("deploy".into()), "rollout is green on staging\nproduction at 15:00"),
        sig("external:aaron@kitty", "/home/aaron", 120, Channel::Open, &format!("the shell this ran under: {SHOT}")),
        sig(
            &format!("claude:{ALPHA_SID}"),
            ALPHA,
            30,
            Channel::Open,
            "a longer message, so the feed shows how a body wraps beside its chip when it runs past the width of the row it is given",
        ),
    ]
}

fn chat_at(depth: ColorDepth, theme: Option<&str>) -> Chat {
    let f = fixture();
    let dir = f.root.join("config/agent-ways/themes");
    let (painter, _) = agent_theme::Painter::named_in(theme, Some(&dir), depth);
    // The frames before the left column (ADR-405) keep the legend row;
    // the column's own tests turn it on (`chat_side`). Each chat keeps its
    // Hide messages here watermarks to itself: one test's hide never
    // empties another's feed.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let hidden = f.root.join(format!("hidden-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let mut c = Chat::new(None, Palette { painter }, Shape::PLAIN)
        .hidden_file(hidden)
        .sidebar(false)
        .heartbeat(false)
        // A question's yes arms at once: the delay has tests of its own.
        .question_arm(Duration::ZERO)
        .pinned(UNIX_EPOCH + Duration::from_secs(NOW), 0);
    for s in transcript() {
        c.push(s);
    }
    c
}

fn chat() -> Chat {
    chat_at(ColorDepth::Ansi16, None)
}

fn goldens() -> Goldens {
    // Read at run time: a test binary reused from another checkout keeps the
    // path it was built at.
    Goldens::new(std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())).join("tests/golden"))
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn typed(c: &mut Chat, s: &str) {
    assert!(testkit::drive(c, &s.chars().map(|ch| key(KeyCode::Char(ch))).collect::<Vec<_>>()));
}

fn press(c: &mut Chat, k: KeyEvent) -> bool {
    testkit::drive(c, &[k])
}

/// The reference size beside 80x25.
const SIZES: [(u16, u16); 2] = [(80, 25), (120, 40)];

fn shoot(g: &mut Goldens, name: &str, c: &mut Chat) {
    for (w, h) in SIZES {
        g.check(&format!("{name}-{w}x{h}"), &testkit::render_screen(c, w, h));
    }
}

#[test]
fn golden_merged_feed_tabs_and_compose() {
    let mut g = goldens();
    shoot(&mut g, "merged", &mut chat());
    g.finish();
}

#[test]
fn golden_channel_tab_filters_the_feed_and_shows_its_description() {
    let mut g = goldens();
    let mut c = chat();
    // Alt+2: the column's second channel, #deploy. Ctrl+digits do not
    // arrive here, so Alt+digits stand in.
    press(&mut c, alt('2'));
    assert_eq!(c.foreground(), &Tab::Channel("deploy".into()));
    shoot(&mut g, "channel-deploy", &mut c);
    g.finish();
}

#[test]
fn golden_legends_mark_what_tab_completes() {
    let mut g = goldens();
    let mut c = chat();
    typed(&mut c, "@");
    g.check("legend-agents-80x25", &testkit::render_screen(&mut c, 80, 25));
    let mut c = chat();
    typed(&mut c, "#de");
    g.check("legend-groups-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

/// The agent chips run in Tab's cycle: live claudes first, so a claude
/// gone quiet since its last message is not the first chip while Tab
/// goes to a live one first.
#[test]
fn the_agent_chips_run_in_tabs_cycle() {
    let mut c = chat();
    c.push(sig("claude:dddddddd-0000-4000-8000-000000000004", "/work/delta", 10, Channel::Open, "gone quiet since"));
    typed(&mut c, "@");
    let rows = testkit::rows(&testkit::render_screen(&mut c, 120, 40));
    let helper = &rows[rows.len() - 2];
    let chips: Vec<String> = helper.split_whitespace().filter_map(|w| w.strip_prefix('@')).filter(|n| *n != "aaron").map(String::from).collect();
    let mut cycle: Vec<String> = Vec::new();
    for _ in 0..chips.len() {
        press(&mut c, key(KeyCode::Tab));
        cycle.push(c.input().text().trim().trim_start_matches('@').to_string());
    }
    assert_eq!(chips.len(), 3, "two live claudes and the quiet one: {helper}");
    assert_eq!(chips, cycle, "the chips in Tab's order: {helper}");
}

#[test]
fn golden_slash_input_legend_help_and_subcommands() {
    let mut g = goldens();
    let mut c = chat();
    typed(&mut c, "/");
    g.check("slash-80x25", &testkit::render_screen(&mut c, 80, 25));
    typed(&mut c, "chan");
    g.check("slash-partial-80x25", &testkit::render_screen(&mut c, 80, 25));
    typed(&mut c, "nels ");
    g.check("slash-subcommands-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

#[test]
fn golden_an_error_holds_the_input_and_shows_in_the_status_line() {
    let mut g = goldens();
    let mut c = chat();
    typed(&mut c, "/bogus");
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.input().text(), "/bogus", "a failure leaves the input to edit");
    assert!(c.status().contains("bogus"), "{}", c.status());
    g.check("status-error-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

#[test]
fn golden_compose_grows_with_its_lines() {
    let mut g = goldens();
    let mut c = chat();
    typed(&mut c, "first line");
    press(&mut c, KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
    typed(&mut c, "second line, then a path: ");
    typed(&mut c, SHOT);
    g.check("compose-multiline-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

#[test]
fn golden_theme_chosen_at_truecolor_and_without_colour() {
    let mut g = goldens();
    shoot(&mut g, "theme-nord-truecolor", &mut chat_at(ColorDepth::TrueColor, Some("nord")));
    g.check("theme-nord-256-80x25", &testkit::render_screen(&mut chat_at(ColorDepth::Ansi256, Some("nord")), 80, 25));
    g.check("no-color-80x25", &testkit::render_screen(&mut chat_at(ColorDepth::NoColor, Some("nord")), 80, 25));
    g.finish();
}

#[test]
fn a_chosen_theme_at_16_colours_is_the_terminal_palette_whole() {
    let default = testkit::frame(&testkit::render_screen(&mut chat_at(ColorDepth::Ansi16, None), 80, 25));
    let nord16 = testkit::frame(&testkit::render_screen(&mut chat_at(ColorDepth::Ansi16, Some("nord")), 80, 25));
    assert_eq!(default, nord16);
    let nord = testkit::frame(&testkit::render_screen(&mut chat_at(ColorDepth::TrueColor, Some("nord")), 80, 25));
    assert_ne!(default, nord, "at truecolor the chosen theme draws");
}

#[test]
fn without_colour_no_cell_is_coloured() {
    let buf = testkit::render_screen(&mut chat_at(ColorDepth::NoColor, Some("nord")), 80, 25);
    use agent_tui::ratatui::style::Color;
    assert!(buf.content().iter().all(|c| c.fg == Color::Reset && c.bg == Color::Reset));
}

/// Ctrl-C ends the chat; Esc never does, whether or not the terminal
/// reports Ctrl+digits (where it does not, Ctrl+3 is this same Esc).
#[test]
fn ctrl_c_ends_the_chat_and_esc_never_does() {
    for enhanced in [true, false] {
        let mut c = chat().enhanced(enhanced);
        assert!(press(&mut c, key(KeyCode::Esc)) && press(&mut c, key(KeyCode::Esc)), "enhanced {enhanced}");
        assert!(!press(&mut c, KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)), "enhanced {enhanced}");
    }
}

/// Tab on an empty line has nothing to complete: it leaves the box and
/// shows nothing. Alt+digit picks a channel by the column's number, the
/// column hidden or not; 0 is the operator view.
#[test]
fn tab_on_an_empty_input_leaves_the_box_and_alt_digits_pick_a_channel() {
    let mut c = chat();
    press(&mut c, key(KeyCode::Tab));
    assert_eq!(c.foreground(), &Tab::Merged, "Tab shows nothing");
    assert!(text(&mut c, 80, 25).lines().next().is_some_and(|r| r.contains("▸≡")), "it leaves the box, forward to ≡");
    press(&mut c, key(KeyCode::BackTab));
    press(&mut c, alt('2'));
    assert_eq!(c.foreground(), &Tab::Channel("deploy".into()));
    press(&mut c, alt('3'));
    assert_eq!(c.foreground(), &Tab::Channel("infra".into()));
    press(&mut c, alt('9'));
    assert_eq!(c.foreground(), &Tab::Channel("infra".into()), "a number past the channels does nothing");
    drawn(&mut c, &[alt('0')], 80, 25);
    assert_eq!(c.foreground(), &Tab::Merged, "0 is the operator view");
    assert!(c.input().is_empty(), "Alt+digit types nothing");
}

#[test]
fn tab_with_text_completes_commands_channels_and_agents() {
    let mut c = chat();
    typed(&mut c, "/he");
    press(&mut c, key(KeyCode::Tab));
    assert_eq!(c.input().text(), "/help ");
    assert_eq!(c.foreground(), &Tab::Merged, "completion does not cycle tabs");
    let mut c = chat();
    typed(&mut c, "#dep");
    press(&mut c, key(KeyCode::Tab));
    assert_eq!(c.input().text(), "#deploy ");
    let mut c = chat();
    typed(&mut c, "/channels cr");
    press(&mut c, key(KeyCode::Tab));
    assert_eq!(c.input().text(), "/channels create ");
}

#[test]
fn editing_keys_reach_the_input() {
    let mut c = chat();
    typed(&mut c, "helo");
    press(&mut c, key(KeyCode::Left));
    typed(&mut c, "l");
    press(&mut c, key(KeyCode::End));
    press(&mut c, KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
    typed(&mut c, "x");
    press(&mut c, key(KeyCode::Backspace));
    press(&mut c, key(KeyCode::Home));
    press(&mut c, key(KeyCode::Delete));
    assert_eq!(c.input().text(), "hello\n");
    assert_eq!(c.input().cursor(), 6);
}

#[test]
fn enter_runs_a_command_and_clear_hides_the_messages_here() {
    let mut c = chat();
    typed(&mut c, "/help");
    press(&mut c, key(KeyCode::Enter));
    assert!(c.input().is_empty());
    assert!(c.status().starts_with("available:"), "{}", c.status());
    typed(&mut c, "/clear");
    press(&mut c, key(KeyCode::Enter));
    assert!(bar(&mut c).contains("hide the messages so far in ⋯all?"), "asks first: {}", bar(&mut c));
    press(&mut c, key(KeyCode::Char('y')));
    assert!(c.status().starts_with("hid ") && c.status().ends_with(" in ⋯all; nothing was deleted"), "{}", c.status());
    assert!(!c.signals().is_empty(), "the chat holds them still");
    assert!(!text(&mut c, 80, 25).contains("rollout is green"), "the view shows none of them");
}

#[test]
fn enter_sends_to_the_fixture_bus_and_clears_the_input() {
    let mut c = chat();
    typed(&mut c, "hello from the screen test");
    press(&mut c, key(KeyCode::Enter));
    assert!(c.input().is_empty());
    assert!(c.status().starts_with("sent:"), "{}", c.status());
    let base = attend_chat::signal::broadcast_dir();
    assert!(base.starts_with(&fixture().root), "the send stays in the fixture");
    let found = std::fs::read_dir(&base).unwrap().flatten().any(|e| {
        std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("hello from the screen test"))
    });
    assert!(found);
}

#[test]
fn page_up_scrolls_the_feed_back_and_page_down_returns() {
    let mut c = chat();
    let bottom = testkit::text(&testkit::render_screen(&mut c, 80, 16));
    press(&mut c, key(KeyCode::PageUp));
    let back = testkit::text(&testkit::render_screen(&mut c, 80, 16));
    assert_ne!(bottom, back, "a page back moves the feed");
    for _ in 0..10 {
        press(&mut c, key(KeyCode::PageUp));
    }
    let top = testkit::text(&testkit::render_screen(&mut c, 80, 16));
    assert!(top.contains("starting the theme port"), "the scroll stops at the oldest message: {top}");
    for _ in 0..10 {
        press(&mut c, key(KeyCode::PageDown));
    }
    assert_eq!(testkit::text(&testkit::render_screen(&mut c, 80, 16)), bottom);
}

#[test]
fn the_watcher_feeds_the_screen_on_tick() {
    let (tx, rx) = std::sync::mpsc::channel();
    fixture();
    let mut c = Chat::new(Some(rx), Palette::default(), Shape::PLAIN).heartbeat(false);
    tx.send(sig("external:aaron@kitty", "/home/aaron", 0, Channel::Open, "arrived").into()).unwrap();
    c.tick();
    assert_eq!(c.signals().len(), 1);
    assert!(testkit::text(&testkit::render_screen(&mut c, 80, 25)).contains("arrived"));
}

#[test]
fn an_unchanged_screen_is_copied_not_drawn_again() {
    let mut c = chat();
    for _ in 0..50 {
        testkit::render_screen(&mut c, 80, 25);
    }
    assert_eq!(c.draws(), 1, "fifty idle frames draw once");
    let copied = testkit::frame(&testkit::render_screen(&mut c, 80, 25));
    typed(&mut c, "x");
    testkit::render_screen(&mut c, 80, 25);
    assert_eq!(c.draws(), 2, "a key draws afresh");
    testkit::render_screen(&mut c, 100, 25);
    assert_eq!(c.draws(), 3, "a resize draws afresh");
    let (tx, rx) = std::sync::mpsc::channel();
    let mut c = Chat::new(Some(rx), Palette::default(), Shape::PLAIN).heartbeat(false);
    testkit::render_screen(&mut c, 80, 25);
    c.tick();
    testkit::render_screen(&mut c, 80, 25);
    let before = c.draws();
    tx.send(sig("external:aaron@kitty", "/home/aaron", 0, Channel::Open, "new").into()).unwrap();
    c.tick();
    testkit::render_screen(&mut c, 80, 25);
    assert_eq!(c.draws(), before + 1, "a new message draws afresh");
    // The copy is the frame itself.
    let mut c = chat();
    let first = testkit::frame(&testkit::render_screen(&mut c, 80, 25));
    assert_eq!(testkit::frame(&testkit::render_screen(&mut c, 80, 25)), first);
    assert!(!copied.is_empty());
}

#[test]
fn a_failed_command_leaves_the_view_paged_back_and_a_success_returns() {
    let mut c = chat();
    testkit::render_screen(&mut c, 80, 16);
    press(&mut c, key(KeyCode::PageUp));
    testkit::render_screen(&mut c, 80, 16);
    let back = c.scroll();
    assert!(back > 0);
    typed(&mut c, "/bogus");
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.scroll(), back, "an error does not move the view");
    for _ in 0..6 {
        press(&mut c, key(KeyCode::Backspace));
    }
    typed(&mut c, "/help");
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.scroll(), 0, "a success shows the newest");
}

#[test]
fn a_huge_message_reaches_its_tail() {
    let mut c = chat_at(ColorDepth::Ansi16, None);
    let body: String = (0..70_000).map(|i| format!("row {i}\n")).collect();
    c.push(sig("external:aaron@kitty", "/home/aaron", 0, Channel::Open, body.trim_end()));
    let text = testkit::text(&testkit::render_screen(&mut c, 80, 25));
    assert!(text.contains("row 69999"), "{text}");
}

#[test]
fn the_compose_box_wraps_by_word() {
    let mut c = chat();
    typed(&mut c, &"word ".repeat(20));
    let text = testkit::text(&testkit::render_screen(&mut c, 40, 25));
    let compose: Vec<&str> = text.lines().filter(|l| l.starts_with("│ >") || l.starts_with("│  ")).collect();
    assert!(compose.len() >= 2, "{text}");
    assert!(compose.iter().all(|l| !l.contains("wor ") && !l.contains(" ord")), "no word is split: {compose:?}");
}

#[test]
fn the_feed_shows_dates_once_the_day_changes() {
    // 23:59 UTC, then 00:01 the next day, with the screen idle between.
    let late = UNIX_EPOCH + Duration::from_secs(NOW + 10 * 3600 - 60);
    let mut c = chat_at(ColorDepth::Ansi16, None).pinned(late, 0);
    c.tick();
    assert!(testkit::text(&testkit::render_screen(&mut c, 80, 25)).contains("13:59"));
    let mut c = c.pinned(late + Duration::from_secs(120), 0);
    c.tick();
    let text = testkit::text(&testkit::render_screen(&mut c, 80, 25));
    assert!(text.contains("10-02 13:59"), "yesterday's times show their date: {text}");
}

#[test]
fn a_short_terminal_keeps_the_compose_cursor_in_view() {
    let mut c = chat();
    typed(&mut c, "one two three four five six seven eight nine ten eleven twelve");
    let text = testkit::text(&testkit::render_screen(&mut c, 30, 10));
    assert!(text.contains("twelve"), "the row with the cursor is shown: {text}");
}

/// Each key after a frame at `w` by `h`, as the terminal draws one before
/// it reads the next key: what a key does can depend on the frame, such
/// as a page's height.
fn drawn(c: &mut Chat, keys: &[KeyEvent], w: u16, h: u16) -> bool {
    keys.iter().all(|k| {
        testkit::render_screen(c, w, h);
        press(c, *k)
    })
}

fn chars(s: &str) -> Vec<KeyEvent> {
    s.chars().map(|ch| key(KeyCode::Char(ch))).collect()
}

#[test]
fn golden_compose_and_send_to_the_foreground_channel() {
    let mut g = goldens();
    let mut c = chat();
    // Alt+2 is #deploy, the column's second channel, where beta is a live
    // member.
    drawn(&mut c, &[alt('2')], 80, 25);
    drawn(&mut c, &chars("ship it at 15:00"), 80, 25);
    g.check("compose-deploy-80x25", &testkit::render_screen(&mut c, 80, 25));
    drawn(&mut c, &[key(KeyCode::Enter)], 80, 25);
    assert!(c.input().is_empty());
    assert_eq!(c.status(), "sent → #deploy");
    g.check("sent-deploy-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

#[test]
fn golden_channel_switch_by_alt_digit() {
    let mut g = goldens();
    let mut c = chat();
    drawn(&mut c, &[alt('3')], 80, 25);
    assert_eq!(c.foreground(), &Tab::Channel("infra".into()));
    g.check("channel-infra-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

#[test]
fn golden_a_slash_command_runs_and_says_so() {
    let mut g = goldens();
    let mut c = chat();
    drawn(&mut c, &chars("/help"), 80, 25);
    drawn(&mut c, &[key(KeyCode::Enter)], 80, 25);
    assert!(c.status().starts_with("available:"), "{}", c.status());
    g.check("slash-help-ran-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

fn alt(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT)
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }
}

/// The chat starts with the mouse on, so a click reaches the tabs and the
/// column (`attend.chat.mouse`). Alt+m is the shell's toggle beside a text
/// entry, where m types; the bottom bar says which way it is, and how to
/// select while it is on.
#[test]
fn golden_alt_m_turns_the_mouse_off_and_on_and_m_types() {
    let mut g = goldens();
    let mut c = chat();
    assert!(c.app().mouse_on(), "a chat starts with the mouse on");
    drawn(&mut c, &[alt('m')], 80, 25);
    assert!(!c.app().mouse_on(), "Alt+m gives the terminal its mouse");
    drawn(&mut c, &[alt('m')], 80, 25);
    assert!(c.app().mouse_on());
    assert!(c.input().is_empty(), "Alt+m types nothing");
    g.check("mouse-on-80x25", &testkit::render_screen(&mut c, 80, 25));
    drawn(&mut c, &[key(KeyCode::Char('m'))], 80, 25);
    assert_eq!(c.input().text(), "m", "a plain m is text");
    assert!(c.app().mouse_on());
    g.finish();
}

/// With the mouse on, a middle click pastes nothing; the bar says how to
/// paste.
#[test]
fn a_middle_click_says_how_to_paste() {
    let mut c = chat();
    drawn(&mut c, &[alt('m')], 80, 25);
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Middle), 10, 20));
    assert!(c.input().is_empty());
    let bar = testkit::rows(&testkit::render_screen(&mut c, 120, 25)).pop().expect("a bar");
    assert!(bar.contains("middle-click pastes with the mouse off"), "{bar}");
}

/// The quit modal owns the keys: typing on past a Ctrl-C reaches neither
/// the draft nor the modal's answer, and Esc goes back to the draft as it
/// was.
#[test]
fn typing_past_ctrl_c_leaves_the_modal_open_and_the_draft_as_it_was() {
    let mut c = chat();
    drawn(&mut c, &chars("half a thought"), 80, 25);
    assert!(drawn(&mut c, &[ctrl('c')], 80, 25));
    assert!(drawn(&mut c, &chars("yes"), 80, 25), "the chat stays open");
    assert!(drawn(&mut c, &[key(KeyCode::Backspace), key(KeyCode::Left), key(KeyCode::Enter)], 80, 25));
    assert!(!c.app().guarding(), "Enter presses the focused Back");
    assert_eq!(c.input().text(), "half a thought", "nothing reached the draft");
    assert!(drawn(&mut c, &[ctrl('c')], 80, 25));
    assert!(drawn(&mut c, &chars("xyz"), 80, 25) && c.app().guarding(), "a key that is no answer leaves the modal open");
}

#[test]
fn a_click_on_a_tab_shows_its_channel_and_a_second_opens_its_menu() {
    let mut c = chat();
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#open").expect("the tab is drawn");
    assert_eq!(y, 0, "the tab, on the bar");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    assert_eq!(c.foreground(), &Tab::Channel("open".into()));
    assert!(!text(&mut c, 80, 25).contains("pick one"), "the first click only shows the channel, as Ctrl+1 does");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    assert!(rows[usize::from(y) + 1].contains("pick one: #open"), "a click on the tab shown opens its menu on the line under it: {rows:#?}");
    assert!(press(&mut c, key(KeyCode::Esc)), "Esc closes the menu");
    // A created channel's tab is there while it is shown, and goes with it.
    press(&mut c, alt('2'));
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#deploy").expect("the tab of the channel shown");
    assert_eq!(y, 0);
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    assert!(text(&mut c, 80, 25).contains("pick one: #deploy"), "one click on it: its menu");
    press(&mut c, key(KeyCode::Esc));
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "⋯all").expect("the tab is drawn");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    assert_eq!(c.foreground(), &Tab::Merged);
    assert!(!testkit::rows(&testkit::render_screen(&mut c, 80, 25))[0].contains("#deploy"), "the channel's tab went with it");
}

#[test]
fn a_tab_click_docks_the_menu_under_the_tab_and_the_key_under_the_row() {
    let mut c = chat_side().enhanced(true);
    press(&mut c, ctrl('2'));
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#deploy").expect("the tab is drawn");
    assert_eq!(y, 0, "the tab, on the bar");
    left(&mut c, (x, y));
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    let title = rows.iter().position(|r| r.contains("pick one: #deploy")).expect("the menu is drawn");
    assert_eq!(title, usize::from(y) + 1, "under the tab: {rows:#?}");
    press(&mut c, key(KeyCode::Esc));
    let row = testkit::rows(&testkit::render_screen(&mut c, 80, 25)).iter().position(|r| r.contains("#deploy") && !r.starts_with(" ≡")).expect("the column's row");
    press(&mut c, ctrl('2'));
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    assert!(rows[row + 1].starts_with("┌pick one: #deploy"), "Ctrl+2 docks under the column's row: {rows:#?}");
}

#[test]
fn golden_a_tab_clicked() {
    let mut g = goldens();
    let mut c = chat();
    press(&mut c, alt('3'));
    assert_eq!(c.foreground(), &Tab::Channel("infra".into()));
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#infra").expect("the tab is drawn");
    // The glyph before the lozenge is part of the target. A click on the
    // tab shown: its menu, docked under the tab.
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x.saturating_sub(3), y));
    assert!(text(&mut c, 80, 25).contains("pick one: #infra"));
    g.check("clicked-infra-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

#[test]
fn the_wheel_scrolls_the_feed_and_not_outside_it() {
    let mut c = chat();
    testkit::render_screen(&mut c, 80, 16);
    c.mouse(mouse(MouseEventKind::ScrollUp, 10, 0));
    assert_eq!(c.scroll(), 0, "the tab bar is not the feed");
    c.mouse(mouse(MouseEventKind::ScrollUp, 10, 5));
    assert_eq!(c.scroll(), 3);
    c.mouse(mouse(MouseEventKind::ScrollDown, 10, 5));
    c.mouse(mouse(MouseEventKind::ScrollDown, 10, 5));
    assert_eq!(c.scroll(), 0);
}

/// A channel's participants take a row above its feed, beneath the tab
/// bar: its member, then its invitee set back. The operator view has no
/// strip and its feed starts under the tab bar. The wheel scrolls the feed
/// where it is drawn, a row lower, and not over the strip.
#[test]
fn a_channel_lists_who_takes_part_above_its_feed_and_the_operator_view_does_not() {
    let mut c = chat();
    let merged = text(&mut c, 80, 16);
    assert!(merged.lines().nth(1).is_some_and(|r| r.starts_with('╭')), "no strip on ⋯all:\n{merged}");
    press(&mut c, alt('2'));
    assert_eq!(c.foreground(), &Tab::Channel("deploy".into()));
    let deploy = text(&mut c, 80, 16);
    let rows: Vec<&str> = deploy.lines().collect();
    assert!(rows[1].contains("◌ invited") && !rows[1].contains('╭'), "the strip under the tab bar:\n{deploy}");
    assert!(rows[2].starts_with('╭'), "the feed a row lower:\n{deploy}");
    c.mouse(mouse(MouseEventKind::ScrollUp, 10, 1));
    assert_eq!(c.scroll(), 0, "the strip is not the feed");
}

/// Ctrl-C over a draft asks first, as the settings shell does over
/// pending edits; Esc goes back to it, and D quits and drops it with no
/// second confirm on the bar.
#[test]
fn golden_ctrl_c_over_a_draft_asks_first() {
    let mut g = goldens();
    let mut c = chat();
    drawn(&mut c, &chars("half a thought"), 80, 25);
    assert!(drawn(&mut c, &[ctrl('c')], 80, 25), "a draft keeps the chat open");
    assert!(c.app().guarding());
    g.check("guard-draft-80x25", &testkit::render_screen(&mut c, 80, 25));
    assert!(drawn(&mut c, &[key(KeyCode::Esc)], 80, 25));
    assert!(!c.app().guarding());
    assert_eq!(c.input().text(), "half a thought", "back to the draft as it was");
    assert!(drawn(&mut c, &[ctrl('c')], 80, 25), "^C asks again");
    assert!(c.app().guarding());
    assert!(!drawn(&mut c, &[key(KeyCode::Char('D'))], 80, 25), "D quits and drops the draft");
    let bar = testkit::rows(&testkit::render_screen(&mut c, 80, 25)).pop().expect("a bar");
    assert!(!bar.contains("confirm"), "no second confirm on the bar: {bar}");
    g.finish();
}

#[test]
fn golden_f1_shows_the_keys_from_their_declaration() {
    let mut g = goldens();
    let mut c = chat();
    drawn(&mut c, &[key(KeyCode::F(1))], 80, 25);
    let text = testkit::text(&testkit::render_screen(&mut c, 80, 25));
    for b in c.app().bindings() {
        assert!(text.contains(&b.keys), "the help lists {}: {text}", b.keys);
    }
    g.check("keys-80x25", &testkit::render_screen(&mut c, 80, 25));
    drawn(&mut c, &[key(KeyCode::Char('x'))], 80, 25);
    assert!(c.input().is_empty(), "the key that closes the help types nothing");
    g.finish();
}

/// Every binding the footer shows is one the declaration holds, in its
/// order: the footer writes no key's meaning of its own.
#[test]
fn the_footer_is_the_declaration() {
    let mut c = chat();
    let rows = testkit::rows(&testkit::render_screen(&mut c, 200, 25));
    let bar = rows.last().expect("a bottom bar");
    let shown: Vec<String> =
        c.app().bindings().iter().filter(|b| b.footer).map(|b| format!("{} {}", b.keys, b.label)).collect();
    let footer = bar.split(" │ ").last().expect("the footer").trim_end();
    assert_eq!(footer, shown.join(" · "));
}

#[test]
fn golden_the_feed_paged_back() {
    let mut g = goldens();
    let mut c = chat();
    drawn(&mut c, &[key(KeyCode::PageUp)], 80, 25);
    assert!(c.scroll() > 0);
    g.check("scrolled-back-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

// ── Clicks in the pane (#739) ───────────────────────────────────

fn left(c: &mut Chat, (x, y): (u16, u16)) {
    testkit::render_screen(c, 80, 25);
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
}

/// A right click: the menu of what is under it, at once.
fn right(c: &mut Chat, (x, y): (u16, u16)) {
    testkit::render_screen(c, 80, 25);
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Right), x, y));
}

/// A click on a message cut off at the top of the feed selects it and
/// scrolls it whole into view; the rule under its header turns heavy.
#[test]
fn a_click_on_a_message_selects_it_and_brings_it_into_view() {
    let mut c = chat();
    let buf = testkit::render_screen(&mut c, 80, 18);
    let rows = testkit::rows(&buf);
    // The feed's first row inside its border: part of an older message.
    let top = rows.iter().position(|r| r.starts_with('╭')).expect("the feed") as u16 + 1;
    assert_eq!(c.scroll(), 0);
    testkit::render_screen(&mut c, 80, 18);
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), 10, top));
    assert!(c.scroll() > 0, "scrolled back to show the message whole: {rows:#?}");
    let after = testkit::rows(&testkit::render_screen(&mut c, 80, 18));
    assert!(after[top as usize + 1].contains("━━━━"), "the message's header starts at the top, its rule heavy: {after:?}");
}

/// A click in the compose box puts the cursor on the character under it;
/// a click on the prompt, at the start.
#[test]
fn a_click_in_the_compose_box_places_the_cursor() {
    let mut c = chat();
    typed(&mut c, "hello there");
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "> hello").expect("the compose box");
    left(&mut c, (x + 2 + 6, y));
    assert_eq!(c.input().cursor(), 6, "on the t of there");
    left(&mut c, (x, y));
    assert_eq!(c.input().cursor(), 0, "the prompt is the start");
    left(&mut c, (x + 40, y));
    assert_eq!(c.input().cursor(), 11, "past the text: its end");
    typed(&mut c, "!");
    assert_eq!(c.input().text(), "hello there!");
}

/// A click on a chip of the helper row completes what is being typed to
/// it: a channel after `#`, an agent after `@`, a slash command.
#[test]
fn a_click_on_a_chip_completes_it() {
    let mut c = chat();
    typed(&mut c, "ship it #de");
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    let helper = rows.len() - 2;
    let x = rows[helper].find("#deploy").map(|b| rows[helper][..b].chars().count() as u16).expect("the chip");
    left(&mut c, (x, helper as u16));
    assert_eq!(c.input().text(), "ship it #deploy ");
    assert_eq!(c.input().cursor(), "ship it #deploy ".chars().count());

    let mut c = chat();
    typed(&mut c, "/he");
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    let helper = rows.len() - 2;
    let x = rows[helper].find("/help").map(|b| rows[helper][..b].chars().count() as u16).expect("the chip");
    left(&mut c, (x, helper as u16));
    assert_eq!(c.input().text(), "/help ");
}

/// The mouse as a `--keys` script drives it: the mouse on, a click on the
/// first message, a click in the compose box after typing.
#[test]
fn golden_clicks_in_the_feed_and_the_compose_box() {
    let mut g = goldens();
    let mut c = chat();
    let script = testkit::parse_events(["alt-m", "text:hello", "click:6,3", "click:5,20"]).unwrap();
    assert!(testkit::play(&mut c, &script, Some((80, 25))));
    g.check("clicked-feed-compose-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

// ── The tab menu (Ctrl+digit, F2, clicks) ───────────────────────────

fn ctrl(ch: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
}

fn text(c: &mut Chat, w: u16, h: u16) -> String {
    testkit::text(&testkit::render_screen(c, w, h))
}

/// The bottom bar's row.
fn bar(c: &mut Chat) -> String {
    testkit::rows(&testkit::render_screen(c, 160, 25)).pop().expect("a bottom bar")
}

#[test]
fn ctrl_digit_shows_a_tab_and_a_second_press_opens_its_menu() {
    let mut g = goldens();
    let mut c = chat().enhanced(true);
    drawn(&mut c, &[ctrl('2')], 80, 25);
    assert_eq!(c.foreground(), &Tab::Channel("deploy".into()));
    assert!(!text(&mut c, 80, 25).contains("pick one"), "the first press only shows the tab");
    drawn(&mut c, &[ctrl('2')], 80, 25);
    let shown = text(&mut c, 80, 25);
    for item in ["pick one: #deploy", "Add agent ▸", "Remove agent ▸", "Describe…", "Delete read messages for everyone…", "Join", "Seal", "needs ADR-404 D4", "Delete channel"] {
        assert!(shown.contains(item), "{item}: {shown}");
    }
    assert!(!shown.contains("Leave"), "the human is not in #deploy: Join, not Leave");
    g.check("tab-menu-deploy-80x25", &testkit::render_screen(&mut c, 80, 25));
    assert!(press(&mut c, key(KeyCode::Esc)), "Esc closes the menu, not the chat");
    assert!(!text(&mut c, 80, 25).contains("pick one"));
    assert!(c.input().is_empty(), "Ctrl+digits type nothing");
    g.finish();
}

/// `#open`'s menu from the tab bar: its focus reaches it, left of the
/// operator view, and Enter opens its menu.
fn open_menu(c: &mut Chat) {
    to_tab(c, "#open");
    drawn(c, &[key(KeyCode::Enter)], 80, 25);
}

/// Whether the tab bar `row` has its focus on the slot labelled `label`,
/// numbered or not: without the column a channel's tab carries its number.
fn on_tab(row: &str, label: &str) -> bool {
    row.contains(&format!("▸{label}")) || (1..=9).any(|n| row.contains(&format!("▸{n} {label}")))
}

/// The tab bar's focus on the slot labelled `label`: F2 when the focus is
/// off the bar, then ← along the bar until the `▸` is on it.
fn to_tab(c: &mut Chat, label: &str) {
    if !text(c, 80, 25).lines().next().is_some_and(|r| r.contains('▸')) {
        drawn(c, &[key(KeyCode::F(2))], 80, 25);
    }
    for _ in 0..8 {
        if text(c, 80, 25).lines().next().is_some_and(|r| on_tab(r, label)) {
            return;
        }
        drawn(c, &[key(KeyCode::Left)], 80, 25);
    }
    panic!("no ▸{label}: {}", text(c, 80, 25));
}

#[test]
fn the_menus_differ_by_tab() {
    let mut c = chat().enhanced(true);
    drawn(&mut c, &[ctrl('0')], 80, 25);
    let view = text(&mut c, 80, 25);
    assert!(view.contains("pick one: ⋯all") && view.contains("Hide messages here") && !view.contains("Delete read"), "{view}");
    press(&mut c, key(KeyCode::Esc));
    open_menu(&mut c);
    let open = text(&mut c, 80, 25);
    assert!(open.contains("pick one: #open") && open.contains("Hide messages here") && open.contains("Delete read messages for everyone…") && !open.contains("Delete channel"), "{open}");
}

#[test]
fn the_items_that_drop_something_ask_first_and_y_runs_them() {
    let mut g = goldens();
    let mut c = chat().enhanced(true).dry_run(true);
    // #open's menu puts the harmless item first: Hide messages here.
    let open_hide = |c: &mut Chat| {
        open_menu(c);
        press(c, key(KeyCode::Enter));
    };
    open_hide(&mut c);
    assert!(bar(&mut c).contains("hide the messages so far in #open? nothing is deleted"), "{}", bar(&mut c));
    g.check("tab-menu-confirm-120x40", &testkit::render_screen(&mut c, 120, 40));
    assert!(press(&mut c, key(KeyCode::Esc)), "Esc keeps the messages and the chat");
    assert_eq!(c.status(), "kept");
    open_hide(&mut c);
    press(&mut c, key(KeyCode::Char('y')));
    assert_eq!(c.status(), "dry run: nothing hidden");
    assert!(c.input().is_empty(), "the y answered; it typed nothing");
    // Delete read messages for everyone… opens Delete older than; a dry run
    // of the chat runs no attend.
    open_menu(&mut c);
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Enter));
    assert!(text(&mut c, 80, 25).contains("pick one: delete older than"), "{}", text(&mut c, 80, 25));
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.status(), "dry run: attend message delete not run");
    // Delete channel on a named channel: the last item. `n` keeps the
    // channel and types nothing; another character keeps it and goes on
    // into the draft.
    press(&mut c, ctrl('2'));
    press(&mut c, ctrl('2'));
    press(&mut c, key(KeyCode::End));
    press(&mut c, key(KeyCode::Enter));
    assert!(bar(&mut c).contains("delete #deploy and its history for everyone?"), "{}", bar(&mut c));
    press(&mut c, key(KeyCode::Char('n')));
    assert_eq!((c.status(), c.input().text()), ("kept", ""));
    press(&mut c, ctrl('2'));
    press(&mut c, key(KeyCode::End));
    press(&mut c, key(KeyCode::Enter));
    press(&mut c, key(KeyCode::Char('o')));
    assert_eq!((c.status(), c.input().text()), ("kept", "o"));
    g.finish();
}

/// A click on a tab opens its menu with the first item under the cursor:
/// merged's Hide messages here asks before it hides the view's messages.
#[test]
fn a_click_then_enter_on_merged_asks_before_hiding_the_messages() {
    let mut c = chat().enhanced(true);
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "⋯all").expect("the operator view's tab");
    left(&mut c, (x, y));
    press(&mut c, key(KeyCode::Enter));
    assert!(bar(&mut c).contains("hide the messages so far in ⋯all? nothing is deleted"), "{}", bar(&mut c));
    assert!(text(&mut c, 80, 25).contains("rollout is green"), "nothing hidden before the y");
    press(&mut c, key(KeyCode::Esc));
    assert_eq!((c.status(), c.signals().is_empty()), ("kept", false));
    left(&mut c, (x, y));
    press(&mut c, key(KeyCode::Enter));
    press(&mut c, key(KeyCode::Char('y')));
    assert!(c.status().starts_with("hid ") && c.status().ends_with(" in ⋯all; nothing was deleted"), "{}", c.status());
    assert!(!text(&mut c, 80, 25).contains("rollout is green"), "the view shows none of them");

    // The key help names what a click on a tab does.
    press(&mut c, key(KeyCode::F(1)));
    let help = text(&mut c, 100, 60);
    assert!(help.contains("shows a channel or agent's DMs, again its menu"), "{help}");
}

/// #deploy's menu, then Delete channel: the question waits for its `y`.
fn ask_delete(c: &mut Chat) {
    press(c, ctrl('2'));
    press(c, ctrl('2'));
    press(c, key(KeyCode::End));
    press(c, key(KeyCode::Enter));
    assert!(bar(c).contains("delete #deploy"), "{}", bar(c));
}

/// A `y` after the question was dropped types; it deletes nothing.
fn y_types(c: &mut Chat) {
    press(c, key(KeyCode::Char('y')));
    assert_eq!(c.input().text(), "y", "the question is gone: y is typing");
    assert!(!c.status().starts_with("dry run"), "nothing ran: {}", c.status());
}

#[test]
fn a_tab_change_the_tab_bar_or_a_click_drops_a_waiting_question() {
    // A tab change.
    let mut c = chat().enhanced(true).dry_run(true);
    ask_delete(&mut c);
    press(&mut c, ctrl('3'));
    assert_eq!(c.foreground(), &Tab::Channel("infra".into()));
    assert!(!bar(&mut c).contains("delete #deploy"));
    press(&mut c, key(KeyCode::Char('y')));
    assert_eq!(c.input().text(), "y", "the question is gone: y is typing");
    // The tab bar's focus.
    let mut c = chat().enhanced(true).dry_run(true);
    ask_delete(&mut c);
    press(&mut c, key(KeyCode::F(2)));
    assert_eq!(c.status(), "kept");
    press(&mut c, key(KeyCode::F(2)));
    press(&mut c, key(KeyCode::Char('y')));
    assert_eq!(c.input().text(), "y");
    // A click on a tab.
    let mut c = chat().enhanced(true).dry_run(true);
    ask_delete(&mut c);
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#open").expect("the tab is drawn");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    assert_eq!(c.status(), "kept");
    press(&mut c, key(KeyCode::Esc));
    press(&mut c, key(KeyCode::Char('y')));
    assert_eq!(c.input().text(), "y");
}

// Every key the shell takes before the pane drops a waiting question,
// whatever the bar says after it: a later `y` never answers a question
// that is no longer shown.

/// Ctrl+digit opens the tab menu over the question; Esc closes it, saying
/// nothing.
#[test]
fn ctrl_digit_drops_a_waiting_question() {
    let mut c = chat().enhanced(true).dry_run(true);
    ask_delete(&mut c);
    press(&mut c, ctrl('2'));
    assert_eq!(c.status(), "kept");
    press(&mut c, key(KeyCode::Esc));
    assert!(!bar(&mut c).contains("unchanged") && !bar(&mut c).contains("delete #deploy"), "{}", bar(&mut c));
    y_types(&mut c);
}

/// Alt+m turns the mouse off: the bar says what off means, not the question.
#[test]
fn alt_m_drops_a_waiting_question() {
    let mut c = chat().enhanced(true).dry_run(true);
    ask_delete(&mut c);
    press(&mut c, alt('m'));
    assert_eq!(c.status(), "kept");
    assert!(!c.app().mouse_on());
    assert!(bar(&mut c).contains("the terminal selects text"), "{}", bar(&mut c));
    y_types(&mut c);
}

/// A middle click with the mouse on puts its paste hint in the bar: the
/// question goes first.
#[test]
fn a_middle_click_drops_a_waiting_question() {
    let mut c = chat().enhanced(true).dry_run(true);
    press(&mut c, alt('m'));
    ask_delete(&mut c);
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Middle), 10, 20));
    assert_eq!(c.status(), "kept");
    y_types(&mut c);
}

/// F1 opens the key help over the question; any other key closes it.
#[test]
fn f1_drops_a_waiting_question() {
    let mut c = chat().enhanced(true).dry_run(true);
    ask_delete(&mut c);
    press(&mut c, key(KeyCode::F(1)));
    assert_eq!(c.status(), "kept");
    press(&mut c, key(KeyCode::Esc));
    y_types(&mut c);
}

#[test]
fn the_plus_slot_takes_a_new_channels_name() {
    let mut c = chat().enhanced(true).dry_run(true);
    typed(&mut c, "a draft");
    plus_slot(&mut c);
    assert!(text(&mut c, 80, 25).contains("new channel name"), "{}", text(&mut c, 80, 25));
    assert_eq!(c.input().text(), "a draft", "the compose box is never borrowed");
    typed(&mut c, "no spaces");
    press(&mut c, key(KeyCode::Enter));
    let shown = text(&mut c, 80, 25);
    assert!(shown.contains("new channel name") && shown.contains("no spaces"), "a bad name is refused in the dialog, the name kept: {shown}");
    press(&mut c, key(KeyCode::Esc));
    assert!(!text(&mut c, 80, 25).contains("new channel name"));
    assert_eq!(c.input().text(), "a draft", "the draft as it was");
    plus_slot(&mut c);
    typed(&mut c, "#topic");
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.status(), "dry run: /channels create not run");
    assert_eq!(c.input().text(), "a draft");
}

/// Enter on the `+` slot goes straight to the name's dialog, docked under
/// the slot: no menu between.
#[test]
fn golden_enter_on_the_plus_slot_asks_the_name_at_once() {
    let mut g = goldens();
    let mut c = chat().dry_run(true);
    typed(&mut c, "a draft");
    plus_slot(&mut c);
    let shown = text(&mut c, 80, 25);
    assert!(!shown.contains("pick one") && !shown.contains("New channel…"), "no menu: {shown}");
    assert!(shown.contains("new channel name") && shown.contains("Enter sets · Esc cancels"), "{shown}");
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    assert!(rows[1].contains("new channel name"), "docked on the line under the tab bar: {rows:#?}");
    g.check("new-channel-prompt-80x25", &testkit::render_screen(&mut c, 80, 25));
    // A click on the slot does the same.
    press(&mut c, key(KeyCode::Esc));
    let buf = testkit::render_screen(&mut c, 80, 25);
    // The focus is on the slot, drawn `▸+`.
    let (x, y) = testkit::find(&buf, "+").expect("the slot is drawn");
    assert_eq!(y, 0, "on the bar");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    assert!(text(&mut c, 80, 25).contains("new channel name"), "{}", text(&mut c, 80, 25));
    assert!(!text(&mut c, 80, 25).contains("pick one"));
    g.finish();
}

/// Ctrl+N asks the name in its dialog, the draft left in the compose box,
/// from the box and from the tab bar.
#[test]
fn golden_ctrl_n_asks_a_new_channels_name_and_leaves_the_draft() {
    let mut g = goldens();
    let mut c = chat().dry_run(true);
    typed(&mut c, "a draft");
    press(&mut c, ctrl('n'));
    assert_eq!(c.input().text(), "a draft", "the compose box is never borrowed");
    typed(&mut c, "release");
    g.check("ctrl-n-new-channel-draft-80x25", &testkit::render_screen(&mut c, 80, 25));
    assert_eq!(c.input().text(), "a draft", "the name is typed in the dialog");
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.status(), "dry run: /channels create not run");
    assert_eq!(c.input().text(), "a draft");
    // Pressed again while the name is being typed, it keeps the name.
    press(&mut c, ctrl('n'));
    typed(&mut c, "half");
    press(&mut c, ctrl('n'));
    assert!(text(&mut c, 80, 25).contains("half"), "{}", text(&mut c, 80, 25));
    press(&mut c, key(KeyCode::Esc));
    assert_eq!(c.input().text(), "a draft");
    // From the tab bar.
    press(&mut c, key(KeyCode::F(2)));
    press(&mut c, ctrl('n'));
    assert!(text(&mut c, 80, 25).contains("new channel name"), "{}", text(&mut c, 80, 25));
    press(&mut c, key(KeyCode::Esc));
    assert_eq!(c.input().text(), "a draft");
    g.finish();
}

/// Ctrl+N while a description is being typed keeps the description: the
/// dialog holds the keyboard until it is set or closed.
#[test]
fn ctrl_n_never_throws_away_a_description_being_typed() {
    let mut c = chat().enhanced(true).dry_run(true);
    typed(&mut c, "a draft");
    drawn(&mut c, &[ctrl('2'), ctrl('2')], 80, 25);
    // Add agent, Invite agent, Remove agent, then Describe….
    for _ in 0..3 {
        press(&mut c, key(KeyCode::Down));
    }
    press(&mut c, key(KeyCode::Enter));
    assert!(text(&mut c, 80, 25).contains("describe #deploy"), "{}", text(&mut c, 80, 25));
    typed(&mut c, " half a line");
    press(&mut c, ctrl('n'));
    let shown = text(&mut c, 80, 25);
    assert!(shown.contains("describe #deploy") && shown.contains("half a line") && !shown.contains("new channel name"), "the description stays: {shown}");
    press(&mut c, key(KeyCode::Esc));
    assert_eq!(c.input().text(), "a draft");
}

/// Ctrl+N asks a name; it never sends and never quits. Without the keyboard
/// enhancement the terminal sends the byte 0x0E, which crossterm's parser
/// reads as this same Ctrl+n event (`parse.rs`: `0x01..=0x1A` is
/// Ctrl+letter, apart from CR, LF, Tab, ESC and DEL); the test drives the
/// event, not the byte.
#[test]
fn ctrl_n_never_quits_or_sends() {
    for draft in ["", "hello"] {
        let mut c = chat().dry_run(true);
        typed(&mut c, draft);
        let before = c.signals().len();
        assert!(press(&mut c, ctrl('n')), "draft {draft:?}: Ctrl+N closed the chat");
        assert!(text(&mut c, 80, 25).contains("new channel name"), "{}", text(&mut c, 80, 25));
        assert_eq!(c.signals().len(), before, "nothing was sent");
        assert!(press(&mut c, key(KeyCode::Esc)), "Esc cancels the name, not the chat");
        assert_eq!(c.input().text(), draft);
    }
}

/// The tab bar's focus on a channel tab, on `≡`, on `+` and on the operator
/// view: reverse video behind a ▸, and the lozenge says where it is.
#[test]
fn golden_the_tab_bar_focus_is_marked_on_every_kind_of_tab() {
    let mut g = goldens();
    let mut c = chat().dry_run(true);
    drawn(&mut c, &[key(KeyCode::F(2))], 80, 25);
    assert!(text(&mut c, 80, 25).contains("▸⋯all"), "F2 focuses the tab shown");
    drawn(&mut c, &[key(KeyCode::F(2)), alt('2'), key(KeyCode::F(2))], 80, 25);
    assert!(on_tab(text(&mut c, 80, 25).lines().next().unwrap(), "#deploy"), "F2 focuses the tab shown, #deploy");
    g.check("tab-bar-focused-80x25", &testkit::render_screen(&mut c, 80, 25));
    drawn(&mut c, &[key(KeyCode::Left)], 80, 25);
    assert!(text(&mut c, 80, 25).contains("▸≡"));
    g.check("tab-bar-focused-common-80x25", &testkit::render_screen(&mut c, 80, 25));
    drawn(&mut c, &[key(KeyCode::Right), key(KeyCode::Right)], 80, 25);
    assert!(text(&mut c, 80, 25).contains("▸+"), "+ ends the tabs left of the reserved ones");
    g.check("tab-bar-focused-plus-80x25", &testkit::render_screen(&mut c, 80, 25));
    drawn(&mut c, &[key(KeyCode::F(2))], 80, 25);
    assert!(!text(&mut c, 80, 25).contains('▸'), "F2 again: the box");
    g.finish();
}

#[test]
fn f2_moves_along_the_tab_bar_and_enter_opens_the_menu() {
    // The fallback where the terminal reports no Ctrl+digits.
    let mut c = chat();
    drawn(&mut c, &[key(KeyCode::F(2))], 80, 25);
    assert!(bar(&mut c).contains(" view ") && bar(&mut c).contains("Enter its menu"), "{}", bar(&mut c));
    drawn(&mut c, &[key(KeyCode::Left)], 80, 25);
    assert_eq!(c.foreground(), &Tab::Merged, "the walk shows nothing");
    press(&mut c, key(KeyCode::Enter));
    assert!(text(&mut c, 80, 25).contains("pick one: #open"));
    press(&mut c, key(KeyCode::Esc));
    // To the + slot: it is pointed at, never shown, and Enter asks a name.
    press(&mut c, key(KeyCode::Left));
    assert_eq!(c.foreground(), &Tab::Merged, "the + slot is not a tab");
    press(&mut c, key(KeyCode::Enter));
    assert!(text(&mut c, 80, 25).contains("new channel name"), "{}", text(&mut c, 80, 25));
    // Ctrl+T takes the focus to the bar and back, as F2 does.
    let mut c = chat();
    press(&mut c, ctrl('t'));
    assert!(text(&mut c, 80, 25).contains("▸⋯all"));
    press(&mut c, ctrl('t'));
    assert!(!text(&mut c, 80, 25).contains('▸'));
}

#[test]
fn a_right_click_opens_a_tabs_menu_without_showing_it() {
    let mut c = chat();
    press(&mut c, alt('2'));
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#open").expect("the tab is drawn");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Right), x, y));
    assert!(text(&mut c, 80, 25).contains("pick one: #open"));
    assert_eq!(c.foreground(), &Tab::Channel("deploy".into()), "a right click opens the menu without showing the tab");
}

/// What a terminal without the kitty keyboard protocol sends for Ctrl+1
/// through Ctrl+9, as crossterm reads it: `1`, NUL (Ctrl+Space), ESC,
/// FS..US (Ctrl+4..7), DEL (Backspace), `9`. None may quit or send.
fn legacy_ctrl_digits() -> Vec<KeyEvent> {
    let mut out = vec![key(KeyCode::Char('1')), KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL), key(KeyCode::Esc)];
    out.extend(['4', '5', '6', '7'].map(ctrl));
    out.extend([key(KeyCode::Backspace), key(KeyCode::Char('9'))]);
    out
}

#[test]
fn legacy_ctrl_digit_bytes_never_quit_or_send() {
    for draft in ["", "hello"] {
        let mut c = chat();
        typed(&mut c, draft);
        let before = c.signals().len();
        for k in legacy_ctrl_digits() {
            assert!(press(&mut c, k), "draft {draft:?}: {k:?} closed the chat");
        }
        assert_eq!(c.signals().len(), before, "nothing was sent");
        assert!(!c.status().starts_with("sent"), "{}", c.status());
    }
    // From an empty line the ESC byte (Ctrl+3) opens the quit question, and
    // the next Ctrl+digit byte answers no.
    let mut c = chat();
    for k in legacy_ctrl_digits().into_iter().skip(2) {
        assert!(press(&mut c, k), "{k:?} closed the chat");
    }
}

#[test]
fn the_f1_view_says_whether_ctrl_digits_arrive() {
    let mut c = chat();
    press(&mut c, key(KeyCode::F(1)));
    assert!(text(&mut c, 140, 40).contains("does not report Ctrl+digits"));
    let mut c = chat().enhanced(true);
    press(&mut c, key(KeyCode::F(1)));
    assert!(text(&mut c, 140, 40).contains("Ctrl+digits arrive"));
}

/// Open the `+` slot from the keyboard: the tab bar, then left past
/// `#open` to `+`, the last of the tabs left of the reserved ones.
fn plus_slot(c: &mut Chat) {
    to_tab(c, "+");
    drawn(c, &[key(KeyCode::Enter)], 80, 25);
}

#[test]
fn the_common_menu_leads_the_bar_and_the_operator_view_is_zero() {
    let mut g = goldens();
    let mut c = chat().enhanced(true).dry_run(true);
    let shown = text(&mut c, 80, 25);
    assert!(shown.starts_with(" ≡ ") && !shown.lines().next().unwrap().contains("#deploy"), "{shown}");
    press(&mut c, ctrl('2'));
    drawn(&mut c, &[ctrl('0')], 80, 25);
    assert_eq!(c.foreground(), &Tab::Merged, "Ctrl+0 is the operator view");
    // ≡ is the first slot: ← from the operator view walks the bar back to it,
    // past #open and +.
    drawn(&mut c, &[key(KeyCode::F(2)), key(KeyCode::Left), key(KeyCode::Left), key(KeyCode::Left)], 80, 25);
    assert!(text(&mut c, 80, 25).contains("▸≡"), "{}", text(&mut c, 80, 25));
    press(&mut c, key(KeyCode::Enter));
    let menu = text(&mut c, 80, 25);
    for item in ["pick one: attend-chat", "Theme ▸", "Keybinding set ▸", "Mouse off at start", "Settings ▸", "Quit"] {
        assert!(menu.contains(item), "{item}: {menu}");
    }
    g.check("common-menu-80x25", &testkit::render_screen(&mut c, 80, 25));
    // Settings ▸ is the item above Quit, the last.
    press(&mut c, key(KeyCode::End));
    press(&mut c, key(KeyCode::Up));
    press(&mut c, key(KeyCode::Enter));
    let shown = text(&mut c, 80, 25);
    assert!(shown.contains("attend.chat.mouse = ") && shown.contains("mods.attend.listening = "), "Settings ▸ lists the settings: {shown}");
    g.finish();
}

#[test]
fn the_common_menu_offers_themes_and_keybinding_sets() {
    let mut c = chat().enhanced(true).dry_run(true);
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "≡").expect("the slot is drawn");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    press(&mut c, key(KeyCode::Enter));
    let themes = text(&mut c, 80, 30);
    assert!(themes.contains("theme for this session") && themes.contains("terminal") && themes.contains("nord"), "{themes}");
    press(&mut c, key(KeyCode::Enter));
    assert!(c.status().starts_with("theme terminal for this session"), "{}", c.status());
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Enter));
    let sets = text(&mut c, 80, 30);
    assert!(sets.contains("ctrl: Ctrl+1-9, F2, Ctrl+T") && sets.contains("fallback only: F2, Ctrl+T, Tab"), "{sets}");
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.status(), "dry run: /config not run", "a set is written through /config");
}

// ── The left column (ADR-405) ───────────────────────────────────────

/// A claude that has gone quiet: no heartbeat, so set back in the column.
const GAMMA: &str = "/work/gamma";
const GAMMA_SID: &str = "cccccccc-0000-4000-8000-000000000003";

/// The chat with the left column shown, and a sender with no heartbeat.
fn chat_side() -> Chat {
    let mut c = chat().sidebar(true);
    c.push(sig(&format!("claude:{GAMMA_SID}"), GAMMA, 900, Channel::Open, "signing off"));
    c
}

/// An agent's own DMs (ADR-405, Review DMs), opened from its menu: the row
/// under the agent's in a colour of its own, the tab led by a mark in that
/// colour, every DM the agent sent or received in the feed, and no compose
/// box, the feed's border saying it is read only.
#[test]
fn golden_an_agents_own_dms_are_read_only() {
    let mut g = goldens();
    let mut c = chat_side();
    c.push(sig(&format!("claude:{ALPHA_SID}"), ALPHA, 200, Channel::Elsewhere(BETA_SID.into()), "the legend moved; can you check the tab bar?"));
    c.push(sig(&format!("claude:{BETA_SID}"), BETA, 100, Channel::Elsewhere(ALPHA_SID.into()), "checked: the bar holds"));
    c.push(sig(&format!("claude:{BETA_SID}"), BETA, 90, Channel::Elsewhere(GAMMA_SID.into()), "not alpha's"));
    let buf = testkit::render_screen(&mut c, 80, 25);
    let at = testkit::find(&buf, "alpha").expect("alpha's row");
    right(&mut c, at);
    let buf = testkit::render_screen(&mut c, 80, 25);
    let item = testkit::find(&buf, "Review DMs").unwrap_or_else(|| panic!("{}", testkit::text(&buf)));
    left(&mut c, item);
    let shown = text(&mut c, 80, 25);
    assert!(shown.contains("the legend moved") && shown.contains("checked: the bar holds") && !shown.contains("not alpha's"), "{shown}");
    assert!(shown.contains("read only") && !shown.contains("> "), "no compose box: {shown}");
    shoot(&mut g, "review-dms", &mut c);
    g.finish();
}

#[test]
fn golden_the_column_lists_every_agent_and_channel() {
    let mut g = goldens();
    let mut c = chat_side();
    let shown = text(&mut c, 80, 25);
    for row in ["Agents 2/4", "Channels 4", "#open", "#deploy", "#infra", "#archive"] {
        assert!(shown.contains(row), "{row}: {shown}");
    }
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    let gamma = rows.iter().find(|r| r.contains("gamma")).expect("the quiet agent is listed");
    assert!(gamma.contains('○'), "set back: {gamma}");
    // Under #deploy: beta participating, gamma (Lyra) invited; under
    // #archive, swept, alpha (Laszlo), still a member.
    let column: Vec<&str> = rows.iter().map(|r| r.split('│').next().unwrap_or("")).collect();
    let deploy = column.iter().position(|r| r.contains("#deploy")).expect("#deploy's row");
    assert!(column[deploy + 1].contains("Wells") && column[deploy + 1].contains('●'), "{column:#?}");
    assert!(column[deploy + 2].contains("Lyra") && column[deploy + 2].contains("◌ invited"), "{column:#?}");
    let archive = column.iter().position(|r| r.contains("#archive")).expect("#archive's row");
    assert!(column[archive + 1].contains("Laszlo"), "{column:#?}");
    assert!(!rows[rows.len() - 2].contains("@aaron"), "the legend row is the column's: {:?}", rows[rows.len() - 2]);
    for (w, h) in SIZES {
        g.check(&format!("sidebar-{w}x{h}"), &testkit::render_screen(&mut c, w, h));
    }
    g.finish();
}

#[test]
fn golden_the_sidebar_key_and_a_narrow_terminal_give_the_legend_row_back() {
    let mut g = goldens();
    let mut c = chat_side();
    press(&mut c, key(KeyCode::F(3)));
    assert!(!c.sidebar_shown());
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    assert!(rows[rows.len() - 2].contains("@"), "the legend row is back: {:?}", rows[rows.len() - 2]);
    g.check("sidebar-off-80x25", &testkit::render_screen(&mut c, 80, 25));
    press(&mut c, key(KeyCode::F(3)));
    assert!(c.sidebar_shown());
    let narrow = text(&mut c, 70, 25);
    assert!(!narrow.contains("Agents"), "too narrow for the column: {narrow}");
    g.check("sidebar-narrow-70x25", &testkit::render_screen(&mut c, 70, 25));
    g.finish();
}

#[test]
fn the_column_keeps_the_helper_row_for_commands() {
    let mut c = chat_side();
    typed(&mut c, "/he");
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    assert!(rows[rows.len() - 2].contains("/help"), "{:?}", rows[rows.len() - 2]);
}

/// Typing a command beside the column keeps the helper row's place, so
/// the compose box stays put as the command reaches an agent argument.
#[test]
fn the_compose_box_stays_put_while_a_command_is_typed() {
    let mut c = chat_side();
    let at = |c: &mut Chat| testkit::rows(&testkit::render_screen(c, 80, 25)).iter().position(|r| r.contains("> ")).expect("the prompt");
    let empty = at(&mut c);
    let mut rows = Vec::new();
    for ch in "/whois @L".chars() {
        typed(&mut c, &ch.to_string());
        rows.push(at(&mut c));
    }
    assert!(rows.iter().all(|r| *r == rows[0]), "the box moved while typing: {rows:?}");
    assert_eq!(rows[0] + 1, empty, "one row reserved for the command's help");
}

#[test]
fn a_click_on_an_agent_row_opens_its_menu_and_on_a_channel_row_the_channels() {
    let mut c = chat_side().enhanced(true);
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "gamma").expect("the agent row");
    // The first click shows the agent's DMs; the second, on the agent
    // shown, opens its menu.
    left(&mut c, (x, y));
    assert!(!text(&mut c, 80, 25).contains("pick one"), "the first click shows its DMs");
    left(&mut c, (x, y));
    let menu = text(&mut c, 80, 25);
    assert!(menu.contains("pick one: @Lyra") && menu.contains("Hide DMs") && menu.contains("Review DMs") && menu.contains("Address @Lyra") && menu.contains("Who is this"), "{menu}");
    assert!(!menu.contains("Remove from"), "a DM view shows no channel to remove from: {menu}");
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.input().text(), "@Lyra ", "the item after Hide DMs and Review DMs addresses it");
    // Who is this, for a quiet claude /whois cannot resolve.
    left(&mut c, (x, y));
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Enter));
    assert!(c.status().contains("session cccccccc") && c.status().contains("quiet"), "{}", c.status());
    let mut c = chat_side().enhanced(true);

    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#infra").expect("the channel row");
    left(&mut c, (x, y));
    assert_eq!(c.foreground(), &Tab::Channel("infra".into()));
    assert!(!text(&mut c, 80, 25).contains("pick one"), "the first click shows it");
    left(&mut c, (x, y));
    assert!(text(&mut c, 80, 25).contains("pick one: #infra"), "the second opens its menu");
    press(&mut c, key(KeyCode::Esc));

    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#archive").expect("the swept channel's row");
    left(&mut c, (x, y));
    assert_eq!(c.foreground(), &Tab::Channel("infra".into()), "a channel with no tab is not shown");
    assert!(text(&mut c, 80, 25).contains("pick one: #archive"), "its menu opens");
}

#[test]
fn a_partial_name_marks_its_rows_in_the_column() {
    let mut c = chat_side();
    typed(&mut c, "hi #de");
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#deploy").expect("the row");
    let cell = buf.cell((x, y)).expect("a cell");
    assert!(cell.modifier.contains(agent_tui::ratatui::style::Modifier::UNDERLINED), "Tab's target is marked");
}

/// In the round shape at full colour each row is a lozenge: a cap, the
/// name on the identity colour, joins, and an inactive agent on the
/// desaturated steps of its colour.
#[test]
fn golden_the_column_draws_lozenges_in_the_round_shape() {
    let mut g = goldens();
    let f = fixture();
    let dir = f.root.join("config/agent-ways/themes");
    let (painter, _) = agent_theme::Painter::named_in(Some("nord"), Some(&dir), ColorDepth::TrueColor);
    let mut c = Chat::new(None, Palette { painter }, Shape::ROUND).heartbeat(false).pinned(UNIX_EPOCH + Duration::from_secs(NOW), 0);
    for s in transcript() {
        c.push(s);
    }
    c.push(sig(&format!("claude:{GAMMA_SID}"), GAMMA, 900, Channel::Open, "signing off"));
    let buf = testkit::render_screen(&mut c, 80, 25);
    let rows = testkit::rows(&buf);
    let laszlo = rows.iter().position(|r| r.contains("Laszlo") && r.contains('\u{e0b6}')).expect("a capped lozenge");
    assert!(rows[laszlo].matches('\u{e0b4}').count() == 3, "three joins: {}", rows[laszlo]);
    let (x, y) = testkit::find(&buf, "Laszlo").expect("the row");
    let live_bg = buf.cell((x, y)).unwrap().bg;
    let (x, y) = testkit::find(&buf, "Lyra").expect("the quiet agent's row");
    let gone_bg = buf.cell((x, y)).unwrap().bg;
    let lyra = agent_identity::Identity::for_cwd(GAMMA, ColorDepth::TrueColor).palette.rgb;
    let faded = agent_theme::IdentitySteps::of(agent_theme::Rgb(lyra.0, lyra.1, lyra.2), false).name.bg;
    assert_eq!(gone_bg, agent_tui::ratatui::style::Color::Rgb(faded.0, faded.1, faded.2), "the desaturated step");
    assert_ne!(live_bg, gone_bg);
    g.check("sidebar-round-truecolor-80x25", &buf);
    g.finish();
}

/// The column without the mouse: F2, then Down into the column; Up and
/// Down move, Enter opens the row's menu, Esc goes back (ADR-405).
#[test]
fn golden_the_keyboard_walks_the_column() {
    let mut g = goldens();
    let mut c = chat_side().enhanced(true).dry_run(true);
    testkit::render_screen(&mut c, 80, 25);
    press(&mut c, key(KeyCode::F(2)));
    press(&mut c, key(KeyCode::Down));
    assert!(bar(&mut c).contains(" column "), "the focus is in the column: {}", bar(&mut c));
    press(&mut c, key(KeyCode::End));
    press(&mut c, key(KeyCode::Up));
    press(&mut c, key(KeyCode::Up));
    let shown = testkit::render_screen(&mut c, 80, 25);
    g.check("sidebar-keyboard-80x25", &shown);
    let rows = testkit::rows(&shown);
    let at = rows.iter().find(|r| r.starts_with('▸')).expect("the cursor is drawn");
    assert!(at.contains("#infra"), "End, then Up twice, past #archive's member: the channel above the last: {at}");
    press(&mut c, key(KeyCode::Enter));
    assert!(text(&mut c, 80, 25).contains("pick one: #infra"), "Enter opens the row's menu, as a click does");
    press(&mut c, key(KeyCode::Esc));
    assert!(cursor_row(&mut c, 80).is_some(), "the cursor stays on its row");
    press(&mut c, key(KeyCode::Esc));
    assert!(text(&mut c, 80, 25).contains("pick one: attend-chat"), "Esc again: the ≡ menu, the Esc cycle's next stop");
    press(&mut c, key(KeyCode::Esc));
    assert!(cursor_row(&mut c, 80).is_some(), "and back to the row");

    // Up past the top goes back to the tab bar.
    press(&mut c, key(KeyCode::F(2)));
    press(&mut c, key(KeyCode::Down));
    assert!(bar(&mut c).contains("↑ ↓ move"), "the bar says how the column is worked: {}", bar(&mut c));
    for _ in 0..10 {
        press(&mut c, key(KeyCode::Up));
        if text(&mut c, 80, 25).lines().next().is_some_and(|r| r.contains('▸')) {
            break;
        }
    }
    assert!(text(&mut c, 80, 25).lines().next().is_some_and(|r| r.contains('▸')), "Up past the top focuses the tab bar");
    assert_eq!(c.input().text(), "", "typing nothing");
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Home));
    press(&mut c, key(KeyCode::Enter));
    assert!(text(&mut c, 80, 25).contains("pick one: @Laszlo"), "Enter on an agent opens its menu");
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::Enter));
    assert!(c.input().text().starts_with("@Laszlo"), "the item after Show DMs and Review DMs addresses it: {:?}", c.input().text());
    g.finish();
}

/// The Esc cycle's `≡` menu, opened from the feed, and the feed's message
/// menu (ADR-407, the redesign): frames of states the redesign adds.
#[test]
fn golden_the_esc_cycle_and_the_message_menu() {
    let mut g = goldens();
    let mut c = chat_side().enhanced(true).dry_run(true);
    drawn(&mut c, &[KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT), key(KeyCode::Esc)], 80, 25);
    assert!(text(&mut c, 80, 25).contains("pick one: attend-chat"), "Shift+Tab to the feed, then Esc, the ≡ menu: {}", text(&mut c, 80, 25));
    g.check("esc-menu-80x25", &testkit::render_screen(&mut c, 80, 25));
    drawn(&mut c, &[key(KeyCode::Esc)], 80, 25);
    assert!(bar(&mut c).trim_start().starts_with("feed"), "back to the feed: {}", bar(&mut c));
    drawn(&mut c, &[key(KeyCode::Up), key(KeyCode::Enter)], 80, 25);
    let shown = text(&mut c, 80, 25);
    for item in ["pick one: message from @", "Reply", "Quote", "Address @", "Copy"] {
        assert!(shown.contains(item), "{item}: {shown}");
    }
    g.check("message-menu-80x25", &testkit::render_screen(&mut c, 80, 25));
    g.finish();
}

/// The column gives up the keyboard when it is hidden for width, when F2
/// takes the tab bar, and on a click outside it.
#[test]
fn the_column_lets_go_of_the_keyboard_when_it_goes_or_focus_moves() {
    let focused = || {
        let mut c = chat_side().enhanced(true).dry_run(true);
        testkit::render_screen(&mut c, 80, 25);
        press(&mut c, key(KeyCode::F(2)));
        press(&mut c, key(KeyCode::Down));
        assert!(cursor_row(&mut c, 80).is_some(), "the column has the keyboard");
        c
    };
    // Narrower than the column and the feed: hidden, and so unfocused.
    let mut c = focused();
    let narrow = text(&mut c, 70, 25);
    assert!(!narrow.contains("↑ ↓ move"), "no hint for a column not drawn: {narrow}");
    assert!(cursor_row(&mut c, 80).is_none(), "the cursor does not come back with the width");
    typed(&mut c, "x");
    assert_eq!(c.input().text(), "x", "keys go to the compose box");
    // F2 takes the tab bar from the column.
    let mut c = focused();
    press(&mut c, key(KeyCode::F(2)));
    assert!(text(&mut c, 80, 25).lines().next().is_some_and(|r| r.contains('▸')) && cursor_row(&mut c, 80).is_none());
    // A click in the feed.
    let mut c = focused();
    left(&mut c, (50, 5));
    assert!(cursor_row(&mut c, 80).is_none(), "a click outside the column");
    // Without the column drawn, Down from the tab bar goes to the feed.
    let mut c = chat_side().enhanced(true);
    testkit::render_screen(&mut c, 70, 25);
    press(&mut c, key(KeyCode::F(2)));
    press(&mut c, key(KeyCode::Down));
    assert!(testkit::rows(&testkit::render_screen(&mut c, 70, 25)).pop().unwrap().contains(" feed "));
}

/// The column row the focus is on, if it is on one.
fn cursor_row(c: &mut Chat, w: u16) -> Option<String> {
    testkit::rows(&testkit::render_screen(c, w, 25)).into_iter().skip(1).find(|r| r.starts_with('▸'))
}

/// The column with fifteen more agents than it has rows for.
fn chat_crowded() -> Chat {
    let mut c = chat_side();
    for n in 0..15 {
        c.push(sig(&format!("claude:dddddddd-0000-4000-8000-{n:012}"), &format!("/work/crowd-{n:02}"), 1000 + n, Channel::Open, "here"));
    }
    c
}

/// Every row of a long list is reachable by keyboard and by mouse: the
/// cursor scrolls the list to stay in view, and the wheel over a list
/// scrolls it.
#[test]
fn a_long_column_scrolls_with_the_cursor_and_the_wheel() {
    let mut c = chat_crowded().enhanced(true).dry_run(true);
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    let header = rows.iter().find(|r| r.contains("Agents")).expect("the header").clone();
    assert!(header.contains('↓') && !header.contains('↑'), "rows below, none above: {header}");
    let first_agent = rows.iter().position(|r| r.contains("Agents")).unwrap() + 1;
    let top_before = rows[first_agent].clone();
    // The keyboard: from the first channel, Up into the agents and on past
    // the rows shown; the cursor is always drawn.
    press(&mut c, key(KeyCode::F(2)));
    press(&mut c, key(KeyCode::End));
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::End));
    for _ in 0..19 {
        press(&mut c, key(KeyCode::Up));
        assert!(cursor_row(&mut c, 80).is_some(), "the cursor stays in view");
    }
    press(&mut c, key(KeyCode::Home));
    let at = cursor_row(&mut c, 80).expect("the cursor");
    assert!(at.contains("Laszlo"), "Home reaches the first agent: {at}");
    press(&mut c, key(KeyCode::End));
    let at = cursor_row(&mut c, 80).expect("the cursor");
    assert!(at.contains("Laszlo") && !at.contains("alpha"), "End, the last row: the last channel's member: {at}");
    press(&mut c, key(KeyCode::Up));
    assert!(cursor_row(&mut c, 80).expect("the cursor").contains("#archive"), "Up, the last channel");
    press(&mut c, key(KeyCode::Esc));
    // The wheel over the agents scrolls them, and the feed stays put.
    let mut c = chat_crowded().enhanced(true);
    testkit::render_screen(&mut c, 80, 25);
    let ev = |kind| agent_tui::ratatui::crossterm::event::MouseEvent { kind, column: 5, row: first_agent as u16 + 1, modifiers: KeyModifiers::NONE };
    for _ in 0..30 {
        c.mouse(ev(MouseEventKind::ScrollDown));
    }
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    assert_ne!(rows[first_agent], top_before, "the list moved");
    let header = rows.iter().find(|r| r.contains("Agents")).unwrap();
    assert!(header.contains('↑') && !header.contains('↓'), "at the last row: {header}");
    assert_eq!(c.scroll(), 0, "the feed did not scroll");
    for _ in 0..30 {
        c.mouse(ev(MouseEventKind::ScrollUp));
    }
    assert_eq!(testkit::rows(&testkit::render_screen(&mut c, 80, 25))[first_agent], top_before, "back to the top");
}

/// The footer says what the focused element takes: in the compose box, how
/// to leave it; in the column, how to move.
#[test]
fn the_footer_says_how_to_leave_the_box_and_how_to_work_the_column() {
    let footer = |c: &mut Chat, w: u16| testkit::rows(&testkit::render_screen(c, w, 25)).pop().expect("a bottom bar");
    let mut c = chat_side().enhanced(true);
    assert!(footer(&mut c, 80).contains("Enter send · Tab complete · S-Tab or ↑"), "{}", footer(&mut c, 80));
    press(&mut c, key(KeyCode::F(2)));
    press(&mut c, key(KeyCode::Down));
    let f = footer(&mut c, 80);
    assert!(!f.contains("leaves the box") && f.contains("Enter its menu"), "in the column: {f}");
}

/// The cursor stays on its row when a refresh moves the row, and the wheel
/// over a focused list moves the list away from the cursor without the
/// next frame snapping it back.
#[test]
fn the_columns_cursor_keeps_its_row_and_the_wheel_is_not_undone() {
    let mut c = chat_crowded().enhanced(true).dry_run(true);
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    let first_agent = rows.iter().position(|r| r.contains("Agents")).unwrap() + 1;
    press(&mut c, key(KeyCode::F(2)));
    press(&mut c, key(KeyCode::Down));
    press(&mut c, key(KeyCode::End));
    press(&mut c, key(KeyCode::Up));
    assert!(cursor_row(&mut c, 80).expect("the cursor").contains("#archive"));
    // A new agent above it moves every channel down a row.
    c.push(sig("claude:eeeeeeee-0000-4000-8000-000000000001", "/work/newcomer", 5, Channel::Open, "hello"));
    c.refresh();
    assert!(cursor_row(&mut c, 80).expect("the cursor").contains("#archive"), "still on #archive after the refresh");
    // The wheel over the agents, the cursor on the first of them.
    press(&mut c, key(KeyCode::Home));
    assert!(cursor_row(&mut c, 80).is_some());
    for _ in 0..4 {
        c.mouse(MouseEvent { kind: MouseEventKind::ScrollDown, column: 5, row: first_agent as u16 + 1, modifiers: KeyModifiers::NONE });
    }
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    assert!(rows.iter().find(|r| r.contains("Agents")).unwrap().contains('↑'), "the list moved and stayed moved");
    assert!(cursor_row(&mut c, 80).is_none(), "the cursor's row is scrolled out of view, not pulled back");
    press(&mut c, key(KeyCode::Down));
    assert!(cursor_row(&mut c, 80).is_some(), "a key move brings the cursor back into view");
}

/// The first cell showing `text` left of the column's rule: a row of the
/// column, not a message's header.
fn in_column(buf: &agent_tui::ratatui::buffer::Buffer, text: &str) -> (u16, u16) {
    let rows = testkit::rows(buf);
    for (y, r) in rows.iter().enumerate() {
        let rule = r.find('│').unwrap_or(0);
        if let Some(x) = r.find(text).filter(|x| *x < rule) {
            return (r[..x].chars().count() as u16, y as u16);
        }
    }
    panic!("no {text:?} in the column: {rows:#?}");
}

/// An agent of the shown channel can be removed from its row, after a y.
#[test]
fn an_agent_row_removes_it_from_the_shown_channel() {
    let mut c = chat_side().enhanced(true).dry_run(true);
    press(&mut c, ctrl('2'));
    assert_eq!(c.foreground(), &Tab::Channel("deploy".into()));
    let buf = testkit::render_screen(&mut c, 80, 25);
    // A right click: the agent's menu, #deploy still shown.
    let (x, y) = in_column(&buf, "beta");
    right(&mut c, (x, y));
    let menu = text(&mut c, 80, 25);
    assert!(menu.contains("Remove from #deploy"), "{menu}");
    press(&mut c, key(KeyCode::End));
    press(&mut c, key(KeyCode::Enter));
    let shown = bar(&mut c);
    assert!(shown.contains("remove @") && shown.contains("from #deploy?") && shown.contains(" y remove ") && shown.contains(" n keep "), "{shown}");
    press(&mut c, key(KeyCode::Char('y')));
    assert_eq!(c.status(), "dry run: /kick not run");
}

/// The compose box's flag marks a swept channel, as it marks a quiet
/// agent: Enter would be refused.
#[test]
fn the_destination_flag_marks_a_swept_channel() {
    let mut c = chat_side();
    typed(&mut c, "#archive hi");
    assert!(text(&mut c, 80, 25).contains(" #archive (swept) "), "{}", text(&mut c, 80, 25));
}

/// A menu closed with Esc says nothing; a question a later pick asks is
/// shown with its answers, so the `y` that answers it is never blind.
/// By keys: #deploy's menu, Esc, its menu again, Delete channel.
#[test]
fn a_question_after_a_menu_closed_unchanged_is_shown_by_keys() {
    let mut c = chat().enhanced(true).dry_run(true);
    drawn(&mut c, &[ctrl('2'), ctrl('2'), key(KeyCode::Esc)], 80, 25);
    assert!(!bar(&mut c).contains("unchanged"), "closing says nothing: {}", bar(&mut c));
    // Ctrl+2 on the channel shown opens its menu; Join is item 7, Delete 8.
    let mut keys = vec![ctrl('2')];
    keys.extend(std::iter::repeat_n(key(KeyCode::Down), 7));
    keys.push(key(KeyCode::Enter));
    drawn(&mut c, &keys, 80, 25);
    let shown = bar(&mut c);
    assert!(shown.contains("delete #deploy and its history for everyone?") && shown.contains(" y delete "), "{shown}");
}

/// The same by the mouse: a menu closed unchanged, then Remove from an
/// agent's row.
#[test]
fn a_question_after_a_menu_closed_unchanged_is_shown_by_the_mouse() {
    let mut c = chat_side().enhanced(true).dry_run(true);
    drawn(&mut c, &[ctrl('2'), ctrl('2'), key(KeyCode::Esc)], 80, 25);
    assert!(!bar(&mut c).contains("unchanged"), "closing says nothing: {}", bar(&mut c));
    let buf = testkit::render_screen(&mut c, 80, 25);
    let row = in_column(&buf, "beta");
    right(&mut c, row);
    let buf = testkit::render_screen(&mut c, 80, 25);
    let item = testkit::find(&buf, "Remove from #deploy").expect("the menu's item");
    left(&mut c, item);
    let shown = bar(&mut c);
    assert!(shown.contains("from #deploy?") && shown.contains(" y remove "), "{shown}");
}

/// A paste with newlines is one draft in the compose box: nothing sent,
/// the lines kept, the cursor after them.
#[test]
fn a_multi_line_paste_is_one_draft_and_sends_nothing() {
    let mut c = chat_side();
    typed(&mut c, "see: ");
    let before = c.signals().len();
    assert!(testkit::play(&mut c, &[agent_tui::ratatui::crossterm::event::Event::Paste("a\nb\r\nc".into())], Some((80, 25))));
    assert_eq!(c.input().text(), "see: a\nb\nc", "one draft, the lines kept");
    assert_eq!(c.input().cursor(), "see: a\nb\nc".chars().count());
    assert_eq!((c.signals().len(), c.status()), (before, ""), "nothing sent");
    let rows = testkit::rows(&testkit::render_screen(&mut c, 80, 25));
    assert!(rows.iter().any(|r| r.contains("> see: a")) && rows.iter().any(|r| r.contains("  c")), "the box grows to the lines");
}

/// The mouse alone shows and hides the column, from the common menu.
#[test]
fn the_common_menu_hides_and_shows_the_column() {
    let mut c = chat_side().enhanced(true);
    let open_common = |c: &mut Chat| {
        let buf = testkit::render_screen(c, 80, 25);
        let at = testkit::find(&buf, "≡").expect("the common slot");
        left(c, at);
        text(c, 80, 25)
    };
    let menu = open_common(&mut c);
    assert!(menu.contains("Hide column") && !menu.contains("Show column"), "{menu}");
    let buf = testkit::render_screen(&mut c, 80, 25);
    let at = testkit::find(&buf, "Hide column").expect("the item");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), at.0, at.1));
    assert!(!c.sidebar_shown(), "hidden");
    let menu = open_common(&mut c);
    assert!(menu.contains("Show column"), "{menu}");
    press(&mut c, key(KeyCode::Esc));
}

/// Join and Leave from the menu, with no slash command.
#[test]
fn a_channel_menu_joins_a_channel_the_human_is_not_in() {
    let mut c = chat_side().enhanced(true).dry_run(true);
    let buf = testkit::render_screen(&mut c, 80, 25);
    let (x, y) = testkit::find(&buf, "#deploy").expect("the row");
    left(&mut c, (x, y));
    left(&mut c, (x, y));
    let shown = text(&mut c, 80, 25);
    assert!(shown.contains("Join") && !shown.contains("Leave"), "{shown}");
    press(&mut c, key(KeyCode::End));
    press(&mut c, key(KeyCode::Up));
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.status(), "dry run: /join not run");
}

#[test]
fn a_gradient_theme_grounds_every_cell_of_the_chat() {
    for side in [false, true] {
        let mut c = chat_at(ColorDepth::TrueColor, Some("miami-nights")).sidebar(side);
        for (w, h) in [(80, 25), (120, 35)] {
            assert_eq!(testkit::ungrounded(&testkit::render_screen(&mut c, w, h)), None, "sidebar {side}, {w}x{h}: a cell off the theme's ground");
        }
    }
}

/// Whether a message on the fixture's `#open` reads `body`.
fn on_open(body: &str) -> bool {
    std::fs::read_dir(attend_chat::signal::broadcast_dir()).into_iter().flatten().flatten().any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains(body)))
}

/// A chat whose Enter holds a message five seconds before it is sent
/// (`attend.chat.send_delay`), on the frames' pinned clock.
fn chat_waits() -> Chat {
    chat_side().send_delay(Duration::from_secs(5))
}

/// Time passing on the pinned clock, and the tick that sends what is due.
fn wait(c: &mut Chat, secs: u64) {
    c.advance(Duration::from_secs(secs));
    Screen::tick(c);
}

/// Enter on a message holds it in the feed with its countdown; another
/// Enter to the same place joins it on a new line and starts the countdown
/// again; when the countdown ends it is sent as one message, through
/// Enter's own path (ADR-409, note of 2026-11-01).
#[test]
fn golden_a_message_waits_in_the_feed_and_a_burst_goes_as_one() {
    let mut g = goldens();
    let mut c = chat_waits();
    drawn(&mut c, &chars("first thought, waiting"), 80, 25);
    drawn(&mut c, &[key(KeyCode::Enter)], 80, 25);
    assert_eq!(c.pending(), ["first thought, waiting"]);
    assert!(c.input().is_empty(), "the box is free for the next line");
    assert!(!on_open("first thought, waiting"), "nothing is sent yet");
    let shown = text(&mut c, 80, 25);
    assert!(shown.contains("sending in 5s") && shown.contains("→ #open"), "{shown}");
    assert!(bar(&mut c).contains("Esc recall"), "the footer names the recall: {}", bar(&mut c));
    g.check("pending-80x25", &testkit::render_screen(&mut c, 80, 25));
    wait(&mut c, 2);
    assert!(text(&mut c, 80, 25).contains("sending in 3s"), "the countdown redraws as it ticks");
    drawn(&mut c, &chars("and a second line"), 80, 25);
    drawn(&mut c, &[key(KeyCode::Enter)], 80, 25);
    assert_eq!(c.pending(), ["first thought, waiting\nand a second line"], "joined, a line apart");
    assert!(text(&mut c, 80, 25).contains("sending in 5s"), "the countdown starts again");
    g.check("pending-joined-80x25", &testkit::render_screen(&mut c, 80, 25));
    wait(&mut c, 3);
    assert!(!on_open("and a second line"), "the first countdown's end is not the second's");
    wait(&mut c, 2);
    assert!(c.pending().is_empty());
    assert!(c.status().starts_with("sent:"), "{}", c.status());
    assert!(on_open("first thought, waiting\nand a second line"), "the burst went out as one message");
    assert!(!text(&mut c, 80, 25).contains("sending in"), "and left the feed's waiting entries");
    g.finish();
}

/// Send now (Ctrl+X Ctrl+S) sends the draft at once after the message
/// waiting for its destination, joined, as Claude Code's `chat:sendNow`
/// sends the queued messages and the draft.
#[test]
fn send_now_sends_what_waits_and_the_draft_together() {
    let mut c = chat_waits();
    typed(&mut c, "queued first");
    press(&mut c, key(KeyCode::Enter));
    typed(&mut c, "then the draft");
    press(&mut c, ctrl('x'));
    press(&mut c, ctrl('s'));
    assert!(c.pending().is_empty() && c.input().is_empty(), "{:?} {:?}", c.pending(), c.input().text());
    assert!(on_open("queued first\nthen the draft"), "one message, at once");
}

/// A message to another place waits on its own, and a slash command runs
/// at once.
#[test]
fn another_destination_waits_apart_and_a_command_runs_at_once() {
    let mut c = chat_waits().dry_run(true);
    for line in ["to everyone", "#deploy to deploy", "@Laszlo to laszlo"] {
        typed(&mut c, line);
        press(&mut c, key(KeyCode::Enter));
    }
    assert_eq!(c.pending(), ["to everyone", "#deploy to deploy", "@Laszlo to laszlo"]);
    typed(&mut c, "/channels");
    press(&mut c, key(KeyCode::Enter));
    assert_eq!(c.status(), "dry run: /channels not run", "a command is not held");
    assert_eq!(c.pending().len(), 3);
}

/// Esc in the box recalls the newest message waiting, joined text and all,
/// before the draft typed since; it is never sent. A click on a waiting
/// message recalls that one. With nothing waiting Esc only clears.
#[test]
fn golden_esc_or_a_click_recalls_a_waiting_message_into_the_box() {
    let mut g = goldens();
    let mut c = chat_waits();
    for line in ["held back", "and joined"] {
        typed(&mut c, line);
        press(&mut c, key(KeyCode::Enter));
    }
    typed(&mut c, "typed since");
    press(&mut c, key(KeyCode::Esc));
    assert_eq!(c.input().text(), "held back\nand joined\ntyped since", "recalled first, then the draft");
    assert!(c.pending().is_empty());
    assert!(c.status().starts_with("recalled: not sent to #open"), "{}", c.status());
    assert!(!text(&mut c, 80, 25).contains("sending in"));
    g.check("recalled-80x25", &testkit::render_screen(&mut c, 80, 25));
    wait(&mut c, 30);
    assert!(!on_open("held back"), "a recalled message is never sent");
    press(&mut c, key(KeyCode::Esc));
    assert_eq!(c.input().text(), "held back\nand joined\ntyped since", "with nothing waiting Esc keeps the draft");
    assert!(bar(&mut c).trim_start().starts_with("chat"), "and the focus: {}", bar(&mut c));

    // ↑ in an empty box recalls as Esc does, as Up in Claude Code's input
    // pulls back the messages it queued; in a draft it stays the caret's.
    let mut c = chat_waits().dry_run(true);
    typed(&mut c, "up brings it back");
    press(&mut c, key(KeyCode::Enter));
    press(&mut c, key(KeyCode::Up));
    assert_eq!((c.input().text(), c.pending().len()), ("up brings it back", 0), "↑ in the empty box recalls");
    press(&mut c, key(KeyCode::Enter));
    typed(&mut c, "a draft");
    press(&mut c, key(KeyCode::Up));
    assert_eq!((c.input().text(), c.pending().len()), ("a draft", 1), "↑ over a draft leaves what waits");

    // A click on the older of two waiting messages recalls that one.
    let mut c = chat_waits().dry_run(true);
    for line in ["older one", "#deploy newer one"] {
        typed(&mut c, line);
        press(&mut c, key(KeyCode::Enter));
    }
    let buf = testkit::render_screen(&mut c, 120, 40);
    let (x, y) = testkit::find(&buf, "older one").expect("the waiting message");
    c.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    assert_eq!(c.input().text(), "older one");
    assert_eq!(c.pending(), ["#deploy newer one"]);
    g.finish();
}

/// Quitting with a message waiting asks first: send it now, or discard it.
/// Never dropped unasked.
#[test]
fn golden_quitting_with_a_message_waiting_asks_to_send_or_discard() {
    let mut g = goldens();
    let mut c = chat_waits();
    typed(&mut c, "say this before I go");
    press(&mut c, key(KeyCode::Enter));
    assert!(drawn(&mut c, &[ctrl('c')], 80, 25), "a waiting message keeps the chat open");
    assert!(c.app().guarding());
    let shown = text(&mut c, 80, 25);
    assert!(shown.contains("a message waiting to send") && shown.contains("Send and quit (s)") && shown.contains("Quit and discard all (D)"), "{shown}");
    g.check("guard-pending-80x25", &testkit::render_screen(&mut c, 80, 25));
    wait(&mut c, 10);
    assert!(c.app().guarding() && !on_open("say this before I go"), "nothing is sent from under the question");
    assert!(drawn(&mut c, &[key(KeyCode::Esc)], 80, 25));
    assert_eq!(c.pending(), ["say this before I go"], "Back keeps it waiting");
    assert!(drawn(&mut c, &[ctrl('c')], 80, 25));
    assert!(!drawn(&mut c, &[key(KeyCode::Char('s'))], 80, 25), "s sends and quits");
    assert!(on_open("say this before I go"), "sent as the chat closed");

    // D discards it and quits; nothing is sent.
    let mut c = chat_waits();
    typed(&mut c, "never mind this one");
    press(&mut c, key(KeyCode::Enter));
    assert!(drawn(&mut c, &[ctrl('c')], 80, 25));
    assert!(!drawn(&mut c, &[key(KeyCode::Char('D'))], 80, 25));
    assert!(!on_open("never mind this one"));
    g.finish();
}

/// Alt+digit picks a channel in every terminal; Ctrl+digit only where the
/// kitty keyboard protocol reports it, since without it Ctrl+3 is Esc,
/// which recalls a message waiting.
#[test]
fn alt_digit_jumps_everywhere_and_ctrl_digit_only_with_the_kitty_protocol() {
    for enhanced in [false, true] {
        let mut c = chat().enhanced(enhanced);
        drawn(&mut c, &[alt('2')], 80, 25);
        assert_eq!(c.foreground(), &Tab::Channel("deploy".into()), "Alt+2, enhanced {enhanced}");
        // 0 is a key once the bar is drawn with the reserved tab it reaches.
        drawn(&mut c, &[alt('0')], 80, 25);
        assert_eq!(c.foreground(), &Tab::Merged, "Alt+0, the operator view, enhanced {enhanced}");
        drawn(&mut c, &[ctrl('2')], 80, 25);
        let want = if enhanced { Tab::Channel("deploy".into()) } else { Tab::Merged };
        assert_eq!(c.foreground(), &want, "Ctrl+2, enhanced {enhanced}");
    }
    // Without the protocol Ctrl+3 is the Esc byte: it recalls, it shows no tab.
    let mut c = chat_waits();
    typed(&mut c, "held");
    press(&mut c, key(KeyCode::Enter));
    press(&mut c, key(KeyCode::Esc));
    assert_eq!((c.foreground(), c.input().text()), (&Tab::Merged, "held"));
}
