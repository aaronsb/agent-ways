---
description: Agent Decision Records (ADRs) — creating, managing, and referencing ADRs for technical choices, how reversible a decision is, a deliberate deviation from a standard, and superseding an accepted ADR
vocabulary: adr architecture decision record design pattern technical choice trade-off rationale alternative reversibility reversible one-way irreversible deviation deviate depart standard exception waiver supersede superseded accepted defer as-built alternatives deferral vendoring
pattern: (^| )adr( |$)|architect|decision|design.?pattern|technical.?choice|trade.?off
files: docs/architecture/.*\.md$
macro: prepend
scope: agent, subagent
requires: ["Bash(chmod:*)", "Bash(cp:*)", "Bash(mkdir:*)", "Bash(touch:*)"]
refire: 0.15
---
<!-- epistemic: convention -->
# ADR Way

## When to Write an ADR
- Architectural choices (databases, frameworks, patterns)
- Technical approaches with trade-offs
- Process or methodology changes
- Security or performance decisions
- Anything you'll need to remember "why we did it this way"

## Commands, Format and Lifecycle

The section above this way, when present, gives this project's ADR commands and lifecycle, and the record format or where to read it. It depends on the tool the project vendored and the contract its `adr.yaml` declares. Follow it over any habit from another project.

`adr contract` shows the contract `adr.yaml` declares and the one the tool writes. When `adr.yaml` is behind, `adr contract --upgrade` brings it to the tool's contract. Use it rather than editing the contract line by hand.

Projects define their own domains and ranges in `adr.yaml`; `adr domains` shows them. A record's number is permanent. `adr domain add`, `rename` and `move` change the layout and rewrite every path to what moved, and they leave `ADR-N` citations as they are.

## What Counts as a Decision

- **Doing nothing is a decision** when the alternatives were live. Record the destination, the trigger that starts the work, and what makes waiting safe.
- **An as-built observation does not qualify.** A detail reconstructed from source with no recorded rationale goes in an evidence record, a design note or a README, marked "rationale not recorded".
- **A deliberate deviation qualifies.** When the project departs from a standard on purpose, the ADR names the standard, the reason, the scope (paths, environments, components), and the condition that ends it. Without the end condition a later session reads the departure as drift and fixes it.

## State the Principle

A record states the reusable decision, so that a reader who never saw the session can apply it to a different feature. The exploration that led to it stays out. adr/record has the test and what to strip.

## Reversibility

Tag every ADR with one of three grades: reversible (changed in one session, no data migration), expensive (a multi-day project), one-way (a rewrite or a migration on live data). Let the tag graduate when the cost changes at a known point: "reversible now, expensive after the first production import". A one-way decision gets the fullest Alternatives section, with a concrete reason each alternative lost.

## Citing Records

Code comments and docs pages say what the thing does and why in their own words, and cite the record in a `References` block at the end. Text that ships carries no record numbers. adr/citing has the rules and the check that enforces them.

## Fixing ADR Issues

**Run `adr lint` before editing ADR files.** The linter names what is wrong: missing or unclosed frontmatter, invalid fields, dangling or one-sided links, and under adr/v1 the contract's own rules. Fix what it reports rather than opening files and guessing.

## See Also

- adr/record(documentation) — child: the record format, its Summary, and stating the principle
- adr/citing(documentation) — child: citing records, and citing literature in one
- adr/consider(documentation) — handing a decision to the operator, their answer, and raising concerns
- adr/figure(documentation) — a record that decides something a reader sees carries a figure, paired with it as published
- adr-context(documentation) — read existing ADRs before building
- adr/migration(documentation) — adopting ADR tooling in existing projects
- delivery/implement(softwaredev) — ADRs feed implementation planning
- writing/plain(writing) — plain sentences and terms defined on first use in a record
