---
description: Landing an increment to main — the review gate is a four-square decision, not one policy. Size each branch's review to the change, with deep review for a change that sets direction or has a high blast radius and the breadth review once on the integrated candidate, choose the human gate by whether the work sets direction, merge when the only unfinished checks are waiting for a runner, fix every review finding the change owns before the merge instead of filing what was marked non-blocking, then merge and clean up. Route to the /merge skill.
vocabulary: merge land increment ship it review gate code review findings fix remediate approve pull request pr blast radius complexity swarm single agent focal ambient integration candidate wave candidate breadth review pending check waiting runner queued slow runner operator read direction architecture merge cleanup delete branch four square gate before merge reviewer codeowners swarm-gate dispatch non-blocking follow-up defer later disposition traced root cause fix now regression owned finding fix round review round
pattern: /merge\b|merge (this|it|the pr)|land (this|it)|review.{0,20}(fix|and merge)|fix the findings|ship (it|this)|squash.?merge|rebase.?merge
commands: gh pr (merge|checks)
refire: 0.15
scope: agent
---
<!-- epistemic: heuristic -->
# Merging

Landing an increment is the **stable tail** of the develop loop, the part that runs the same way every time: review → fix → merge → clean up. The **`merge` skill** runs it. This way sets the review gate for each change: how deep the review goes, and whether a person reads the change before the merge, depend on the work.

## The repository's enforcement decides first

Every project sets its own review policy, and the strict ones encode it mechanically: a ruleset or protected branch that requires approvals, a CODEOWNERS file, required status checks, commit hooks. Before classifying, read what this repository enforces. That enforcement is the project's policy and it decides. The judgement below applies only where nothing enforces review, and it can add review to what a mechanism requires but never remove any. When the policy cannot be read (no forge CLI, no access, an unfamiliar host), treat review as required.

| Where | What to read |
|---|---|
| Default branch | `git symbolic-ref --short refs/remotes/origin/HEAD` |
| GitHub | `gh api repos/{owner}/{repo}/rules/branches/<branch>`; `gh api repos/{owner}/{repo}/branches/<branch>/protection` (a 404 means none) |
| GitLab | `glab api projects/:id/protected_branches`; `glab api projects/:id/approval_rules` |
| Any repository | `CODEOWNERS` at the root, `.github/`, `.gitlab/` or `docs/`; `git config core.hooksPath`; `.pre-commit-config.yaml`; `.husky/` |

## The four-square

Classify the increment on two axes and pick the path:

|                          | machine review: **light** (small, contained diff) | machine review: **deep** (sets direction, or high blast-radius) |
|--------------------------|----------------------------------------------------|---------------------------------------------------------------|
| **human gate: none** (routine, or already read) | **run it** — a quick `code-review` (or skip) → merge | **deep gate** — one deep review of the change, adversarially verified → agent-gated merge |
| **human gate: required** (sets direction, moves a golden, or unread one-way door) | **review + offer** — single-agent review → "want to read before I merge?" | **full gate** — deep review **and** operator approval before merge |

- **The X axis** is driven by **complexity and blast-radius**: diff size, number of files, core-vs-leaf, test coverage, reversibility. A large change to a core path gets a deep review, and a small change to a leaf gets a quick one.
- **The Y axis** is driven by **whether the work sets direction** — an ADR that steers architecture lands in the bottom row no matter how small the diff — by **whether it moves a golden** (code/testing/gates/assertions), and by **whether the operator has already read it**. If they wrote it or reviewed it live, the human gate is already satisfied.

When the classification is unclear, **raise it with the operator** instead of picking a corner silently. Inside a `/goal` loop, lean toward the corners without a human gate; outside one, ask which corner applies.

In every corner, a request to merge is a request for the review that corner names. Start the reviewer without asking permission again, and say in a clause what the review buys. The question to raise is *which corner* applies; *whether to review* is already settled. See ADR-175.

## Breadth review runs on the integrated candidate

Review on each branch is focal: it is sized to the change, and a re-review after a fix is sized to the fix. The breadth review fans reviewers across dimensions and adversarially verifies their findings. It runs once on the integrated candidate: the integration branch, the wave candidate, or the range a release collects before its bump. Defects that live between branches, and wrong focal calls, show up there (code/testing/gates/attention). A review swarm on every branch is not the default.

## Version bumps merge on green CI

A release bump PR whose diff is only the package's version line and its lockfile entry merges once CI passes, without a review. The code it releases was reviewed when it merged, and the bump adds nothing to read. A bump that carries anything else, such as a changelog entry or a fix, takes the gate like any other change. It holds only where the repository enforces no review and its policy could be read.

## Green CI is a command

Green CI means `gh pr checks <n> --json bucket -q 'all(.[]; .bucket=="pass" or .bucket=="skipping")'` prints `true`. Run it as its own command and read the result before `gh pr merge`. Do not parse the text table. A pipeline's exit status is its last command's, so `gh pr checks 5 | cut -f1 && gh pr merge 5` merges whatever the checks say. A repository with no checks has no green CI to merge under; `gh pr checks` exits 1 there. Trust a guard script once you have seen it refuse a red case. After a merge or an auto-merge request, a hook names any check that was not green; tell the operator when it does.

A check only waiting for a runner does not gate a merge, and a failed check does. Where runners are known to be slow or flaky, count as green a check whose name matches them and that is still queued, and nothing else. `gh` puts a running check (`state` `IN_PROGRESS`) in the `pending` bucket too, and a running check still gates:

```bash
gh pr checks <n> --json name,state,bucket -q '[.[] | select(.bucket != "pending" or .state == "IN_PROGRESS" or (.name | test("<slow-runner-pattern>") | not))] | all(.bucket=="pass" or .bucket=="skipping")'
```

A matching check that fails still blocks. Record each check passed over as deselected, waiting for a runner (code/testing/gates). A required check on a protected branch still holds the merge.

## Remediate before you merge

A review is worth running only if its findings get fixed, and one short of blocking is not thereby deferred (ADR-613, ADR-614).

- **The change owns a finding** when the change caused it, when it sits inside a function, section or config block the diff touches, or when it sits in this repository's code that the behaviour the change claims runs through. A defect in a dependency maintained elsewhere is not owned, and a workaround for it in the change's own code is. A finding about a whole file, such as its length, is owned only when the change made it worse.
- **Fix every owned finding in the branch before the merge**, wording included, under the project's conventions. Where no convention covers the fix and the call commits the project to nothing new (choices), settle it as an ADR, a project way or an instruction-file line, and say so in the PR.
- **Filing an issue does not fix an owned finding.** Decline one only with evidence in the PR that it is wrong.

| Fix an owned finding in this change when any of these holds | It leaves the change only this way |
|---|---|
| The change introduced it: a regression against main | The fix is far larger than the change: its own card and a design look |
| It makes a statement false, in the change or in a doc or comment that describes what the change altered | The fix needs a call that commits the project: ask the operator; it stays open until they answer |
| Its cause is traced and the named fix stays inside the change's files | The fix lands in another in-flight change's files: its owner fixes it before integration |
| Users would feel it | The fix needs verification this change cannot run: ask the operator whether it waits |

A fix far larger than the change marks a deeper flaw or a misread problem; a change that caused one goes back to design. Any other deferral is the operator's call, per finding, with what the fix costs now; without that answer, fix it. A finding the change does not own is a residual (`delivery/issues`) and does not hold the merge.

A cap on review rounds limits rounds, not fixes; a review brief asks for no follow-up list.

## Then land it

Merge with a regular merge commit, which keeps the branch's commits in the history (see `delivery/github`), then run the full cleanup: back to `main`, pull, prune, and delete the merged branch. Merging an increment does **not** cut a release. Versions, changelogs and artifacts belong to `delivery/release` and the `/release` skill, a separate and larger step.

## Reconcile the decision ledger

An ADR that authorized the work stays at `Draft` until the work merges. Once the merge lands, the ADR describes the system, so set it to `Accepted` during the cleanup. Run `adr archive` on an ADR that the merge supersedes, or that the work showed was unnecessary.

No check fails while records drift. An audit in August 2026 found seventeen ADRs still at `Draft` or `Proposed` with their work long shipped; a one-line edit at each merge would have kept them current.

## See Also

- delivery/github(softwaredev) — PR creation, merge strategy, and post-merge cleanup discipline.
- delivery/commits(softwaredev) — the commit quality the PR is built from.
- delivery/release(softwaredev) — the heavier sibling: publishing a versioned release.
- delivery/ci(softwaredev) — one CI run per tree, and checks that wait for a runner.
- delivery/groundwork/sequence(softwaredev) — a hold for an area that cannot yet be verified, decided before the four-square classifies the review.
- develop(meta) — the loop that this way finishes.
- code-reviewer (subagent, `agents/code-reviewer.md`) — the reviewer `merge` spawns at the gate; the built-in `/code-review` is the operator's manual equivalent.
