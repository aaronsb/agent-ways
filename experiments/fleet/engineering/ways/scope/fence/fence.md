---
description: Which GitHub work belongs to the fleet. engineering/fence.conf sets the fence by owner pattern; inside it everything is triaged, outside it only a direct ask of the operator (review request, mention, assignment) is raised, labelled outside the fence, with no CI, security-scan or proactive work.
vocabulary: fence fence.conf scope out of scope employer org organization client org personal repo notifications triage digest rerun ci failure security scan dependabot review request mention assignment proactive
commands: \bgh\b.*\b(operator-personal|side-project-org|other-org-c)/|\bgh\b.*-R\s+(operator-personal|side-project-org|other-org-c)/
files: engineering/fence\.conf$|engineering/monitors/github\.sh$
refire: 0.15
scope: agent
---

# The engineering fence

The operator's GitHub account sees the employer's work, client work, personal repositories and other organizations. Engineering works what is inside the fence. The operator set the fence on 2026-12-07 and changes it by editing one file.

## Where the fence is

`engineering/fence.conf` sets it, matched against a repository's owner, case-insensitive, in three sections:

| Section | Entries | Effect |
|---|---|---|
| `[include]` | Extended regular expressions, starting with `^org-a` | An owner that matches one is inside |
| `[exclude]` | Extended regular expressions, such as `^operator-personal$` and `^side-project-org$` | An owner that matches one is outside, whatever else it matches |
| `[client]` | Exact owner names, one per line | A client or partner org where the employer does delivery work, fully inside |

Every other owner is outside. That covers organizations such as `other-org-c`, and anything new that matches no pattern. Read the file whenever scope is in doubt, and never repeat its lists from memory. A change to the fence is the operator's, made in that file.

## What we do on each side

| | Inside | Outside |
|---|---|---|
| Notifications | Triage all of them | Raise only a review request, a mention or an assignment, labelled "outside the fence" |
| CI failures, security scans | Report and diagnose | Neither report nor diagnose |
| Proactive work: fixes, bump PRs, findings | Yes, under the standing grants | No |
| Digest and handoff lines | Yes | Only the direct asks |

A direct ask from outside the fence is handled in full: read the PR, draft the review, carry the decision. An item outside the fence that is already in a digest or a handoff is dropped, unless it is a direct ask. Say once that it was dropped and why, then stop mentioning it.

## How the monitor applies it

`monitors/github.sh` reads `fence.conf` on every poll, so an edit applies at the next poll without re-arming. It reports every notification whose owner is inside. From outside, it reports only `review_requested`, `mention`, `team_mention` and `assign`, each line beginning `github outside the fence:`. If the file cannot be read, the monitor says so once. Until the file is back it reports only direct asks, and it holds every other item back so that it is judged once the fence returns.

Reading notifications by hand with `gh api notifications` bypasses the script, so apply the fence to what you read there too.
