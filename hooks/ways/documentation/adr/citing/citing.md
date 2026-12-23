---
description: where a record's number is cited; a references block in a code comment or docs page, never an error message customers see, and a paper cited in a record
vocabulary: cite citation number references block code comment error message customers paper literature
pattern: \b(error messages?|comments?|output|docs? pages?)\b.{0,30}\badr-?\d+
commands: adr\ cite
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: convention -->
# Citing Decision Records

Records ship with the codebase and rarely with the software built from it. Where a citation goes depends on whether its reader can open the record.

- **The text stands on its own.** A comment, page, message or way says what the thing does and why in its own words. A reader should never have to open a record to finish a sentence. When you move a citation out and the sentence stops making sense, read the record and write the explanation it was standing in for.
- **In text that stays with the repository, cite at the end.** In a code comment, a `References:` line opens a block that runs to the end of the comment. In a docs page, a `References` heading opens a section. Each entry names the record and says what it decides for the code or page above it.
- **Text that ships carries no record numbers.** Program output, error and lint messages, TUI labels, hook messages and way bodies reach readers who cannot open the record. In a tool copied into other projects, the same number names a different record. Say what the record decides. A way that implements a decision names the record in its provenance sidecar as a `policy` entry with `type: adr`.

```rust
/// Retries the display handoff once a second while this terminal is shown.
/// Another program may release the display at any moment and nobody may
/// press a key, so the retry runs on its own instead of waiting for input.
///
/// References:
/// - ADR-NNN, "Replies and policy": the slow retry and its pace.
/// - ADR-MMM D1: why the terminal needs display ownership to draw.
```

`adr cite` checks where each citation sits. `cite.placement` in `adr.yaml` sets the strength (`error`, `warn` or `off`; unset reads as `warn`), and `cite.shipped` lists paths whose text ships. `adr cite --check --since <ref>` holds only the lines changed since `<ref>` to the rule, so a project with old citations can enforce it on new text first.

## Citing Outside Literature

A record that rests on an outside concept, practice or paper cites it in its References section: the author, title, year and a link. The entry says whether the source was read in full or through a secondary account, and it states in the record's own words what the decision takes from the source. Before citing, run the checks in research/provenance.

ADRs and research records carry the formal references, and a way's text carries none. Where a `<way>.sources.yaml` sits beside a way, that file is the way's link to those records.

## See Also

- adr(documentation) — parent: when to write a record, and the commands for this project
- research/provenance(research) — tracing a claim or a citation to its source
- writing/plain(writing) — sentences that stand without the record
