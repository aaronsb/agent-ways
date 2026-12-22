// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The app shell over a tree of settings (ADR-504 §3): one tab per root and
//! a theme tab after them, then browse, filter, edit, run actions, and review
//! and apply as a read-only mode of the browser. Key handling and state live
//! here; drawing is in `render`, `review` and `themeview`. An [`Adapter`]
//! does the writes and commands an apply asks for.

mod apply;
mod card;
mod dialog;
mod entry;
pub mod flow;
mod items;
mod keys;
mod menus;
mod modals;
pub mod pane;
mod paneshell;
mod panetabs;
pub use panetabs::{Jump, TabKeys};
mod pick;
mod questions;
mod render;
mod response;
mod review;
pub mod theme;
pub mod themestate;
mod sync;
pub use sync::Reloaded;
pub mod term;
mod themetab;
mod themeview;
mod themecc;

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::time::Duration;

use ratatui::crossterm::event::{
    self, DisableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Position, Rect};
use ratatui::widgets::ListState;
use ratatui::DefaultTerminal;

use crate::adapter::{Adapter, Unwired};
use crate::tree::{self, Arg, Kind, Node, Queue, Queued, Row, SecretBuf, Setting};
use apply::{Failure, Outcome, Run};
use flow::{Flow, FlowEvent};
pub use themestate::Themes;
use items::NameFor;

pub(crate) enum Mode {
    Browse,
    Edit(String),
    Filter,
    /// The keys and the tab's help text, scrolled this many lines.
    Help { scroll: usize },
    /// Choosing among the actions of the node at `path`.
    Menu { path: Vec<usize>, sel: usize },
    /// Choosing a choice's value from its options.
    Pick(pick::Pick),
    /// What a reading action's command printed, scrolled (#778).
    Response(Box<response::Shown>),
    /// A visible argument, such as a path, for action `action` of the node.
    Arg { path: Vec<usize>, action: usize, buf: String },
    /// A masked argument for action `action` of the node.
    Secret { path: Vec<usize>, action: usize, buf: SecretBuf },
    /// y/n before the action is queued.
    Confirm { queued: Queued },
    /// The browser's layout over one tab's pending items, read-only. `run` is
    /// the simulated apply in flight, a step per tick; `discard` asks y/n
    /// before the tab's items are dropped.
    Review { tab: usize, run: Option<Run>, discard: bool },
    /// y/n before one tab's pending items are dropped.
    DiscardTab { tab: usize },
    /// Quit was asked over unsaved work: the modal's buttons go back,
    /// review, or quit and discard it all, and nothing else answers.
    Guard,
    /// A guided flow; finishing it queues its commands on the tab that launched it.
    Flow(Box<Flow>),
    /// The theme tab's action menu.
    ThemeMenu { sel: usize },
    /// A name typed: for a copy or a rename of the tab's named items, or
    /// for a new theme or an edited copy.
    Name { op: NameFor, buf: String },
    /// y/n before one of the tab's named items is deleted; `noun` is what
    /// the tab's items are called.
    ItemDelete { name: String, noun: &'static str },
    /// Esc in the editor with unsaved edits: save, discard, or back.
    ThemeUnsaved,
    /// A pane's question waiting for `y` or `n` ([`pane::Open::Ask`]).
    Ask(paneshell::Asked),
    /// A pane's entry dialog ([`pane::Open::Entry`]).
    Entry(Box<entry::Entry>),
}

/// The click targets of review's bar and the editor's Save, and what a
/// dialog's buttons answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Btn {
    Apply,
    Discard,
    Back,
    /// The exit guard's jump to the first tab with pending items.
    Review,
    /// The exit guard's quit-and-discard.
    Quit,
    /// The exit guard's quit keeping what the pane can keep
    /// ([`crate::Pane::quit_keeping`]).
    KeepQuit,
    /// A flow's buttons: on to the next step, finish on the last, or drop it.
    Next,
    Finish,
    Cancel,
    /// The theme editor's save, and "close the editor"'s save and discard.
    Save,
    Drop,
    /// A bar question's two answers.
    Yes,
    No,
}


/// What a reload keeps of each node, by dotted key: whether it was open,
/// and a pending value as (loaded, value).
type Kept = HashMap<String, (bool, Option<(String, String)>)>;

/// How long a step stays in each state while an apply runs.
const TICK: Duration = Duration::from_millis(150);

/// How often an idle screen looks for a settings file changed on disk.
const WATCH: Duration = Duration::from_millis(1000);

/// What a key that would edit says in review.
const READ_ONLY: &str = "read-only in review; Esc to edit";

/// Where the last frame drew what a click can hit.
#[derive(Default)]
struct Hits {
    /// Each tab's lozenge and its root.
    tabs: Vec<(Rect, usize)>,
    /// The tree list inside its border; row `i` is at `y + i - offset`.
    list: Rect,
    /// The open dialog and its buttons, with the kind of mode that drew it
    /// ([`App::drawn_dialog`]).
    dialog: Option<(std::mem::Discriminant<Mode>, dialog::Drawn)>,
    /// Review's bar targets and the theme editor's Save.
    buttons: Vec<(Rect, Btn)>,
    /// The call to action on the bottom bar.
    cta: Rect,
    /// Each tab badge's discard mark, and its tab.
    discard_tabs: Vec<(Rect, usize)>,
    /// The theme editor's sliders, each with its channel, and its hex field.
    sliders: Vec<(Rect, usize)>,
    hex: Rect,
    /// A pane's area between the bars.
    pane: Rect,
}

/// A reading action in flight: its label, its command line, and what it
/// answers with.
pub(crate) struct Reading {
    label: String,
    command: String,
    response: tree::Response,
}

/// What a session leaves behind: the edited tree and the queued actions.
pub struct Session {
    pub roots: Vec<Node>,
    pub queue: Queue,
    /// The signal that ended the session, if one did. The terminal is
    /// restored by then; the caller exits with 128 plus it.
    pub signal: Option<i32>,
}

impl Session {
    /// What is left pending, for the terminal after the screen closes.
    pub fn summary(&self) -> String {
        summary(&self.roots, &self.queue)
    }
}

/// What remains pending: value changes by file, then the queued commands in
/// order. A secret shows only as `<stdin>`.
pub fn summary(roots: &[Node], queue: &Queue) -> String {
    let changes = tree::changes(roots);
    if changes.is_empty() && queue.is_empty() {
        return "nothing pending\n".into();
    }
    let mut out = String::new();
    if !changes.is_empty() {
        let mut by_file: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        for (key, store, from, to) in &changes {
            let (file, key) = match store {
                Some(s) => (s.file.display().to_string(), s.key.clone()),
                None => ("(no store)".into(), key.clone()),
            };
            by_file.entry(file).or_default().push(format!("    {key}: {from} → {to}"));
        }
        out += &format!("{} change(s) not applied:\n", changes.len());
        for (file, lines) in by_file {
            out += &format!("  {file}\n{}\n", lines.join("\n"));
        }
    }
    if !queue.is_empty() {
        out += &format!("{} command(s) not run:\n", queue.len());
        for (i, q) in queue.items().iter().enumerate() {
            out += &format!("  {}. {}\n", i + 1, q.command);
        }
    }
    out
}

/// The status bar's message before anything else is said: the keys that
/// find the rest. A row's actions take its place.
pub(crate) const HINT: &str = "? keys · Tab 1-9 tabs · / filters all tabs";

pub struct App {
    pub roots: Vec<Node>,
    pub(crate) queue: Queue,
    title: String,
    /// The tab shown: an index into `roots`.
    tab: usize,
    /// The cursor in the rows on screen: the tab's, or the filter's.
    cursor: usize,
    /// Each tab's cursor while another tab, or a filter, is shown.
    saved: Vec<usize>,
    pub(crate) mode: Mode,
    filter: String,
    pub(crate) msg: String,
    show_changes: bool,
    list: ListState,
    /// Each tab's cursor in review, among the rows it shows.
    rcursor: Vec<usize>,
    /// The review groups the operator closed, by path; the `queued` group is the tab's root path.
    closed: BTreeSet<Vec<usize>>,
    /// The step the last apply stopped at, marked until review is left or applied again.
    failure: Option<Failure>,
    /// Whether the terminal should report the mouse; `m` turns it off so the
    /// terminal's own text selection works.
    mouse: bool,
    shape: theme::Shape,
    /// Whose waypoints the screens draw: `theme` or `default`.
    waypoints: String,
    hits: Hits,
    /// Does the writes and commands an apply asks for, and supplies flows,
    /// help and the theme choice.
    interactive: Option<String>,
    adapter: Box<dyn Adapter>,
    /// The adapter's file stamp when the tree was last read.
    stamp: Option<u64>,
    /// The theme tab: themes on offer, the active one, the editor.
    pub themes: Themes,
    /// The theme tab's Claude Code section as the adapter last read it.
    claude_code: Option<crate::adapter::ClaudeCode>,
    /// The slider channel a mouse drag holds.
    drag: Option<usize>,
    /// A reading action running outside the queue: what ran, and its job.
    reading: Option<(Reading, Box<dyn crate::adapter::Job>)>,
    /// A response modal waiting for the screen to be back to browsing.
    held: Option<response::Shown>,
    /// A check ended while the tree could not be read again: the next
    /// watch reads it, keeping the check's outcome on the bottom bar.
    owed: bool,
    /// The content of a screen that is not a tree ([`pane::Pane`]): its
    /// tabs are the tab bar's, and there is no theme tab.
    pane: Option<Box<dyn pane::Pane>>,
    /// The tab bar has the focus (F2): the tab under its cursor.
    strip: Option<usize>,
    /// The tab a pane's menu is opening from, by a click on it or Enter on
    /// the focused tab bar: the menu docks under it, whatever it names.
    clicked_tab: Option<Rect>,
    /// The entry dialog open when quit was asked, with what was typed in
    /// it: the exit guard names it, and going back opens it again as it was.
    entry_held: Option<Box<entry::Entry>>,
    /// The pane's tab bar, as last drawn, has a reserved tab.
    has_reserved: bool,
    /// The overlays the pane was last told are open, bottom first
    /// ([`pane::Pane::overlay_opened`]).
    overlays_told: Vec<pane::Overlay>,
    /// The menu and its row a pick came from, for the menu the pick opens
    /// ([`pane::Anchor::Parent`]).
    menu_parent: Option<(Rect, Rect)>,
    /// The terminal reports Ctrl+digits as themselves (the kitty keyboard
    /// protocol is on).
    enhanced: bool,
    /// The session ends: a quit asked for by a click, which, unlike a key,
    /// has no return value to end it with ([`App::ended`]).
    ending: bool,
    /// Text the pane asked to copy ([`pane::Open::Copy`]): the last, and
    /// whether the terminal has yet to be sent it.
    copied: Option<(String, bool)>,
    /// How long a pane question's yes stays set back once it is ready
    /// ([`paneshell::ARM`] unless set).
    question_arm: std::time::Duration,
}

impl App {
    pub fn new(title: impl Into<String>, roots: Vec<Node>) -> Self {
        let roots_len = roots.len();
        App {
            saved: vec![0; roots_len + 1],
            roots,
            queue: Queue::default(),
            title: title.into(),
            tab: 0,
            cursor: 0,
            mode: Mode::Browse,
            filter: String::new(),
            msg: HINT.into(),
            show_changes: false,
            list: ListState::default(),
            rcursor: vec![0; roots_len],
            closed: BTreeSet::new(),
            failure: None,
            mouse: true,
            // Plain needs no Nerd Font; an application that wants caps asks.
            shape: theme::Shape::PLAIN,
            waypoints: "theme".into(),
            hits: Hits::default(),
            interactive: None,
            adapter: Box::new(Unwired),
            stamp: None,
            reading: None,
            held: None,
            owed: false,
            themes: Themes::new(None, agent_theme::ColorDepth::TrueColor, None),
            claude_code: None,
            drag: None,
            pane: None,
            strip: None,
            clicked_tab: None,
            entry_held: None,
            has_reserved: false,
            overlays_told: Vec::new(),
            menu_parent: None,
            enhanced: false,
            ending: false,
            copied: None,
            question_arm: paneshell::ARM,
        }
    }

    /// A shell over `pane` instead of a tree: the pane's tabs on the tab
    /// bar, its content between the bars, its keys on the footer.
    pub fn with_pane(title: impl Into<String>, pane: impl pane::Pane) -> Self {
        let mut app = App::new(title, Vec::new());
        app.mouse = pane.mouse_default();
        app.pane = Some(Box::new(pane));
        app.msg.clear();
        app
    }

    /// The pane, as the application's own type.
    pub fn pane_ref<P: pane::Pane>(&self) -> Option<&P> {
        let p: &dyn std::any::Any = self.pane.as_deref()?;
        p.downcast_ref()
    }

    /// The pane, as the application's own type, to change.
    pub fn pane_mut<P: pane::Pane>(&mut self) -> Option<&mut P> {
        let p: &mut dyn std::any::Any = self.pane.as_deref_mut()?;
        p.downcast_mut()
    }

    /// Whether the terminal reports the mouse.
    pub fn mouse_on(&self) -> bool {
        self.mouse
    }

    /// What applies the tree's changes and queued commands.
    pub fn adapter(mut self, a: impl Adapter + 'static) -> Self {
        self.stamp = a.stamp();
        self.claude_code = a.claude_code();
        self.adapter = Box::new(a);
        self
    }

    /// Open on tab `i`, the theme tab being the last.
    pub fn on_tab(mut self, i: usize) -> Self {
        if i < self.tabs() {
            self.tab = i;
        }
        self
    }

    /// The names of the tabs, the theme tab last.
    pub fn tab_names(&self) -> Vec<String> {
        self.roots.iter().map(|r| r.name.clone()).chain(["theme".to_string()]).collect()
    }

    /// The themes, their directory and the colour depth to draw at.
    pub fn themes(mut self, t: Themes) -> Self {
        self.themes = t;
        self
    }

    /// The settings tabs and the theme tab.
    fn tabs(&self) -> usize {
        self.roots.len() + 1
    }

    fn toggle_mouse(&mut self) {
        self.mouse = !self.mouse;
        self.msg = if self.mouse { "mouse on" } else { "mouse off: the terminal selects text" }.into();
    }

    pub fn shape(mut self, shape: theme::Shape) -> Self {
        self.shape = shape;
        self
    }

    /// Whose waypoints the screens draw, `theme` or `default`, as the theme
    /// tab shows and switches it.
    pub fn waypoints(mut self, setting: &str) -> Self {
        self.waypoints = setting.to_string();
        self
    }

    /// The guided flow that is open, if one is.
    pub fn flow(&self) -> Option<&Flow> {
        match &self.mode {
            Mode::Flow(f) => Some(f),
            _ => None,
        }
    }

    /// The queued commands, in run order.
    pub fn queued(&self) -> &[Queued] {
        self.queue.items()
    }

    /// The bottom bar's message.
    pub fn message(&self) -> &str {
        &self.msg
    }

    /// Whether the session has ended on something other than a key, such
    /// as a click that quit ([`pane::Open::Quit`]). The terminal loop ends
    /// on it after a click; [`App::key`] returns false on it.
    pub fn ended(&self) -> bool {
        self.ending
    }

    /// Whether the exit guard is asking.
    pub fn guarding(&self) -> bool {
        matches!(self.mode, Mode::Guard)
    }

    /// The tab shown, the theme tab being the last.
    pub fn tab(&self) -> usize {
        self.tab
    }

    /// What remains pending, as the terminal shows it when the screen closes.
    pub fn summary(&self) -> String {
        summary(&self.roots, &self.queue)
    }

    /// Whether an apply, or a reading action, is running.
    pub fn applying(&self) -> bool {
        matches!(self.mode, Mode::Review { run: Some(_), .. }) || self.reading.is_some()
    }

    /// Value changes plus queued actions, in every tab.
    pub fn pending(&self) -> usize {
        (0..self.roots.len()).map(|t| self.pending_in(t)).sum()
    }

    pub fn pending_in(&self, tab: usize) -> usize {
        tree::pending(&self.roots[tab], &self.queue)
    }

    /// One tick of the shell: a question whose expiry ran out closes, and a
    /// running apply goes on. A finished run is closed out on the tick
    /// after its last state, so the last glyph is seen.
    pub fn tick(&mut self) {
        self.expire_question();
        self.tick_reading();
        self.open_held();
        let Mode::Review { run: Some(run), .. } = &mut self.mode else { return };
        if run.finished() {
            return self.finish_run();
        }
        run.tick(&mut self.roots, &mut self.queue, self.adapter.as_mut());
        self.follow_run();
    }

    /// Put the cursor on the row of the step that is running, or that failed.
    fn follow_run(&mut self) {
        let Mode::Review { tab, run: Some(run), .. } = &self.mode else { return };
        let at = run.steps.iter().position(|s| matches!(s.state, apply::St::Running | apply::St::Failed));
        let rows = apply::visible(&run.rows, &self.closed);
        if let Some(i) = at.and_then(|at| rows.iter().position(|r| run.step_of(r) == Some(at))) {
            self.rcursor[*tab] = i;
        }
    }

    /// A run ended: success clears the tab and goes on; a stop keeps the
    /// failed step and what follows, marked, with the review on the tab.
    fn finish_run(&mut self) {
        let Mode::Review { run: Some(run), .. } = std::mem::replace(&mut self.mode, Mode::Browse) else { return };
        let tab = run.tab;
        let name = self.roots[tab].name.clone();
        let failed_command = matches!(run.outcome, Outcome::Stopped(i) if run.steps[i].is_command());
        self.failure = run.failure();
        // Values that were written resolve afresh, with their layer and
        // anything above them; a command that failed may have done part of
        // its work, so the tree is read again after it too.
        let reloaded = if run.applied > 0 || matches!(run.outcome, Outcome::Stopped(_)) { self.reload() } else { Reloaded::default() };
        match run.outcome {
            Outcome::Stopped(i) => {
                let wrote = run.written();
                let mut msg = String::new();
                if !wrote.is_empty() {
                    msg += &format!("wrote {}; ", wrote.join(", "));
                }
                msg += &format!("stopped at step {} of {}: {}; {} still pending in {name}", i + 1, run.steps.len(), run.error(i), self.pending_in(tab));
                if failed_command {
                    msg += ". The command may have done part of its work and the tree is read again: check the row, then apply again or x to unqueue it";
                }
                if !reloaded.is_clean() {
                    msg += &format!(" · {}", reloaded.message());
                }
                self.msg = msg;
                self.mode = Mode::Review { tab, run: None, discard: false };
                self.focus_failure(tab);
                // A command that failed on its own: what it printed, over review.
                let error: Result<(), String> = Err(run.error(i));
                if let Some((label, command, printed)) = run.printed {
                    if let Some(s) = response::Shown::of(&label, &command, tree::Response::Write, &error, printed) {
                        self.show_response(s);
                    }
                }
            }
            _ => {
                self.failure = None;
                self.msg = format!("applied {} in {name}", run.applied);
                if !reloaded.is_clean() {
                    self.msg += &format!(" · {}", reloaded.message());
                }
                self.advance(tab);
            }
        }
    }

    /// Stop a running apply where it is: the command in flight ends, its
    /// step is marked failed with `why`, and the run is closed out.
    pub fn stop_run(&mut self, why: &str) {
        if let Some((_, mut job)) = self.reading.take() {
            job.stop();
            let _ = job.poll();
        }
        if let Mode::Review { run: Some(run), .. } = &mut self.mode {
            run.stop(why);
            self.finish_run();
        }
    }

    /// Whether a masked entry is open: nothing typed now may be shown or
    /// come from anywhere but a keyboard.
    pub fn masked(&self) -> bool {
        matches!(self.mode, Mode::Secret { .. })
    }

    /// Put the cursor on the first row the failure marks.
    fn focus_failure(&mut self, tab: usize) {
        let rows = self.review_view(tab);
        if let Some(i) = self.failure.as_ref().and_then(|f| rows.iter().position(|r| f.marks(r))) {
            self.rcursor[tab] = i;
        }
    }

    /// The next tab after `tab` with anything pending, wrapping round.
    fn next_pending(&self, tab: usize) -> Option<usize> {
        let n = self.roots.len();
        (1..=n).map(|d| (tab + d) % n).find(|t| self.pending_in(*t) > 0)
    }

    /// `tab` has been applied or discarded: review moves to the next tab with
    /// pending items, or ends when there is none.
    fn advance(&mut self, tab: usize) {
        self.failure = None;
        self.mode = match self.next_pending(tab) {
            Some(next) => Mode::Review { tab: next, run: None, discard: false },
            None => Mode::Browse,
        };
    }

    /// Quit, or ask first when anything is pending in any tab or the theme
    /// editor holds unsaved edits.
    fn quit(&mut self) -> bool {
        self.entry_held = match &self.mode {
            Mode::Entry(e) if !e.input.is_empty() => Some(e.clone()),
            _ => None,
        };
        if self.pending() == 0 && !self.theme_dirty() && self.pane_unsaved().is_none() {
            return false;
        }
        self.mode = Mode::Guard;
        true
    }

    /// Enter review on `tab`, or on the next tab with pending items when it
    /// has none. Leaving and entering again starts every group open.
    fn open_review(&mut self, tab: usize) {
        let Some(at) = Some(tab).filter(|t| self.pending_in(*t) > 0).or_else(|| self.next_pending(tab)) else {
            self.msg = format!("nothing pending in {}", self.roots[tab].name);
            return;
        };
        self.closed.clear();
        self.failure = None;
        self.msg = READ_ONLY.into();
        self.mode = Mode::Review { tab: at, run: None, discard: false };
    }

    fn begin_apply(&mut self, tab: usize) {
        if self.reading.is_some() {
            self.msg = "a check is running".into();
            return;
        }
        // A file changed since it was read: read it again first, and when a
        // pending edit moved or went, stay in review so the change is seen
        // before anything is written. The adapter also refuses a write whose
        // read value no longer matches, under its lock.
        if self.adapter.stamp() != self.stamp {
            let r = self.reload();
            if !r.is_clean() {
                self.msg = format!("{}; a to apply what is pending now", r.message());
                self.mode = Mode::Review { tab, run: None, discard: false };
                return;
            }
        }
        let run = Run::plan(&self.roots, &self.queue, tab);
        if run.steps.is_empty() {
            self.msg = format!("nothing pending in {}", self.roots[tab].name);
            self.mode = Mode::Review { tab, run: None, discard: false };
        } else {
            self.failure = None;
            self.msg.clear();
            self.mode = Mode::Review { tab, run: Some(run), discard: false };
            self.follow_run();
        }
    }

    /// Revert one tab's values and unqueue its actions.
    fn discard_tab(&mut self, tab: usize) {
        self.msg = format!("discarded {} in {}", self.pending_in(tab), self.roots[tab].name);
        tree::revert_all(&mut self.roots[tab..=tab]);
        self.queue.remove_under(&self.roots[tab].name);
    }

    fn discard_all(&mut self) {
        tree::revert_all(&mut self.roots);
        self.queue.clear();
        self.themes.editor = None;
        if let Some(p) = &mut self.pane {
            p.discard();
        }
    }

    /// The tab's rows, or with a filter the matches of every tab.
    fn rows(&self) -> Vec<Row> {
        if self.filter.is_empty() {
            // The theme tab holds no tree: it is the tab past the roots.
            if self.tab >= self.roots.len() {
                return Vec::new();
            }
            tree::tab_rows(&self.roots, self.tab)
        } else {
            tree::rows(&self.roots, &self.filter)
        }
    }

    fn switch_tab(&mut self, to: usize) {
        if !self.filter.is_empty() {
            self.msg = "Esc clears the filter before switching tabs".into();
            return;
        }
        self.saved[self.tab] = self.cursor;
        self.tab = to;
        self.cursor = self.saved[to];
    }

    fn clear_filter(&mut self) {
        if !self.filter.is_empty() {
            self.filter.clear();
            self.cursor = self.saved[self.tab];
        }
    }

    /// Show the node at `path` in its own tab, opening what hides it.
    fn jump(&mut self, path: &[usize]) {
        self.filter.clear();
        for i in 1..path.len() {
            tree::get_mut(&mut self.roots, &path[..i]).open = true;
        }
        self.tab = path[0];
        self.cursor = self.rows().iter().position(|r| r.path == path).unwrap_or(0);
        self.saved[self.tab] = self.cursor;
        self.msg = tree::label(&self.roots, path);
    }

    /// A flow ended: queue what it finished with, on the tab that launched it,
    /// or drop it. Always true: a flow never ends the session.
    fn flow_event(&mut self, ev: FlowEvent) -> bool {
        match ev {
            FlowEvent::Stay => {}
            FlowEvent::Cancel => {
                self.mode = Mode::Browse;
                self.msg = "flow cancelled; nothing queued".into();
            }
            FlowEvent::Finish { key, outs } => {
                self.mode = Mode::Browse;
                self.msg = if outs.is_empty() { "flow finished; nothing to queue".into() } else { format!("queued {} from the flow", outs.len()) };
                for o in outs {
                    let mut queued = Queued::new(key.clone(), o.label, o.command, o.confirm);
                    queued.slot = o.slot;
                    self.queue.push(queued);
                }
            }
        }
        true
    }

    /// Open the flow an action names, launched from the node at `path`.
    fn start_flow(&mut self, path: &[usize], name: &str) {
        match self.adapter.flow(name) {
            Some(mut flow) => {
                flow.key = tree::key(&self.roots, path);
                self.mode = Mode::Flow(Box::new(flow));
            }
            None => self.msg = format!("no guided flow named {name}"),
        }
    }

}

#[cfg(test)]
mod card_tests;
#[cfg(test)]
mod theme_tests;
#[cfg(test)]
mod themecc_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod shell_tests;

#[cfg(all(test, target_os = "linux"))]
mod term_tests;
