// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A recorded session always has Ways events. Native replay detail is an
//! optional adapter. Its absence must never trigger a different harness's
//! transcript lookup, even in a project shared between agents.

use super::sessions::SessionInfo;
use crate::session;
use claude_sessions::ClaudeDir;
use harness_api::HarnessKind;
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
    pub agent: Option<String>,
    pub transcript: Option<PathBuf>,
    pub activity: Option<PathBuf>,
}

impl Source {
    pub fn for_session(content: &str, id: &str) -> Self {
        super::sessions::recorded(content, id, None)
            .map(|s| Sources::installed().resolve(&s))
            .unwrap_or_default()
    }

    pub fn window(&self) -> u64 {
        self.transcript.as_deref().map(harness_claude::usage::window_of_recorded)
            .unwrap_or(harness_claude::context_window::DEFAULT_WINDOW)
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
        let native = match s.harness.parse() {
            Ok(HarnessKind::ClaudeCode) if session::is_plain_session_id(&s.id) =>
                self.homes.iter().find_map(|home| {
                    home.find_transcript(Some(&s.project), &s.id).map(|p| (home, p))
                }),
            Ok(HarnessKind::ClaudeCode | HarnessKind::Codex) | Err(_) => None,
        };
        if let Some((home, path)) = native {
            return Source { agent, detail: Detail::Claude(home.clone()), activity: Some(path.clone()), transcript: Some(path) };
        }
        // The main agent's epoch is written on prompt and tool scans.
        // Its mtime is an activity signal. Its value is never a turn count.
        let activity = session::is_plain_session_id(&s.member_id)
            .then(|| self.runtime.join(&s.member_id).join("epoch"))
            .filter(|p| p.is_file());
        Source { agent, activity, ..Source::default() }
    }

    pub fn attach(&self, s: &mut SessionInfo) {
        let source = self.resolve(s);
        s.transcript = source.transcript.is_some();
        s.activity_path = source.activity;
    }
}
