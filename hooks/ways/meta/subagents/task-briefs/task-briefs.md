---
description: wording a subagent's brief for a read-only survey, a defect planted to prove a test and then restored, a re-review after a fix, or a git worktree that must start from the right base branch
vocabulary: subagent brief worktree base branch merge-base ancestor planted defect plant break on purpose restore backup mtime read-only survey investigation re-review
scope: agent
refire: 0.15
---
<!-- epistemic: convention -->
# Briefs by Kind of Task

What every brief carries is in subagents/briefs. Add the section below that fits the task.

## Investigation Briefs

For read-only fan-out (`Explore`, or `general-purpose` told to read only), state these rules in the brief:

- Say "not found" rather than guess
- Every claim carries a file path and an exact value (version, port, name)
- Sample rather than bulk-read: name the manifests, entry points, and config files to start from
- End with what was deliberately omitted, so the caller can ask for it

## Planting a Defect

A brief that has the worker plant a defect to prove a test catches it names the restore steps. The rule itself is in code/testing/gates.

- Back the file up, plant, run the test, move the backup into place: `cp f f.bak`, edit `f`, test, `mv f.bak f`. `git checkout`, `git restore` and `git stash` discard the worker's uncommitted edits along with the plant.
- Run `touch f` after the `mv`. The moved file keeps the backup's older mtime, so mtime-based build tools (cargo, make) skip the rebuild and run the binary built with the plant. A test that stays red after the plant is removed is the tell.

## Re-review After a Fix

A re-review after a fix is sized to the fix. A one-function fix gets that function's tests and the crate's suite. A worker runs the focal gates its change reaches. The full gate set runs once per tree at integration, on the wave candidate or in the PR's CI, and not once per worker or per branch (code/testing/gates/attention).

## Worktree Isolation

A worktree agent starts from the default branch. When the work belongs on another branch, the brief has it run `git checkout -b <branch> <base>` and check `git merge-base --is-ancestor <base> HEAD`.

A worktree that builds into the main checkout's target directory leaves binaries the main checkout reuses, with the worktree's paths compiled in. If that happened, run `cargo clean -p <crate>` there.

## See Also

- subagents(meta) — parent: when to delegate, and the return shape
- subagents/briefs(meta) — what every brief carries
- research(research) — the fan-out step that uses the investigation rules
- code/testing/gates(softwaredev) — when a planted defect counts
- code/testing/gates/attention(softwaredev) — focal gates per change, and the full pass once per tree
