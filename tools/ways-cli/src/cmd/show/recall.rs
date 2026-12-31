// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The line that ends the core posture after a compaction: the ways this
//! agent thread was shown, and how to read one whose text is gone.
//!
//! A way is shown once, so nothing brings its text back after a compaction
//! but the agent, which alone can tell what it lost and needs. The line asks
//! for no reply. A `ways_read` of a way it names is the answer, and no read
//! is an answer too.
//!
//! References:
//! - ADR-715 item 3: the line, its order, and its cap.
//! - ADR-715 item 5: a log row for each line sent.

use serde_json::json;

use super::pull;
use crate::session::{self, deferred, shown};

/// The most ways the line names.
const MOST: usize = 20;

/// The line for `ways`, latest first, of which `total` could be named.
fn line(ways: &[&str], total: usize) -> String {
    let more = match total - ways.len() {
        0 => String::new(),
        n => format!(", and {n} more"),
    };
    format!("Ways shown to you earlier, latest first: {}{more}. If the work at hand needs one that is no longer in context, read it with `ways_read`.", ways.join(", "))
}

/// The line for the agent this process serves, recorded and logged as sent.
/// It names as many ways as `fits` has room for, at most [`MOST`], and says
/// how many it leaves out.
///
/// `None` where there is nothing to say or no use in saying it: before the
/// thread's first compaction, for a thread shown nothing before it, for ways
/// that are all switched off or gone, where `ways_read` is not known to be
/// offered, and where not even one way fits.
pub(crate) fn recall_line(session_id: &str, project_dir: &str, scope: &str, fits: impl Fn(&str) -> bool) -> Option<String> {
    let thread = shown::thread(session_id);
    let ways: Vec<&str> = thread.from_earlier_windows().into_iter().filter(|id| pull::serves(id, project_dir)).collect();
    if ways.is_empty() || !crate::cmd::settings::approvals::offered(ways_hooks::READ_TOOL) {
        return None;
    }
    let (listed, text) = (1..=ways.len().min(MOST)).rev().map(|n| (&ways[..n], line(&ways[..n], ways.len()))).find(|(_, text)| fits(text))?;
    let ids: Vec<String> = listed.iter().map(|id| id.to_string()).collect();
    // The host may yet fail to write the text, so what it listed waits for
    // the commit, as the posture's own marker does.
    if !deferred::defer_listed(&ids) {
        session::stamp_listed(session_id, &ids);
    }
    session::log_event_with(
        &[
            ("event", "ways_listed"),
            ("omitted", &(ways.len() - ids.len()).to_string()),
            ("compaction_epoch", &thread.epoch().to_string()),
            ("scope", scope),
            ("project", project_dir),
            ("session", session_id),
            ("agent_id", &session::current_agent()),
        ],
        &[("ways", json!(ids))],
    );
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::line;

    #[test]
    fn the_line_says_how_many_ways_it_leaves_out() {
        assert_eq!(
            line(&["d/b", "d/a"], 2),
            "Ways shown to you earlier, latest first: d/b, d/a. If the work at hand needs one that is no longer in context, read it with `ways_read`."
        );
        assert!(line(&["d/b"], 13).contains("latest first: d/b, and 12 more. If"));
    }
}
