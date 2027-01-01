// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A recorded session always has Ways events. Native replay detail is an
//! optional adapter. Its absence must never trigger a different harness's
//! transcript lookup, even in a project shared between agents.

use super::sessions::SessionInfo;
use crate::session;
use claude_sessions::ClaudeDir;
use harness_api::{Facility, HarnessKind, Support};
use std::path::PathBuf;
use ways_core::introspection::PromptTurn;

/// Which native reader, if any, serves this session. New adapters must
/// explicitly choose between their own detail reader and Ways events only.
#[derive(Default)]
enum Detail {
    Claude(ClaudeDir),
    #[default]
    Events,
}

#[derive(Default)]
pub(super) struct Source {
    detail: Detail,
    /// The session's harness, where its events name one ways knows.
    harness: Option<HarnessKind>,
    pub agent: Option<String>,
    pub transcript: Option<PathBuf>,
    pub activity: Option<PathBuf>,
}

impl Source {
    pub fn for_session(content: &str, id: &str) -> Self {
        super::sessions::recorded(content, id, None)
            .map(|s| Sources::installed().resolve(&s))
            // A session no event places in a project has no record to look
            // for, and its rows still say whose it is.
            .unwrap_or_else(|| Source { harness: harness_in(content, id), ..Source::default() })
    }

    /// The window the session ran in, in tokens: its harness's assumed one
    /// before a turn is on record, and `None` where it is unknown.
    pub fn window(&self) -> Option<u64> {
        self.transcript
            .as_deref()
            .map(harness_claude::usage::window_of_recorded)
            .or_else(|| crate::cmd::harness::assumed_window(self.harness?).known())
    }

    /// Whether the session's harness reports token positions. One that does
    /// is at 0 before a turn is on record; any other is unknown.
    pub fn reports_position(&self) -> bool {
        self.harness.is_some_and(|h| h.registered().support(Facility::TokenPosition) == Support::Supported)
    }

    pub fn prompts(&self, project: &str, id: &str) -> Vec<PromptTurn> {
        match &self.detail {
            Detail::Claude(dir) => harness_claude::transcript::prompt_turns(dir, project, id),
            Detail::Events => Vec::new(),
        }
    }

    pub fn agent_transcript(&self, project: &str, id: &str, agent: &str) -> Option<PathBuf> {
        match &self.detail {
            Detail::Claude(dir) => session::transcript_in(dir, None, project, id, agent),
            Detail::Events => None,
        }
    }
}

/// The harness the rows of session `id` name; a row from before the field is
/// the default harness's. `None` for a name ways does not know.
fn harness_in(content: &str, id: &str) -> Option<HarnessKind> {
    let rows = content.lines().filter(|l| l.contains(id)).filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok());
    match rows.filter(|r| r["session"] == id).find_map(|r| r["harness"].as_str().map(str::to_string)) {
        Some(name) => name.parse().ok(),
        None => Some(ways_core::config::DEFAULT_HARNESS),
    }
}

pub(super) struct Sources {
    homes: Vec<ClaudeDir>,
    runtime: PathBuf,
}

impl Sources {
    pub fn new(homes: Vec<ClaudeDir>) -> Self {
        Self { homes, runtime: session::sessions_root().into() }
    }

    pub fn installed() -> Self {
        let mut homes = vec![ClaudeDir::at(harness_claude::current_config_dir())];
        for target in ways_core::config::Config::listed_targets().unwrap_or_default() {
            let home = ClaudeDir::at(target.dir());
            if target.is_claude_code() && !homes.contains(&home) {
                homes.push(home);
            }
        }
        Self::new(homes)
    }

    fn resolve(&self, s: &SessionInfo) -> Source {
        let agent = Some(s.agent().to_string());
        let harness = s.harness.parse().ok();
        let native = match harness {
            Some(HarnessKind::ClaudeCode) if session::is_plain_session_id(&s.id) =>
                self.homes.iter().find_map(|home| {
                    home.find_transcript(Some(&s.project), &s.id).map(|p| (home, p))
                }),
            Some(HarnessKind::ClaudeCode | HarnessKind::Codex) | None => None,
        };
        if let Some((home, path)) = native {
            return Source { harness, agent, detail: Detail::Claude(home.clone()), activity: Some(path.clone()), transcript: Some(path) };
        }
        // The main agent's epoch is written on prompt and tool scans.
        // Its mtime is an activity signal. Its value is never a turn count.
        let activity = session::is_plain_session_id(&s.member_id)
            .then(|| self.runtime.join(&s.member_id).join("epoch"))
            .filter(|p| p.is_file());
        Source { harness, agent, activity, ..Source::default() }
    }

    pub fn attach(&self, s: &mut SessionInfo) {
        let source = self.resolve(s);
        s.transcript = source.transcript.is_some();
        s.activity_path = source.activity;
    }
}
