---
contract: adr/v1
kind: decision
verb: add
capability: authoring
basis:
  - operator: aaronsb
    level: directed
    said: "Way text works because it is the operator's own analogies re-authored as a way of doing things. Keeping research and formal definitions out of it keeps the model on the task, where they would draw it toward the research or report an idea came from. A way must not carry bias it cannot afford: what a way says is taken as the real thing. Formal references belong in ADRs, where they are expected."
    via: "Claude Code session in agent-ways, 2026-12-02 local time (2026-12-03 UTC), relayed by the lead session to the drafting subagent. Paraphrased: the operator has asked not to be quoted verbatim in ADRs."
    paraphrase: true
  - operator: aaronsb
    level: guided
    said: "The link is a bowtie-shaped mapping, which the operator framed as a graph functor: one side is the plain terminology that steers the agent, the other is the formal representation in the literature, and the concept is where they meet. It lives in ways metadata a session does not normally receive, attaching each way as written to the recognised literature and practice, and could be served by a ways MCP tool along the lines of get sources."
    via: "Claude Code session in agent-ways, 2026-12-02 local time (2026-12-03 UTC), relayed by the lead session to the drafting subagent. Paraphrased: the operator has asked not to be quoted verbatim in ADRs."
    paraphrase: true
  - evidence: "docs/research/term-sources/README.md, a source check run 2026-12-02 of coined terms in hooks/ways against the texts that define the nearest established names, with a skeptic pass the same day. Most verdicts came back keep ours: every established name checked carried something the way does not mean, such as a direction, a value judgement, a statistical purpose or an implied motive. Two words collide with a meaning the model already carries: the waterline reads backwards to a reader who knows W. L. Gore's (no way cites Gore today), and the patch-join seam names a defect where Feathers' seam is a substitution point. One way misnames a practice: attention.md gives presubmit, a fixed fast subset run before submit, as a name for the full pass. One word, discovered, files a deliberate skip and a silent failure under one state. (Corrected 2026-12-03: this entry said four words collide.)"
  - evidence: "Code read 2026-12-02. ways-core provenance.rs (scan_provenance) joins each way to a sidecar named exactly provenance.yaml and counts every one that parses as a way with provenance. ways author lint (cmd/lint/provenance.rs) rejects a provenance.yaml with neither policy nor controls, and ways-audit lint reports 'claim declared but no controls listed' for one with no controls. 20 ways carry a provenance.yaml. None of the ways the collision rows name (core.md, meta/choices, code/testing/gates, gates/attention, code/quality/integration) has one."
  - evidence: "Code read 2026-12-02. A ways_read pull is stamped as a disclosure only by the PostToolUse entry in settings.json whose matcher is mcp__agent-ways__ways_read; it runs hooks/ways/check-pull.sh, which runs ways hook pull. The ways-mcp server runs ways lookup and stamps nothing (tools/ways-mcp/src/modules/lookup.rs, tools/ways-cli/src/cmd/show/pull.rs)."
  - evidence: "Code read 2026-12-02. Injection strips frontmatter (static_way_body calls frontmatter::body_text). Corpus staleness (cmd/corpus.rs, any_way_file_newer) is keyed on the mtimes of .md and .jsonl files, so a frontmatter edit marks the corpus stale for rebuild and a .yaml sidecar edit does not. Lint flags an unknown top-level frontmatter field unless it starts with x-."
  - precedent: ADR-110
  - precedent: ADR-314
  - precedent: ADR-178
  - precedent: ADR-701
agent:
  name: Claude
  model: claude-opus-5-5
considered:
  - operator: aaronsb
    said: "Yes: a session sees a source only when it asks, including a session editing a way."
    via: agent-ways Claude Code session, 2026-12-03, answering the Summary's two probes in chat after the bowtie and read-paths figures were shown; paraphrased at the operator's request
    paraphrase: true
    covers: [no-steer]
  - operator: aaronsb
    said: "Remove a collision entry once the way no longer uses the word; it is then no longer current."
    via: agent-ways Claude Code session, 2026-12-03, answering the Summary's two probes in chat after the bowtie and read-paths figures were shown; paraphrased at the operator's request
    paraphrase: true
    covers: [keep-collisions]
  - operator: aaronsb
    said: "Yes to the two review amendments: the reserved id core for core.md's sidecar, and the word field on opposite names with the tiebreak for where an entry lives."
    via: agent-ways Claude Code session, 2026-12-03, after the amended lines for PR 1427 findings 1 and 2 were quoted in chat
    paraphrase: true
status: accepted
date: 2026-12-02
deciders:
  - aaronsb
related:
  - ADR-110
  - ADR-178
  - ADR-200
  - ADR-314
  - ADR-701
observable:
  - "run: ways lookup sources softwaredev/code/testing/gates prints the ambient concept from gates.sources.yaml, which the implementing change seeds from the ledger, as JSON; ways lookup sources core resolves to hooks/ways/core.sources.yaml; and a way with no sidecar prints an empty list"
  - "run: call ways_sources on a way, then send a prompt that matches it; the way is injected as it would have been without the call, and the session's disclosure state for the way is unchanged"
  - "run: ways-audit report gives the same with-provenance and without-provenance counts before and after a sources sidecar is added to a way with no provenance.yaml"
  - "run: ways author lint errors on a sources sidecar whose relation is outside the five labels, and passes once the plant is removed"
---

# ADR-616: A way's terms link to their formal sources in a sidecar that a session reads only on request

## Summary

- **Decided:** A way's body stays plain method. It names no author or source and carries no citation. Formal references live in ADRs and research records, and a way's sidecars link to those records. The link from a way's plain term to the established literature lives in a per-way sidecar, `<way>.sources.yaml`, beside the way file. Each entry is a concept: the term as the way uses it, our one-sentence meaning, the record where its source check is written up, and one or more formal names, each with a citation, a verbatim quote, whether the quote is from the defining text or a summary, a relation label (same, narrower, wider, opposite, related), a verified date and, for a collision, the word in the way that collides. Nothing injects the sidecar. A session reads it only by asking, through a new `ways_sources` tool backed by `ways lookup sources`, and that read stamps no disclosure. `ways author lint` checks the sidecar's structure. A lint that warns when a way body uses the colliding word of an `opposite` name is a follow-up. (Edited 2026-12-03 after the review of PR 1427: the entry gained the colliding word, and the lint keys on it. It read: "a relation label (same, narrower, wider, opposite, related) and a verified date" and "a term its sidecar marks opposite".)
- **Trades away:** A reader of a way cannot see where a rule comes from without a second lookup. The literature link becomes a second file per way to keep current, and a concept used by several ways is recorded once, beside the way that defines it, so the other ways' sidecars do not show it. The provenance sidecar stays separate from it.
- **One-way?** No. Reversible now: no sidecar exists yet, and the change adds a file format, a lookup verb, an MCP tool and a lint rule. Once the corpus is populated, a change of format is a scripted migration across every sidecar.
- **Probes:**
  - *Confident (no-steer):* A session sees a source only when it asks for one, through the sources tool, the CLI, or by opening the file. Nothing a hook injects carries a source, and an authoring session editing a way does not get the way's sources unless it asks. Is that where you meant the line to be?
  - *Not confident (keep-collisions):* When a way's word collides with an established meaning, such as the waterline against Gore's, the entry stays in the sidecar with relation opposite after the way's word changes. It then records why the word is not used and lets a later lint warn an author who brings it back. Do you want collisions kept as history like that, or removed once the way no longer uses the word? *(2026-12-03: the operator chose removal; item 4 holds the rule.)*
- **Inversion:** At one end, a way cites its literature inline: every rule is traceable, and every injection turns the model toward the source and the argument about the term. At the other, no link to the literature exists anywhere: the text is plain, collisions go unchecked, and nobody can say where a rule comes from. This decision keeps the link and puts it where only a deliberate read reaches it.

## Context

A way is method injected into a session's context. Its text is written from the operator's own analogies, re-authored as a way of working, and the operator holds that this is why ways work: free of research and formal definitions, the text keeps the model on the task. The model takes what a way says as the real thing, so a way cannot afford to carry a bias it did not mean to. Text the model reads steers what it does: the model imitates the prose it reads (ADR-178), and a record number in text that ships is a reference its reader cannot follow (ADR-314). A citation to outside literature in a way body works the same way. It is context, and it turns the model toward the source and the argument about the term, away from the task.

The link between a way's plain term and the formal literature still has two uses. It is a collision check: a coined word can carry an established meaning the model already holds, and a way that uses it in another sense is read wrong. It also answers a person who asks where a rule comes from. A source check of the corpus (docs/research/term-sources/README.md, 2026-12-02) showed both. Most coined terms fit the method more exactly than the nearest established name. Two coined words collide, the waterline and the patch-join seam. One way names an established practice wrongly, giving presubmit as a name for the full pass. One word, discovered, files two different cases under one state.

ADR-110 settled a similar question for governance. It split each way directory by who reads each part: frontmatter holds only what the matching pipeline reads, and compliance mappings moved to a `provenance.yaml` sidecar that only the governance tooling reads. Literature sources have a third reader, a person or agent who asks, so the same split applies to them.

## Decision

### 1. Way text stays plain, and formal references live in records

A way body names no author, paper, book or organisation as the source of a rule, carries no citation, and uses no "this is known as" construction. An established name enters a way body only where a probe shows that the name changes behaviour for the better, and then as a plain word with no citation. A word in `vocabulary:` is a matching question, measured with `ways author match` before and after (ADR-701); this decision does not govern it.

Formal references to outside literature live in ADRs and research records, where a reader expects them. A research record, such as the term source ledger under `docs/research/`, holds a source check with its quotes and verdicts. An ADR cites the literature it rests on in a References section at its end, and each entry says what the record takes from the source. A way's sidecars link to those records and carry no prose of their own about the literature: a sources entry names the record its finding comes from (item 2), and a provenance sidecar names an ADR the way implements as a `policy` entry with `type: adr`, as it does today. `adr cite` checks only ADR-N citations, so a References section that lists outside literature gives it nothing to check, and it skips files under `docs/architecture/` altogether.

### 2. The sources sidecar

A way's literature link lives in `<way>.sources.yaml` beside the way file, named after the way as `<way>.golden.jsonl` and `<way>.locales.jsonl` are. `core.md` sits at the root of the ways tree, so its sidecar is `hooks/ways/core.sources.yaml`, read through the id that item 3 reserves for it. The sidecar is optional, and a way with no sources has no file.

A concept's entry lives beside the way that defines the term, meaning the way whose text states what the term means. A way that only uses the term carries no copy, so each fact is recorded once. When more than one way defines the term, the entry lives beside the way the project names as the definition. This project's `.claude/CLAUDE.md` names the gates way as the definition of focal and ambient, so the ambient concept lives in `gates.sources.yaml`, although `attention.md` also defines it. When the project names no definition, the entry lives beside the nearest way above all the ways that use the term, with `core.md` as the way at the root.

> Edited 2026-12-03 after the review of PR 1427: `core.md`'s sidecar gained an id, and the rule gained a tiebreak. It read: "`core.md`'s sidecar is `hooks/ways/core.sources.yaml`. … A concept's entry lives beside the way that defines the term."

The sidecar is a span, drawn below as a bowtie. The knot is the concept, stated as our one-sentence meaning. The left side is the way's plain term. The right side is a fan of formal names, each reached by an arrow with a relation label that says how the formal name, read in its source's sense, relates to the concept.

![Three bowties, one per concept. Each has the way's plain term on the left, the concept in the middle as our one-sentence meaning, and formal names on the right, each reached by a labelled arrow. Top: "waterline" from meta/choices, the concept "a call goes to the operator when it is costly to reverse or the operator holds a stake in it", with Gore's waterline principle marked opposite, its word "waterline", and the one-way door marked narrower. Middle: the core.md line "scrutinize an input harder when it already matches where you were heading", the concept "unwitting partiality to the hypothesis in hand", with confirmation bias marked same. Bottom: "ambient", whose entry lives in the gates way, with gates/attention as another way that uses it, the concept "one full pass of every gate over the combined tree, once per tree", with retest-all marked narrower, post-submit marked related, and presubmit marked opposite, its word "presubmit" in attention.md, as of the source check. The left column lists examples of the ways that use each term and is labelled as way text, injected; the middle and right columns as the sources sidecar, read on request.](figures/ADR-616-sources-bowtie.svg)

> Edited 2026-12-03 after the review of PR 1427: the figure shows each `opposite` name's `word`, puts the ambient entry in the gates way, and labels its left column as examples of the ways that use a term. It showed the ambient entry in gates/attention and no `word`.

| Relation | The formal name, read in its source's sense |
|---|---|
| `same` | means what the concept means |
| `narrower` | covers part of the concept |
| `wider` | covers the concept and more |
| `opposite` | contradicts the concept or points to another one, so a reader who knows the source reads the way wrong; this is a collision |
| `related` | is adjacent, and neither covers the other |

Each name's relation is judged against this table on its own. A name gets `opposite` only while a way body uses the word that collides, recorded in `word`. A name that contradicts the concept but whose word no way uses is `related`, or `wider` where it covers more.

Each concept entry has these fields:

| Field | Required | Holds |
|---|---|---|
| `terms` | yes | the word or phrase as the way body uses it, one or more |
| `meaning` | yes | our meaning in one sentence, taken from the way text |
| `record` | yes | where the source check for this concept is written up: a URL, or a path relative to the ways root that holds the way, such as `../../docs/research/term-sources/README.md` from `hooks/ways`. `ways_sources` returns the path resolved, so a session opens the record from the tool's answer whatever its working directory |
| `names` | yes | one or more formal names, each with the fields below |
| `names[].formal` | yes | the established name |
| `names[].relation` | yes | one of the five labels |
| `names[].word` | when `relation` is `opposite` | the exact word or phrase in a way body that collides. It can differ from `terms`: for the ambient concept the colliding word is `presubmit`, in `attention.md`. The collision lint and the removal rule in item 4 key on it |
| `names[].cite` | yes | the citation: author, year, title, venue |
| `names[].url` | no | where the cited text was read |
| `names[].quote` | yes | the defining sentence as read, verbatim, from the source `quote_from` names |
| `names[].quote_from` | yes | `primary` when the quote is from the defining text itself, `secondary` when only a summary of it was reachable |
| `names[].verified` | yes | the date the quote was checked against the text at `url`, or against the cited text when there is no `url`, as YYYY-MM-DD |
| `names[].note` | no | the fit in a sentence: what the name brings in that the way does not want |

> Edited 2026-12-03 after the review of PR 1427: `word` is new. `record` read "the repository path of the research record or ADR where the source check for this concept is written up", `quote` read "the defining sentence, verbatim", and `verified` read "the date the quote was checked against `url`".

A formal name whose defining text and summary were both unreachable gets no entry, since its quote would come from memory. The ledger rows are the seed data, each name with the relation the ledger's verdict mapping gives it (Edited 2026-12-03 after the review of PR 1427; it read: "The ledger rows are the seed data."). The waterline concept, as `choices.sources.yaml` would hold it:

```yaml
concepts:
  - terms: [waterline]
    meaning: A call goes to the operator when it is costly to reverse or the operator holds a stake in it.
    record: ../../docs/research/term-sources/README.md
    names:
      - formal: Waterline principle (W. L. Gore & Associates)
        relation: opposite
        word: waterline
        cite: "W. L. Gore & Associates (2022, September). Culture press kit."
        url: https://kr.gore.com/system/files/2022-10/Gore-Culture-Press-Kit-English-September2022.pdf
        quote: "Waterline: We are all shareholders, and we will consult with the appropriate Associates before taking an action that could cause serious damage to the long-term success or reputation of the enterprise."
        quote_from: primary
        verified: 2026-12-02
        note: Gore's test is severity of damage and its consultation goes to peers; secondary accounts put the danger below the line.
      - formal: One-way door (Type 1 decision)
        relation: narrower
        cite: "Bezos, J. (2016). 2015 Letter to Shareholders. Amazon.com, Inc."
        url: https://s2.q4cdn.com/299287126/files/doc_financials/annual/2015-Letter-to-Shareholders.PDF
        quote: "Some decisions are consequential and irreversible or nearly irreversible – one-way doors – and these decisions must be made methodically, carefully, slowly, with great deliberation and consultation."
        quote_from: primary
        verified: 2026-12-02
        note: Covers the reversal-cost half of the line, one item under it.
```

`frontmatter-schema.yaml` gains a `sources_sidecar` block with these fields, as it holds `provenance_sidecar` and `locale_stub`.

### 3. Reading the sidecar

`ways lookup sources <id>` prints a way's concepts as JSON in the lookup contract's envelope. The `ways` MCP module serves it as `ways_sources`, beside `ways_search`, `ways_read` and `ways_neighbors`. It takes the way id that `ways_search` returns. The id `core` is reserved for `hooks/ways/core.md`, which no search returns, so `ways_sources core` reads `hooks/ways/core.sources.yaml`. It returns the concepts with no way body, each `record` resolved to an absolute path or left as its URL. A way with no sidecar returns an empty list.

It reuses two helpers from the pull path in `tools/ways-cli/src/cmd/show/pull.rs`: `check_id`, which refuses an id that could climb out of a root, and `inside_a_root`, which confines the resolved file to the ways roots. It does not go through `resolve` or `read`: `resolve` refuses a disabled way, and `read` logs a refused pull with `log_discarded`. `ways_sources` serves a disabled way's sources, because it delivers no guidance, and writes no event or fire record. It does not call `ensure_enabled` either. In a project with ways switched off, `ways_search` and `ways_read` refuse, and sources stay readable, because reading sources injects nothing.

> Edited 2026-12-03 after the review of PR 1427: the reserved `core` id, the named helpers and the switched-off case are new. It read: "It takes the way id that `ways_search` returns, validates it and confines it to the ways roots as `ways_read` does, and returns the concepts with no way body."

A `ways_sources` call stamps no disclosure, writes no pull decision record and starts no refire window. If it did, reading a way's sources would hold the way's guidance back from the next matching prompt. Today the stamp comes only from the PostToolUse entry in `settings.json` whose matcher is `mcp__agent-ways__ways_read`, which runs `check-pull.sh` and `ways hook pull`. The MCP server stamps nothing. So the requirement has two parts:

- `ways lookup sources` calls no stamping code.
- The PostToolUse matcher stays the exact name `mcp__agent-ways__ways_read`. A matcher widened to cover the module's tools, such as a pattern over `ways_`, would stamp a sources read as a disclosure.

A test holds both: after a sources call the agent's disclosure state for the way is unchanged, and the shipped matcher does not match `mcp__agent-ways__ways_sources`.

The tool's description names no author, source or term. An MCP tool's description reaches every session that lists the tool, so it says only that the tool returns the established names and sources recorded for a way's terms.

The figure below shows the read paths: what a session receives without asking, what `ways_read` returns and stamps, and what `ways_sources` and the governance tools read.

![Read paths from the way directory. A prompt or tool call passes through the scan hooks, which inject the way body with frontmatter stripped and stamp the disclosure; no sidecar is read. ways_read returns the same body, and the PostToolUse hook on ways_read stamps it. ways_sources reads the sources sidecar, returns its concepts and stamps nothing; no hook matches it. ways-audit and ways author lint read only provenance.yaml for governance. ways author lint also validates the sources sidecar's structure.](figures/ADR-616-read-paths.svg)

### 4. Validation now, the collision lint later

`ways author lint` validates each `*.sources.yaml` in the same change that adds the format: it parses as a mapping with a `concepts` list, each required field is present, `relation` and `quote_from` hold allowed values, `verified` is a date, an `opposite` name has a `word`, `record` is a URL or resolves to a file from the ways root, and a way file of the same name sits beside the sidecar, as `core.md` sits beside `core.sources.yaml` at the root. A defect is an error, as for `provenance.yaml`. (Edited 2026-12-03 after the review of PR 1427; it read: "`record` names a file in the repository, and a way file of the same name sits beside it".)

The collision lint is a follow-up. It would warn when any way body uses the `word` of an `opposite` name, as a whole word and case-insensitively (Edited 2026-12-03 after the review of PR 1427; it read: "when a way body uses a term that its own sidecar marks `opposite`"). It waits for three reasons. No sidecar exists yet, so the rule has no positive control in the real corpus until the first entries land. A string match cannot tell word senses apart: `integration.md` uses seam both for the patch join and in a sense close to Feathers', so the rule needs a run over populated sidecars before its strength is set. And which collision fixes land is a separate call, so a lint added first would warn on words the operator has not yet decided to change. The follow-up adds the rule with a planted-defect test.

A sidecar describes the corpus as it is now. A name marked `opposite` records a collision in a word a way body still uses. When no way body uses its `word` any more, the name is removed in the same change, and the history stays in the record the entry named, in this ADR, and in git. A guard against bringing a retired word back is not a sources entry: if the collision lint is built, it gets its own list of words to avoid, designed with the lint.

> 2026-12-03: settled by the operator's answer to the keep-collisions probe: remove a collision entry once the way no longer uses the word, because it is then no longer current. The agent's lean had been to keep the entry as history for a later lint. It conceded that the lint does not exist, that the ledger, this record and git already hold the history, and that a guard against reintroduction is a separate list designed with the lint. Edited 2026-12-03 after the review of PR 1427: the rule keys on `word`. It read: "An entry marked `opposite` records a collision in a word the way still uses. When the way stops using the word, the entry is removed in the same change".

### 5. Governance stays as it is

`provenance.yaml` keeps its schema and readers. `ways-audit` and the provenance check in `ways author lint` find the sidecar by its exact name, so a sources sidecar is invisible to both. Their counts of ways with and without provenance do not change when a sources sidecar is added.

### 6. What this does not decide

- Which ways get sidecars beyond the first. The implementing change seeds `gates.sources.yaml` with the ambient concept from the ledger, so the format, the tool and the lint run against a real sidecar. Populating the rest of the corpus is separate work.
- Way text that already breaks item 1 is brought into line when this record is implemented. `attention.md` gives regression test selection, and presubmit and postsubmit testing, as the established names of its two passes. The parallel ways change on the branch `ways/gates-volume-terms` removes those lines in the same release batch as this record's implementation. Other text found breaking item 1 is fixed in the change that finds it.
- Which collision fixes land. Each is a change to way text, and the waterline's is the operator's call.
- Whether any formal name enters a way body. That needs a probe showing it helps (item 1).
- A search of every sidecar by term. `ways_sources` takes a way id; a term search can follow if people asking where a rule comes from need it.
- The ADR way's text. Its rule on citing records covers ADR numbers; teaching it that an ADR cites outside literature in its References section (item 1) is a follow-up change to that way.

> Edited 2026-12-03 after the review of PR 1427: the seeded `gates.sources.yaml` and the bullet on existing text are new. The first bullet read: "Which ways get sidecars, and when. Populating them across the corpus is separate work."

## Consequences

### Positive

- Injected way text stays as plain as it is today, and no hook path can carry a source into a session.
- While a way uses a colliding word, the collision is recorded beside the way that defines the term, with the quote that shows it.
- A person asking where a rule comes from gets the source, the quote and how well it fits, with a date.
- Governance coverage reports stay accurate, because sources never count as compliance claims.
- Editing sources does not mark the matching corpus stale.

### Negative

- A way's directory can hold three sidecar files: `<way>.golden.jsonl` and `<way>.sources.yaml`, named after the way file, and `provenance.yaml`, named for the directory. Renaming a way file renames the first two. Moving the directory moves all three, and `provenance.yaml` never needs renaming.
- A concept used by several ways is visible from the defining way's sidecar only. A reader starting from another way finds it through the defining way.
- The read tool and its non-stamping requirement are code to maintain, and a future edit to the PostToolUse matcher can break the requirement. The test is the guard.
- Entries go stale as URLs move. The Gore page first cited already returns Page Not Found. Each entry's `verified` date shows when it was last checked.

### Neutral

- `ways-mcp` and `ways` update together for the new verb, as the lookup contract already requires.
- The ledger in `docs/research/term-sources/` stays the human-readable record of the source check, with its verdicts and its list of what was not verified. The sidecars hold the per-way result.

## Alternatives Considered

**A `sources:` block in `provenance.yaml`.** One sidecar per way, and the governance tooling already loads it. Rejected because no way the collision rows name has a `provenance.yaml`. A sources-only file there fails `ways author lint` (neither policy nor controls), fails `ways-audit lint` (no controls listed), and counts as a governed way in the coverage report, removing it from the gap list. Avoiding that means teaching three readers that a provenance sidecar may hold no claim, and the file's single `verified:` date would then mean two things. Compliance claims and literature sources answer to different readers, which is the split ADR-110 made.

**Fields in the way's frontmatter.** The fire path strips frontmatter, so sources there would not be injected. Rejected for the reasons ADR-110 moved provenance out: frontmatter holds what the matching pipeline reads, the authoring rule keeps every value on one line, and lint flags an unknown top-level field unless it is an `x-` field. An edit to a source would also touch the `.md` file, which marks the matching corpus stale for rebuild over a change that does not affect matching. An author editing a way reads the whole file, so the sources would sit in that session's context on every edit.

**One corpus-wide sources file.** Each concept once, and a left fan of several plain terms across several ways shown in one place. Rejected because its way paths go stale when ways move, which happens often, it becomes one file that every change contends for, and it does not serve user and project ways roots. A per-way file moves with its way and works in every root.

**Citations in the way body.** Traceable at the point of use. Rejected by item 1 and the reasoning in Context: a citation in injected text steers the model toward the source.

**No literature link at all.** Simplest. Rejected because collisions then go unchecked, and the source check found two, with a misnamed practice and a word that covers two cases.

## References

Each entry gives the source, whether the ledger read the defining text itself (primary) or only a summary of it (secondary), and what this record takes from it.

- Term sources ledger (2026-12-02). *Term sources: established names for coined terms in ways*. agent-ways research record, `docs/research/term-sources/README.md`, with a skeptic pass the same day. The evidence record behind this decision: the method (a verbatim quote from the defining text, primary or secondary marked, nothing from memory), the finding that most coined terms fit better than the nearest established name, the two collisions, the misnamed practice and the word that covers two cases, the mapping from verdicts to relations, and the rows that seed the first sidecars.
- W. L. Gore & Associates (2022, September). *Culture press kit*. <https://kr.gore.com/system/files/2022-10/Gore-Culture-Press-Kit-English-September2022.pdf>. Primary for the waterline commitment; the below-the-line direction comes from secondary accounts (Wikipedia and a Gore case study), since Gore's current pages do not state it. This record takes the collision example: Gore's test is severity of damage and its consultation goes to peers, so a reader who knows Gore reads the corpus's waterline backwards. No way cites Gore, and this record adds no citation to any way.
- Bezos, J. (2016). *2015 Letter to Shareholders*. Amazon.com, Inc. <https://s2.q4cdn.com/299287126/files/doc_financials/annual/2015-Letter-to-Shareholders.PDF>. Primary. This record takes the one-way door as the example of a narrower name: it covers the reversal-cost half of the waterline, one item under the line.
- Feathers, M. (2004). *Working Effectively with Legacy Code*, section "Seams". Prentice Hall. Publisher excerpt: <https://www.informit.com/articles/article.aspx?p=359417&seqNum=2>. Primary. This record takes the definition of a seam as a place to alter behaviour without editing there, which makes the corpus's patch-join sense a collision, and the observation that one way file uses the word in both senses, which is why the collision lint waits for populated sidecars.
- Nickerson, R. S. (1998). Confirmation bias: A ubiquitous phenomenon in many guises. *Review of General Psychology*, 2(2), 175–220. <https://pages.ucsd.edu/~cmckenzie/nickersonConfirmationBias.pdf>. Primary. This record takes confirmation bias as the example of a same relation: "partial to … a hypothesis in hand" and "unwitting" match the line in `core.md` about inputs that match where the agent was heading.
- Rothermel, G., & Harrold, M. J. (1997). A safe, efficient regression test selection technique. *ACM Transactions on Software Engineering and Methodology*, 6(2), 173–210. <https://www.cs.purdue.edu/homes/xyzhang/spring07/Papers/p173-rothermel.pdf>. Primary. This record takes retest-all as the example of a narrower name for the ambient pass: it reruns every test on one modified program, where the ambient pass runs every gate once on the combined tree.
- Tannenbaum, R. (2020). Continuous Integration. In T. Winters, T. Manshreck, & H. Wright (Eds.), *Software Engineering at Google*, ch. 23. O'Reilly. <https://abseil.io/resources/swe-book/html/ch23.html>. Primary. This record takes presubmit, a fixed fast subset of tests run before a change is submitted, as the example of a name that points to another concept than the ambient pass, and post-submit, which runs the affected tests after a change lands, as a related name.
