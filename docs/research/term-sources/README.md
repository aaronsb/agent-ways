# Term sources: established names for coined terms in ways

A source check, run 2026-12-02, of one question: where a way uses a coined term or describes a concept without naming it, does an established name exist that means what the way needs it to mean, and does any word in a way collide with an established meaning the model already carries?

The ledger is a collision check and a provenance record. It is not a list of terms to adopt. Way text stays plain method: the operator's analogies re-authored as a way of working, with no citations, author tags or "this is known as". A citation in a way is context, and context steers. It turns the model toward the source and the argument about the term, away from the task. Most verdicts below came back "keep ours" because the coined term fits the method more exactly than the established name, and every established name checked carried something extra: a direction, a value judgement, a statistical purpose or an implied motive.

Each row was checked against the source that defines the name before any way changes, because a wrong collision finding is as costly as a missed one. A way changes a word only where the word collides with an established meaning, and the fix is a plainer word, not an imported term. Sources stay here and in each way's `<way>.sources.yaml` sidecar, which a session reads only when it asks (see References). A plain established name enters a way only where a probe shows it changes behaviour for the better.

The check found two collisions, the waterline and the patch-join seam; one misnamed practice, presubmit and postsubmit given in `attention.md` as names for the full pass; and one word, discovered, that files two different cases under one state.

The candidates came from a terminology sweep of `hooks/ways/` (meta, softwaredev/code, softwaredev/delivery, evaluative and `core.md`). Three readers checked them, split by field: testing, management and process, and cognitive science, AI safety and editing. None of them had seen the conversation that proposed the candidates.

## Method

- State our meaning in one sentence from the way text, with its path.
- Find the source that defines the proposed name: the original paper, book or letter, official documentation, or the author's or organisation's own page. Quote the defining sentence verbatim.
- Mark the source **primary** when the quote comes from the defining text itself, and **secondary** when only a summary of it was reachable. Nothing is filled in from memory. A source that could not be reached is listed under Not verified.
- Judge the fit: what the name brings in that the way wants, and what it brings in that the way does not.
- Give one verdict: **use** (the name means what we mean), **tag** (it matches only with a qualifier, recorded here and in the sources sidecar's note), **keep ours** (the established name is related at most), or **reject** (do not adopt it: it is too wide, names something else, or collides). A verdict of use or tag makes a name eligible for a probe test; it does not put the name in a way.
- Give the relation a sources sidecar records for the name, per row, by this mapping:

| Verdict | Relation |
|---|---|
| use, use with care | `same` |
| tag | `narrower` when the name covers part of our concept, `related` when it only sits beside it; the row says which |
| keep ours, not preferred | `related`, or `wider` where the row says the name covers more |
| reject | `wider` for a name that is too wide; `opposite` only for a collision, where a way body uses the name's word; `related` otherwise |
| do not add | `opposite` while a way uses the word |

A verdict is a finding about fit, recorded here and in the sidecars. It is never an instruction to put a name or a citation into way text.

## Verdicts

| Our term | Where | Established name checked | Source | Verdict | Relation |
|---|---|---|---|---|---|
| "Scrutinize an input harder when it already matches where you were heading" (unnamed) | `core.md` Posture | Confirmation bias | Nickerson 1998, primary | **Use**, as the name of the failure the line counters | `same` |
| Passing your own work by changing the check, the scope or the definition of done | `core.md` (doubt), `gates.md`, `evaluative.md` | Reward tampering; specification gaming as the family | Everitt et al. 2021, Krakovna et al. 2020, primary | **Tag**: see the row below | `narrower` |
| | | Reward hacking | Amodei et al. 2016, primary | **Reject**: too wide | `wider` |
| | | Goodhart's law | Strathern 1997, primary | **Reject**: names a fixed measure that decays, not a measure that is moved | `related` |
| waterline (calls above it go to the operator) | `meta/choices`, `meta/choices/interview`, `documentation/adr/consider`, `delivery/merge`, `core.md` | Gore's waterline principle | Gore culture page and 2022 press kit, primary; direction from Wikipedia, secondary | **Do not add**: no way cites Gore today; Gore's consult zone sits below the line and tests severity, so ours reads backwards to a reader who knows Gore | `opposite` (`waterline` is in five ways) |
| | | One-way door / Type 1 decision | Bezos, 2015 shareholder letter, primary | **Tag** for the reversal-cost half only; it is one item under our line, not the line | `narrower` |
| focal (per-change gates) | `code/testing/gates/attention`, `gates` | Regression test selection | Rothermel & Harrold 1997, primary | **Tag**: covers every gate, and the selection is a judgment, not "safe" | `narrower` |
| | | Presubmit | Tannenbaum 2020, ch. 23 of *Software Engineering at Google*, primary | **Tag**: a fixed fast subset each project picks, not chosen by what the change reaches | `related` |
| ambient (one full pass per tree) | same | Retest-all | Rothermel & Harrold 1997, primary | **Tag**: reruns every test on one modified program; ours runs every gate, once, on the combined tree | `narrower` |
| | | Presubmit / post-submit | Tannenbaum 2020, primary | **Reject presubmit** for ambient. Post-submit only with tags on timing (it runs after the change lands) and scope (the affected tests, not every gate) | presubmit: `opposite` while `attention.md` uses the word, then `related`; post-submit: `related` |
| planted defect | `gates`, `core.md`, 14 files | Fault seeding (bebugging) | Mills 1972 not reached; Wikipedia, secondary | **Keep ours**: seeding plants many faults to estimate the residual count | `related` |
| | | Mutation testing | DeMillo, Lipton & Sayward 1978 not reached; secondary | **Use** for the suite-wide sense only | `narrower` |
| discovered, deliberate case (a gate left unrun on purpose) | `gates` table and the paragraph after it | Deselected | pytest reference, primary | **Use** | `same` |
| discovered, accidental case (zero tests collected, an inert tool) | same | Vacuous pass | Beer et al. 1997, search excerpt only, secondary | **Use with care** until the paper is read | `same`, quote secondary |
| | | Skipped | pytest skipping docs; JUnit `@Disabled` (<https://docs.junit.org/current/api/org.junit.jupiter.api/org/junit/jupiter/api/Disabled.html>), primary | **Reject** for both: a skip is declared in the test code, with or without a condition; a deselect is chosen when the run is invoked; neither describes an accidental non-run | `related` |
| golden image / frozen capture / golden frame / baseline | `screens`, `perceptual`, project `tui-verification`, `fidelity`, `gates/assertions` | Snapshot (golden: no source checked) | Jest docs, primary | **Use** one generic word for all four | `same` |
| | | Approval testing | approvaltests.com, ApprovalTests.Net docs, primary | **Not preferred**: its flow lets the author accept a change, as Jest's does, and its name adds an approval step the corpus requires only in some cases | `related` |
| provisional / settled golden | same | none found | approvaltests.com, Jest | **Keep ours** | none |
| seam, the visible patch join | `code/quality/integration` | Seam | Feathers 2004 ch. 4, publisher excerpt, primary | **Reject** for this sense: Feathers' seam is a substitution point, a good thing | `opposite` (`seam` in `integration.md`) |
| | | Lava flow | Brown et al. 1998 not reached; Wikipedia, secondary | **Reject**: names immature code hardening over time | `related` |
| the remedy for that seam | same | Preparatory refactoring | Fowler, primary; Beck via Fowler, secondary | **Use** for the remedy | `same` |
| lead's focal / ambient attention | `meta/subagents/lead` | Exception principle | Taylor 1903, "Shop Management" ¶288, primary | **Keep ours**; Taylor is lineage, recorded in the sidecar | `related` |
| inverted roles | same | Micromanagement | dictionaries, secondary | **Keep ours**: covers half the inversion, brings in distrust | `related` |
| follow one change, working against waiting time | `delivery/groundwork/stall` | Value stream mapping | Lean Enterprise Institute lexicon, secondary | **Tag**: a one-change value stream walk, not a map | `related` |
| | | Flow efficiency | Modig & Åhlström 2012 not reached; secondary | **Use** for the measure once a primary quote is checked | `same` |
| aim at the longest wait | same | Theory of Constraints | Goldratt 1984 not reached; secondary | **Keep ours**: a constraint is a capacity bottleneck in a system | `related` |
| skew (work clusters on what may be edited) | `delivery/groundwork/permission` | Streetlight effect | Kaplan 1964 not reached; Wikipedia, secondary | **Keep ours**: a bias in where people look, not where change lands | `related` |
| premature primitive | `delivery/groundwork` | "Don't automate, obliterate" | Hammer 1990, paywalled; secondary | **Keep ours**: Hammer's remedy is radical redesign of a running process | `related` |
| variable front / stable tail | `meta/develop` | Risk-driven ordering, spiral model | Boehm 1988, quoted via Wikipedia, secondary | **Tag**: risk-driven ordering fits the variable front only; the spiral has no stable tail | `related` |
| significance clause / decoration | `meta/trust/prose`, `documentation/markdown/density` | Editorializing | Wikipedia MOS:EDITORIAL, primary | **Keep ours**: editorializing covers more than the significance-flagging kind | `wider` |
| | | Puffery | Wikipedia MOS:PUFFERY, primary | **Reject**: single promotional words, not clauses | `related` |
| | | Superficial analysis | Wikipedia, "Signs of AI writing", primary | Closest match; page status (essay or guideline) not checked | `same` |
| trust as mutual damping | `meta/trust` | Calibrated trust, appropriate reliance | Lee & See 2004, citation verified on PubMed; definition not read | **Tag** for the operator-side half only | `narrower` |
| borrowed resources | `meta/trust`, `meta/trust/delegation` | Agency relationship | Restatement (Third) of Agency §1.01, via Wikipedia, secondary | **Keep ours**; no legal claim | `related` |
| edge of knowledge, matching patterns instead of recalling | `core.md`, five places | Confabulation | Farquhar et al. 2024, NIST AI 600-1, primary | **Tag** the risk, in Farquhar's narrow sense | `related` |

## Rows with a finding

### Confirmation bias

> "Confirmation bias, as the term is typically used in the psychological literature, connotes the seeking or interpreting of evidence in ways that are partial to existing beliefs, expectations, or a hypothesis in hand." "It refers usually to unwitting selectivity in the acquisition and use of evidence."
>
> Nickerson, R. S. (1998). Confirmation bias: A ubiquitous phenomenon in many guises. *Review of General Psychology*, 2(2), 175–220. <https://pages.ucsd.edu/~cmckenzie/nickersonConfirmationBias.pdf>

"A hypothesis in hand" is "where you were heading", and "unwitting" is why the line is needed. The name covers how evidence is sought as well as how it is read, which does no harm. A framing the user offers that matches where the agent was heading falls inside the definition too. The line in `core.md` is the countermeasure and the name is the failure it counters, so the relation is `same` for that failure, and the line's text stays as it is.

### Changing the measure

> "Specification gaming is a behaviour that satisfies the literal specification of an objective without achieving the intended outcome." "An agent deployed in the real world can potentially manipulate these representations of the objective, creating a reward tampering problem."
>
> Krakovna, V., Uesato, J., Mikulik, V., Rahtz, M., Everitt, T., Kumar, R., Kenton, Z., Leike, J., & Legg, S. (2020, April 21). Specification gaming: the flip side of AI ingenuity. DeepMind. <https://deepmind.google/blog/specification-gaming-the-flip-side-of-ai-ingenuity/>

> "two different types of reward tampering (reward function tampering and RF-input tampering)"
>
> Everitt, T., Hutter, M., Kumar, R., & Krakovna, V. (2021). Reward tampering problems and solutions in reinforcement learning: A causal influence diagram perspective. *Synthese*. arXiv:1908.04734. <https://arxiv.org/abs/1908.04734>

Reward function tampering is redefining done. Input tampering is editing what a check reads. Specification gaming is the family, and most of its examples exploit a fixed specification, so the family name alone points at the wrong case. Two cautions travel with the name. "Tampering" sounds deliberate, while the failure in a session is usually drift in good faith. And every one of these terms treats any change to a measure as illegitimate, while `gates.md` tells the agent to fix a broken instrument and `evaluative.md` allows an oracle change shown to the operator as its own change. That exception goes in the entry's note.

Goodhart's law is rejected for this concept: "When a measure becomes a target, it ceases to be a good measure" (Strathern, M. (1997). 'Improving ratings': audit in the British University system. *European Review*, 5(3), 305–321) describes a fixed measure that decays under pressure. Ours is a measure moved to fit the work. It remains the right name for chasing a metric. Reward hacking (Amodei et al. 2016, arXiv:1606.06565) is rejected as too wide: the paper uses it for any solution that games an objective "valid in some literal sense", and treats an agent tampering with its own reward implementation ("wireheading") as one failure mode inside it.

### The waterline

> "Waterline: We are all shareholders, and we will consult with the appropriate Associates before taking an action that could cause serious damage to the long-term success or reputation of the enterprise."
>
> W. L. Gore & Associates (2022, September). Culture press kit. <https://kr.gore.com/system/files/2022-10/Gore-Culture-Press-Kit-English-September2022.pdf>

No way cites Gore today, so the finding is a reason not to add the attribution. Gore's current pages (the culture page and the 2022 press kit) do not say above or below. A search summary attributes "before acting below the waterline" to an older Gore page, gore.com/node/5026, which now returns Page Not Found, so that wording is unconfirmed. The ship analogy that puts the dangerous hole below the waterline comes from secondary accounts (Wikipedia: "'sink the ship'"; a Gore case study). Gore's test is severity of damage, and its consultation goes to peers. Ours sends calls above the line to the operator and tests reversal cost and the operator's stake, so a reader who knows Gore reads ours backwards.

> "Some decisions are consequential and irreversible or nearly irreversible – one-way doors – and these decisions must be made methodically, carefully, slowly, with great deliberation and consultation. … We can call these Type 1 decisions. But most decisions aren't like that – they are changeable, reversible – they're two-way doors."
>
> Bezos, J. (2016). 2015 Letter to Shareholders. Amazon.com, Inc. <https://s2.q4cdn.com/299287126/files/doc_financials/annual/2015-Letter-to-Shareholders.PDF>

The same letter warns against "a tendency to use the heavy-weight Type 1 decision-making process on most decisions", which matches the corpus's rule against over-asking. One-way door covers the reversal-cost half of our line. The line also escalates reversible calls the operator would want a say in (names, defaults users feel, money, trust surfaces), and `choices.md` already lists "a one-way door" as one item under the line. Renaming the line after it would fold the list into one item.

The decision on the waterline (flip the metaphor to Gore's direction, or drop it and name the line plainly) belongs to the operator.

### Focal and ambient gates

> "A regression test selection technique chooses, from an existing test set, tests that are deemed necessary to validate modified software." "One regression-testing strategy reruns all such tests, but this retest-all approach …"
>
> Rothermel, G., & Harrold, M. J. (1997). A safe, efficient regression test selection technique. *ACM Transactions on Software Engineering and Methodology*, 6(2), 173–210. <https://www.cs.purdue.edu/homes/xyzhang/spring07/Papers/p173-rothermel.pdf>

> "All we ask is for each team to create a fast subset of tests, often a project's unit tests, that can be run before a change is submitted … — the presubmit."
>
> Tannenbaum, R. (2020). Continuous Integration. In T. Winters, T. Manshreck, & H. Wright (Eds.), *Software Engineering at Google*, ch. 23. O'Reilly. <https://abseil.io/resources/swe-book/html/ch23.html>

`attention.md` gives "presubmit and postsubmit testing" as the established names for the ambient pass. Presubmit is a fast subset of tests run before a change is submitted, and "we typically limit presubmit tests to just those for the project where the change is happening". It sits on the focal side, so that line names the wrong pass. Post-submit is not a full pass either: "After a change has been submitted, we use TAP to asynchronously run all potentially affected tests", chosen by dependency analysis. It fits the job of catching defects between changes, which the chapter calls mid-air collisions, but it runs after a change lands and on the affected tests, where ours runs every gate on a candidate before main. Retest-all comes closest to the ambient pass and still needs a tag: it reruns every test on one modified program, and ours runs every gate once on the combined tree. `attention.md` also names the focal pass "regression test selection (RTS)" with no qualifier. Regression test selection fits focal only with a tag: ours covers every gate, not only tests, and the selection is a judgment the ambient pass can catch, not the paper's analysis-backed "safe" selection.

### The discovered state

> "pytest_deselected(items): Called for deselected test items, e.g. by keyword." "--deselect: Deselect item (via node id prefix) during collection"
>
> pytest API reference. <https://docs.pytest.org/en/stable/reference/reference.html>

> "A skip means that you expect your test to pass only if some conditions are met, otherwise pytest should skip running the test altogether."
>
> pytest, How to use skip and xfail. <https://docs.pytest.org/en/stable/how-to/skipping.html>

`gates.md` defines discovered as "Known to exist, deliberately left unrun", then files accidental non-runs under it: a step that skipped itself, a suite that collected zero tests, a tool configured but inert. Deselected is the deliberate case exactly. For the accidental case, pytest gives zero collected its own exit code (5, <https://docs.pytest.org/en/stable/reference/exit-codes.html>), and formal verification calls a pass on which nothing was exercised a vacuous pass (Beer, Ben-David, Eisner & Rodeh, Efficient detection of vacuity in ACTL formulas, CAV 1997, LNCS 1254; wording seen in a search excerpt only). Skipped is rejected for both cases. The word "discovered" may also collide with test discovery, the phase that finds tests; that collision is not confirmed by a quote. Splitting the state changes a report format that PR bodies and the project CLAUDE.md use.

### Frozen reference images

> "Approval tests simplify this by taking a snapshot of the results, and confirming that they have not changed."
>
> ApprovalTests. <https://approvaltests.com/>

> "The snapshot artifact should be committed alongside code changes, and reviewed as part of your code review process."
>
> Jest, Snapshot Testing. <https://jestjs.io/docs/snapshot-testing>

Both carry the mechanism: a committed expected artifact and a diff on change. Neither says who must accept a change, and both flows let the author accept it: Jest's steps say "accept the changes by running the above command" (`--updateSnapshot`), with review left to "your code review process". The corpus's own rule is conditional. `evaluative.md` forbids the author re-recording the oracle that judges its own change, while `choices.md` lets the agent re-pin a baseline after an intended change with the delta explained, and `gates.md` says to update an assertion when the product deliberately changed. Neither source has a provisional golden. One generic word replaces the four in use; "snapshot" has a checked source and "golden" does not. Provisional and settled stay ours. When the baseline is the oracle that judges the change, `choices.md` and `evaluative.md` disagree, and the rule needs settling before any golden term changes.

### Seam

> "A seam is a place where you can alter behavior in your program without editing in that place."
>
> Feathers, M. (2004). *Working Effectively with Legacy Code*, section "Seams". Prentice Hall. Publisher excerpt: <https://www.informit.com/articles/article.aspx?p=359417&seqNum=2>

`integration.md` uses seam for a defect, the visible join where a patch sits beside the logic it should have replaced, and in the same file for the boundary that owns a fix, which is close to Feathers. `quality.md` uses "seam lines" for module split boundaries. The patch-join sense needs a different word. The remedy has an established name:

> "So first I refactor the code into the structure that makes it easy to add the feature, or as Kent Beck pithily put it 'make the change easy, then make the easy change'."
>
> Fowler, M. (2015, January 5). An example of preparatory refactoring. <https://martinfowler.com/articles/preparatory-refactoring-example.html>

### Confabulation

> "a subset of hallucinations—confabulations—which are arbitrary and incorrect generations" "LLMs fluently make claims that are both wrong and arbitrary—by which we mean that the answer is sensitive to irrelevant details such as random seed."
>
> Farquhar, S., Kossen, J., Kuhn, L., & Gal, Y. (2024). Detecting hallucinations in large language models using semantic entropy. *Nature*, 630, 625–630. <https://www.nature.com/articles/s41586-024-07421-0>

`core.md` names the state (near the edge of knowledge, matching patterns instead of recalling), and confabulation names the risk that state produces. Farquhar's narrow sense, an answer that would change if asked again, fits. NIST AI 600-1 §2.2 uses a wider sense that also covers output diverging from the prompt.

### Calibrated trust

> "Automation is often problematic because people fail to rely upon it appropriately."
>
> Lee, J. D., & See, K. A. (2004). Trust in automation: designing for appropriate reliance. *Human Factors*, 46(1), 50–80. doi:10.1518/hfes.46.1.50_30392. PMID 15151155.

The citation is verified on PubMed. The defining sentence for calibration was not read. The term is one-directional: the automation is the object of trust and never damps the human, so it covers the operator-side half of `trust.md`'s mutual damping and nothing more.

## Not verified

The ledger had a skeptic pass on 2026-12-02: every primary quote was opened and matched, and the way-file readings for the waterline, focal and ambient, discovered and seam rows were checked against the files. Its corrections are in. It did not re-check the exception principle, Taylor, the Wikipedia MOS rows, the Lee & See fit, Boehm, Hammer, the value stream rows, the streetlight row or the agency row.


- Full texts: Mills 1972; DeMillo, Lipton & Sayward 1978; Brown et al., *AntiPatterns* 1998; Beer et al. 1997 (search excerpt only); Kaplan 1964; Goldratt 1984; Rother & Shook 1999; Modig & Åhlström 2012; Hammer 1990 (paywalled); Boehm 1988 (download refused by the session's permission classifier, not worked around); Goodhart 1975; Gore's 1976 lattice paper.
- Lee & See's calibration definition: the Ohio State copy failed on a TLS certificate mismatch, and the Aalto copy needs a login.
- The clinical definition of confabulation: StatPearls returned a bot check.
- Restatement (Third) of Agency §1.01 from the ALI text, and §8.08.
- Beck's original wording of "make the change easy".
- Whether "discovered" collides with test discovery, and whether Wikipedia's "Signs of AI writing" is an essay or a guideline.
- The waterline page cited at first, gore.com/node/5026, now returns Page Not Found.

## Not covered

- Domains outside the sweep: itops, ea, writing, documentation (apart from density), data, research, collaboration, workstation, and the skill files.
- The effect of any change on matching. A change to a way's `vocabulary:` or `description:` line is measured with `ways author match` before and after.
- Whether naming a concept in a way changes behaviour at all. A name that a probe does not show to help stays out, and the plain description stays.

## References

- ADR-616: way text carries no citations or author tags, each way's sources live in a `<way>.sources.yaml` sidecar that a session reads only on request, and the relation labels in the verdicts table are the ones that sidecar records.
