---
description: deciding whether a review finding the change owns may be left for later, with the short list of exits, a fix that turns out far larger than the change, asking the operator before any other deferral, and what a cap on review rounds limits
vocabulary: postpone punt leave out of this pr later ticket separate card much bigger than the change design look exit deferral cost now non-blocking nit reviewer said optional review rounds cap follow-up list
scope: agent
refire: 0.15
---
<!-- epistemic: heuristic -->
# When an Owned Finding May Leave the Change

The parent way says which findings the change owns and that each one is fixed in the branch before the merge. This table holds the reasons to fix one here and the only ways one leaves the change.

| Fix an owned finding in this change when any of these holds | It leaves the change only this way |
|---|---|
| The change introduced it: a regression against main | The fix is far larger than the change: its own card and a design look |
| It makes a statement false, in the change or in a doc or comment that describes what the change altered | The fix needs a call that commits the project: ask the operator; it stays open until they answer |
| Its cause is traced and the named fix stays inside the change's files | The fix lands in another in-flight change's files: its owner fixes it before integration |
| Users would feel it | The fix needs verification this change cannot run: ask the operator whether it waits |

A fix far larger than the change marks a deeper flaw or a misread problem; a change that caused one goes back to design. Any other deferral is the operator's call, per finding, with what the fix costs now; without that answer, fix it.

A cap on review rounds limits rounds, not fixes; a review brief asks for no follow-up list.

## See Also

- delivery/merge(softwaredev) — parent: which findings a change owns, and the review gate
- delivery/issues(softwaredev) — residuals: findings the change does not own
- choices(meta) — which calls commit the project and go to the operator
