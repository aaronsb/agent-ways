---
description: writing or editing the text of a decision record; its frontmatter fields, the basis and who made the call, the summary that opens it, dated notes on an accepted record, and stating the reusable principle without the story of how it was found
vocabulary: record text fields frontmatter basis level authored directed guided said via observable summary probes inversion dated note edited accepted record in place supersede amend principle generalize trip report session specifics
files: docs/architecture/.*\.md$
macro: prepend
requires: ["Read", "Bash(head:*)", "Bash(sed:*)"]
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: convention -->
# Writing a Decision Record

The section above, when present, gives the record format this project's contract asks for. Without it, the format is in the output of the parent way, adr(documentation).

## Generalize the Decision

An ADR records the **durable principle**. The discovery path that led to it stays out. After a long exploration the draft wants to accrete the session's specifics — the exact feature, the messy inversion, the trip-report of what you tried. Strip them. The ADR is the *reusable decision*; the exploration stays in the session.

The test: a future reader who never saw your session should be able to apply this decision to a *different* feature. If the ADR only makes sense once you know the story that birthed it, it's a trip report.

- **State the principle** at the altitude where it generalizes — "a unit of work must do bounded work per cycle," not "the poller-wrapped-in-attend-wrapped-in-Monitor stack needs a bound."
- **Relegate the discovery** to at most a brief motivating example in Context — one or two sentences naming what surfaced the need. Leave the debugging replay out.
- **Decision and Consequences carry no session-specifics.** If a sentence only parses with this week's feature in mind, lift it to the general form or cut it.

A generalized ADR is reusable across everything that hits the same force. A discovery-laden one is single-use.

## See Also

- adr(documentation) — parent: when to write a record, reversibility, and the commands for this project
- adr/consider(documentation) — asking the operator the Summary's probes and recording the answer
- adr/figure(documentation) — a record that decides something a reader sees carries a figure
