---
description: a check, scanner or script that disagrees with the code it checks; suspecting the tool first, retiring one that gave a false positive, and never editing what it reads to make it pass
vocabulary: false positive false alarm checker script scanner wrong instrument measurement disagrees gaming the check changed the value it reads effective state client path
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: heuristic -->
# The Instrument Is the First Suspect

When a check and its subject disagree, read the raw source at the cited location before recording the finding. Two contradictory measurements of your own indict the method. A line-oriented scan over a multi-line construct produces a number that looks like evidence. A tool that produced a false positive is fixed or deleted in the same change that retracts its output. A discredited tool left in place will be quoted again.

Never satisfy a check by changing what it measures. Do not remove the value it observes, do not edit the declaration it reads, and do not revert the change that tripped it. When an assertion fails because the product deliberately changed, update the assertion. When it fails because it found a defect, fix the defect or pin the broken behavior under a named marker (code/testing/gates/assertions).

A gate measures the effective state, read back through the path a real client takes. A check that reaches the service by a shortcut cannot see faults in the path it skipped. A control's presence in the code says nothing about its wiring. Verify the flag value on every path that can produce the outcome.

## Common Rationalizations

| Rationalization | Counter |
|---|---|
| "The check was wrong, so I fixed the file it reads" | The declaration now records a bug. Fix the instrument. |

## See Also

- code/testing/gates(softwaredev) — parent: gate states, positive controls, and the report format
- code/testing/gates/assertions(softwaredev) — pinning broken behavior under a named marker
- code/testing/evaluation(softwaredev) — driving the real path a user takes
