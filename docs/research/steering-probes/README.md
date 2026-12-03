# Steering probes: do the ways fire on the operator's corrections?

A probe, run 2026-12-03, of one question. In one long-running project, the operator kept typing corrections that existing ways already cover: requests to lay decisions out as an interview, complaints about prose, "run it yourself, you have permission", and complaints about too many test and review runs. Do those ways fail to fire on the operator's phrasing, or do they fire and fail to land? This probe measures the firing half.

## Answer

- **Interview requests (theme a): matching mostly works.** The current matcher fires `meta/choices/interview` on 17 of 25 requests, and `interview` or `meta/choices` on 19 of 25. The misses are requests inside a long reply that answers several numbered items, and requests that name the format (for, against, lean, defense) or "the choices" without the word "interview". In the live sessions the way had already been shown earlier in the same session before 11 of the 18 requests made after it existed. The operator's request is itself the sign of the miss: the agent should have laid the decisions out that way before being asked. This theme points to delivery, not matching.
- **Prose complaints (theme b): the prompt lane misses, but the way was delivered anyway.** `writing/plain` fires on 2 of 25 complaints and `meta/trust/prose` on 1; on 15 of 25 nothing fires at all. In the live sessions, `writing/plain` had been shown to the main agent earlier in the same session before 17 of the 19 complaints made after it existed, mostly when the agent edited a markdown file or ran a command. The way reached the agent and the agent still wrote the prose the operator corrected. The body, as the probe found it, lacked rules for the specific faults the operator named; this branch merges them. This theme points to content and delivery more than matching.
- **"Run it yourself" (theme c): `meta/trust/autonomy` never fires, and its body does not cover the case.** It fires on 0 of 27 messages, ranked about 145th of the ways in the median; nothing at all fires on 23 of 27. Its body is about trust earned across sessions and says nothing about acting on a permission the operator has just granted. The way that does say "run it yourself first", `code/testing/evaluation/handoff`, had been shown earlier in the same session before 26 of the 27 messages.
- **Too many test and review runs (theme d): the target ways barely fire.** `code/testing/gates/attention` fires on 0 of 14, `meta/subagents/lead` on 2 of 14. The operator's words (slow gates, be selective, a full review per worktree, churning on evaluation) pull the evaluative ways (`evaluative/agent-eval`, `evaluative/ablation/rounds`) and `delivery/merge` instead. All 14 messages predate both target ways, which were written on 2026-11-27, so they measure whether the new ways would catch this phrasing now. The parent ways `code/testing/gates` and `code/testing/evaluation`, whose bodies already say to size re-reviews to the fix and defer breadth to integration, had been shown in every one of these sessions before the complaint.
- **Vocabulary alone moves ranks more than fires.** On the late-interaction path a way must also pass body confirmation, so a way whose body does not talk about the operator's complaint stays out even when its alias ranks first. The changes this branch makes raise `interview` from 17 to 21 of 25, `autonomy` from 0 to 9 of 27, `attention` from 0 to 3 of 14 and `writing/plain` from 2 to 4 of 25. None of them makes a target way fire on the near-miss prompts. On the shipped probes the only change is one more `interview` row passing.

## What changed and why

The same branch merges new body rules for `code/testing/gates/attention` (late evals, timing precision, the operator's look as a check, the backlog cost of verifying each branch deeply) and a "plain without going flat" section for `writing/plain` (double negatives, an "it" with no clear referent, "no X and no Y"). Those bodies did not move the fire rate on their own. The baseline below is that merged tree with no matching changes; the final is the tree this branch commits.

| Way | Change kept | Why | Theme fires, base → final | Golden prompts, base → final (calibrated score) |
|---|---|---|---|---|
| `meta/choices/interview` | Description adds laying out pending decisions with the case for and against, a lean and its defense. Vocabulary adds `interviewing defense pros cons recommendation arguments reasons pending decisions to decide go over the choices lay out` | The misses named the format or "the choices" without the word "interview" | 17/25 → 21/25 (with `meta/choices`: 19 → 22) | direct 0.970 → 0.984; situational 0.373 → 0.530, now fires |
| `meta/trust/autonomy` | Body section: run a granted step and show its result instead of handing the command back. Strict pattern on `you have my permission`, `no need to ask`, `run it yourself`, `without asking me`, `sudo is cached` or `passwordless`. Description clause naming a grant for one piece of work, and the matching vocabulary | The way never fired and its body did not cover a grant. The pattern alone gives 8/27; the description and vocabulary add one more and make the situational golden fire | 0/27 → 9/27 | direct 0.877 → 0.751, still fires; situational 0.177 → 0.541, now fires |
| `code/testing/gates/attention` | Vocabulary adds `slow gates take too long selective picky when to run verification sweep each worktree per branch full review per worktree evaluation churn endless review cycles too many test runs` | The operator's words pulled evaluative ways instead. Adding the description clause too reached 4/14 but lowered the direct golden to 0.991, so only the vocabulary is kept | 0/14 → 3/14 (with `lead`: 2 → 3) | direct 0.997 → 0.996; situational 0.585 → 0.720 |
| `writing/plain` | Pattern adds `\bobtuse(ly)?\b\|\bdouble negatives?\b\|\bhard to (parse\|unpack)\b` | A keyword hit is the only change that moved complaints; a description clause raised the golden scores but no complaint | 2/25 → 4/25 | unchanged: direct 0.985, situational 0.810 |
| `meta/subagents/lead` | None | The theme belongs to `attention` | 2/14 → 2/14 | not measured |

`meta/trust/prose` is unchanged at 1/25: its vocabulary change measured no gain. The final tree passes 150 of 199 rows of `tests/probes/tree-sample.tsv` (149 at base; the extra row is an `interview` situational prompt) and fires nothing on `tests/probes/unrelated-golden-none.tsv`. On the 20 near-miss prompts the target ways fire exactly where they fired at base: `interview` on the job-interview prompt and `attention` on the changelog prompt, both before any change.

## Data

The data holds private session text. It stays at `~/.local/state/agent-ways/probes/steering/` on the machine that ran the probe, mode 0700, and is never committed. That directory also holds the scripts, the scratch corpora and the per-message results.

| Set | Size | What it is |
|---|---|---|
| Operator messages | 2,425 | Every message the operator typed in the project's top-level session transcripts from 2026-10-26 to 2026-12-03 |
| Labelled | 91 | Messages picked for the four themes: a 25, b 25, c 27, d 14 |
| Live events | 32,704 | Events from the agent-ways event log for this project that name a target way, or start a session (43 sessions) |
| Near-miss prompts | 20 | Five invented prompts per changed way that share its words in another sense |

A message counts as typed by the operator when its record has `origin.kind` `human`, or, with no `origin`, a `promptSource` of `typed` or `queued`. Meta records, compaction summaries, sidechains, tool results and subagent transcripts are left out. `<system-reminder>`, `<command-*>`, `<local-command-*>` and `<bash-*>` blocks are stripped. Theme labels were assigned by one model after a keyword prefilter, reading each candidate.

Theme d has only 14 messages because the operator raised it less often. Theme b mixes two kinds of complaint: dense, obtuse or oddly phrased text (23 of them), and the opposite (2): plain writing pushed so far it read as unnatural, and a message that did not need to be so terse.

## Method

- **Scoring.** Each labelled message was run through `ways author probe`, the real prompt scan the hooks run (alias rank, eligibility, admission, body confirmation, the firing gate), once per target way. Each probe is a fresh session with the relevance judge off and no refire state. The corpus was built from this commit's `hooks/ways` with `ways corpus --ways-dir hooks/ways --output <dir>`, and the project directory was passed for `when:` preconditions. `ways author match` was tried first, but it scores only the installed corpus and cannot point at a scratch copy, so the probe was used for every message. Messages of one sentence take the single-vector path, where the score is the calibrated probability; longer ones take the late-interaction path, where the score is the summed share.
- **Targets.** (a) `meta/choices/interview`, `meta/choices`; (b) `writing/plain`, `meta/trust/prose`; (c) `meta/trust/autonomy`; (d) `code/testing/gates/attention`, `meta/subagents/lead`.
- **Live comparison.** Each labelled message was joined to the event log by session, main agent, and a window from 5 s before to 45 s after the message, to see what the hooks did on that prompt at the time. Each message was also checked for whether the target way, or a sibling that carries the same instruction, had been shown to the main agent earlier in the same session on any lane.
- **Proposals.** The changes were applied to scratch copies of the corpus, the corpus rebuilt, and the same probes re-run, in four rounds. Round 1 appended description and vocabulary to every target that missed. Round 2 tried a shorter description and a keyword pattern instead. Round 3 made the `autonomy` pattern strict. Round 4 added one body passage on top of the best earlier round. Each round was also checked against the near-miss prompts (`--unrelated`), the shipped `tests/probes/tree-sample.tsv` (199 rows) and `tests/probes/unrelated-golden-none.tsv` (15 rows). Every changed way passed `ways author lint`.

## Results

**Fire rate before any change** (main at commit 9f09a1ac; probe: fresh session, judge off)

| Theme | Target way | Fires | Median rank | What fired on the misses |
|---|---|---|---|---|
| a interview | `meta/choices/interview` | 17/25 (68%) | 1 | `meta/choices` 8, `documentation/adr-context` 7, `research/sweep` 6 |
| a interview | `meta/choices` | 8/25 (32%) | 7.5 | |
| a interview | either | 19/25 (76%) | | |
| b prose | `writing/plain` | 2/25 (8%) | 5.5 | nothing on 15; `documentation/instruction-files` 2 |
| b prose | `meta/trust/prose` | 1/25 (4%) | 13 | |
| c permission | `meta/trust/autonomy` | 0/27 (0%) | 145 | nothing on 23; `environment/ssh` 2 |
| d test runs | `code/testing/gates/attention` | 0/14 (0%) | 12 | `delivery/merge` 3, `evaluative/agent-eval` 3, `evaluative/ablation/rounds` 3 |
| d test runs | `meta/subagents/lead` | 2/14 (14%) | 12 | |

On the late-interaction path, most misses in themes b and d were "not admitted": the way's best chunk cosine was about 0.2 to 0.46, below the 0.50 peak gate, and its share was below 0.15.

**What happened live** (prompt lane, main agent, at the time of the message)

| Target way | Shown on the prompt | Held back | Shown earlier in the session, before the message |
|---|---|---|---|
| `meta/choices/interview` | 6/25 | 2 by refire, 2 by the context cap | 11 of 18 sent after the way existed |
| `meta/choices` | 5/25 | 1 by the judge, 1 by the context cap | 10/25 |
| `writing/plain` | 1/25 | 1 by refire, 1 by the context cap | 17 of 19 sent after the way existed |
| `meta/trust/prose` | 1/25 | | 11/25 |
| `writing/register` | 1/25 | 2 by the context cap | 21/25 |
| `meta/trust/autonomy` | 0/27 | | 8/27 |
| `code/testing/evaluation/handoff` | not a target | | 26/27 |
| `code/testing/gates/attention` | 0/14 | | 0/14 (the way did not exist yet) |
| `meta/subagents/lead` | 0/14 | | 0/14 (the way did not exist yet) |
| `code/testing/gates` | not a target | | 14/14 |

In the live sessions `writing/plain` was shown 1,787 times: 196 times to the main agent across 27 sessions, and 1,591 times to subagents, mostly through the `.md` file trigger and through commands. The relevance judge ran in enforce mode throughout.

## Rounds measured before the merge

These rounds ran on scratch copies of the tree before the new `attention` and `plain` bodies were merged, and chose what the section above applies. Rates are fires on the labelled messages.

| Way | Change | Before | After |
|---|---|---|---|
| `meta/choices/interview` | Description: add "or laying out pending decisions for the operator with the case for, the case against, a lean and its defense". Vocabulary: add `interviewing defense pros cons recommendation arguments reasons pending decisions to decide go over the choices lay out` | 17/25 | 21/25 (either way 22/25) |
| `writing/plain`, round 1 | Description clause on rewording obtuse or dense text, plus 20 vocabulary terms for the operator's words (obtuse, dense, hard to parse, phrasing, double negative, unclear referent, UI strings) | 2/25 | 1/25 |
| `writing/plain`, round 2 | Description: add only "and rewording a passage the reader found obtuse, dense or hard to parse". Pattern: add `\bobtuse(ly)?\b\|\bdouble negatives?\b\|\bhard to (parse\|unpack)\b` | 2/25 | 4/25 |
| `writing/plain`, round 4 | Round 2 plus a rule 8 in the body on double negatives, an "it" without a clear referent, and phrasing nobody would say | 2/25 | 4/25 |
| `meta/trust/prose` | Vocabulary: add `obtuse dense flat repetitive monotone stilted unnatural cadence hard to read` | 1/25 | 1/25 |
| `meta/trust/autonomy`, round 1 | Description: add "and a grant for one piece of work, such as you have my permission, run it yourself, or go ahead without asking". Vocabulary: add `permission you have my permission run it yourself go ahead feel free without asking no need to ask stop asking you can run sudo passwordless ssh reboot restart launch test machine on your own autonomously while I am away` | 0/27 (median rank 145) | 0/27 (median rank 11) |
| `meta/trust/autonomy`, round 2 | Round 1 plus `pattern: \byou have my permission\b\|\bno need to ask\b\|\brun it yourself\b\|\bwithout asking me\b\|\bsudo is (cached\|password ?less)\b` | 0/27 | 2/27 |
| `meta/trust/autonomy`, round 3 | Round 2 with `pattern_strict: true` | 0/27 | 8/27 |
| `meta/trust/autonomy`, round 4 | Round 3 plus a body section: when the operator grants a step (permission, sudo cached, may restart or ssh into a test machine), run it rather than hand it back or ask again | 0/27 | 9/27 |
| `code/testing/gates/attention`, round 1 | Description: add "the operator finds that gates, test runs or reviews run too often or take too long". Vocabulary: add `slow gates take too long selective picky when to run verification sweep each worktree per branch full review per worktree evaluation churn endless review cycles too many test runs` | 0/14 | 3/14 |
| `code/testing/gates/attention`, round 4 | Round 1 plus a body section: a slow gate runs selectively, focal gates on the branch and the slow full pass once at integration; when the operator says the gates are slow, cut the runs to that set | 0/14 | 5/14 |
| `meta/subagents/lead` | None proposed: the theme belongs to `attention` | 2/14 | 2/14 |

Round 1 for `writing/plain` lowered its rate: appending 20 terms spread the alias and dropped the peak cosines on the late path. Round 1 for `autonomy` and `attention` moved several messages to rank 1 that then failed body confirmation (0.16 to 0.30 against a 0.35 gate); the body passage in round 4 is what let some of them through.

**Near misses.** Twenty prompts, five per changed way, used the same words in another sense: restarting a web server, ssh keys for a git host, a pacman keyring error, an admin permission check, launching a dev server; dense font rendering, parsing a compiler error, a double negative number in a config parser, a loop variable named `it`, a scaling seam in an image; a job interview, a benchmark table, a game's defense tower, the pros of an upgrade in a changelog, a shopping list; a slow page load, a slow build, a security review, a unit test, a new worktree. No round made a target way fire on any of them. Two fired before any change and still do: `interview` on the job interview prompt, and `attention` on the changelog prompt. On the shipped probes, `tree-sample.tsv` passed 149 of 199 before and after every round except round 1, where one more `interview` row passed (150 of 199), and `unrelated-golden-none.tsv` fired nothing in any round.

## Where matching is not the problem

- **Theme a.** The way fires on most requests and was already in context before most of them, sometimes still inside its refire window. The request comes after the agent presented decisions some other way, so a prompt-lane fire on the request is too late. The fix lies in when the way reaches the agent (when it is about to present decisions), or in what the body asks of the agent by default.
- **Theme b.** `writing/plain` reached the main agent before nearly every complaint, and most of its showings (1,591 of 1,787) went to subagents. Its body lacked rules for the faults the operator named most: double negatives, an "it" whose referent is elsewhere, cadences such as "no x and no y", and the opposite failure, plain writing pushed so far it reads flat and unnatural. The "plain without going flat" section merged on this branch adds them. Several complaints were about strings in source code, where the `\.md$` file trigger does not fire.
- **Theme c.** The instruction the operator kept giving lives in `code/testing/evaluation/handoff`, which was shown before 26 of 27 messages. Many of the messages also carry little for a matcher: "sudo is cached" or "you can restart the test laptop" restate a standing grant rather than describe a task. A standing grant written into the project's instruction file may serve better than a way. This branch also gives `autonomy` a body section and a strict pattern for the grant phrases.
- **Theme d.** `code/testing/gates` and `code/testing/evaluation` were shown before every complaint; their bodies already defer breadth to integration. `attention` and `lead` came after these messages and now carry that rule, but they would fire on only some of this phrasing even with the proposed changes.

## What this probe did not measure

- The relevance judge. Probes run with the judge off. Live, on all lanes in this project, the judge blocked 35 of 51 `interview` candidates it judged and 14 of 15 `autonomy` candidates, so a matcher fire is not a delivered way. The strict `autonomy` pattern in round 3 would still pass through the judge.
- Refire and the context cap. Each probe is a fresh session; live, nine target-way matches on these prompts were held back by refire or by the per-prompt context cap.
- Parent boost from an earlier turn. A child way whose parent fired on an earlier prompt gets a lower bar; fresh sessions cannot show it.
- Whether a way that fired changed what the agent did. That is the landing half, and the live table above only shows that the ways were in context.
- Other projects and other operators. All messages come from one project and one operator, and one model assigned the labels.
