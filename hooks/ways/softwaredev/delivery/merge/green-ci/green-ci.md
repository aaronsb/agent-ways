---
description: whether every check on a pull request is green, the gh pr checks command that answers it, a check stuck in the queue for a macOS or other slow runner, and a version bump pull request that needs no review
vocabulary: gh pr checks all green red pending bucket skipping queued in_progress macos mac build runner queue version bump lockfile
commands: gh pr (merge|checks)
scope: agent
refire: 0.15
---
<!-- epistemic: heuristic -->
# Green CI Is a Command

Green CI means `gh pr checks <n> --json bucket -q 'all(.[]; .bucket=="pass" or .bucket=="skipping")'` prints `true`. Run it as its own command and read the result before `gh pr merge`. Do not parse the text table. A pipeline's exit status is its last command's, so `gh pr checks 5 | cut -f1 && gh pr merge 5` merges whatever the checks say. A repository with no checks has no green CI to merge under; `gh pr checks` exits 1 there. Trust a guard script once you have seen it refuse a red case. After a merge or an auto-merge request, a hook names any check that was not green; tell the operator when it does.

## A check that only waits for a runner

A check only waiting for a runner does not gate a merge, and a failed check does. Where runners are known to be slow or flaky, count as green a check whose name matches them and that is still queued, and nothing else. `gh` puts a running check (`state` `IN_PROGRESS`) in the `pending` bucket too, and a running check still gates:

```bash
gh pr checks <n> --json name,state,bucket -q '[.[] | select(.bucket != "pending" or .state == "IN_PROGRESS" or (.name | test("<slow-runner-pattern>") | not))] | all(.bucket=="pass" or .bucket=="skipping")'
```

A matching check that fails still blocks. Record each check passed over as deselected, waiting for a runner (code/testing/gates). A required check on a protected branch still holds the merge.

## Version bumps merge on green CI

A release bump PR whose diff is only the package's version line and its lockfile entry merges once CI passes, without a review. The code it releases was reviewed when it merged, and the bump adds nothing to read. A bump that carries anything else, such as a changelog entry or a fix, takes the gate like any other change. It holds only where the repository enforces no review and its policy could be read.

## See Also

- delivery/merge(softwaredev) — parent: the review gate, and landing the change once CI is green
- delivery/ci(softwaredev) — one CI run per tree, and duplicate runs
- code/testing/gates(softwaredev) — the deselected state a passed-over check is recorded in
