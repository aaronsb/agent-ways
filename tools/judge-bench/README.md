# judge-bench

judge-bench measures the relevance judge's latency, parse rate, tokens and cost on requests the live gate actually sent (#1420). The gate keeps no copy of the text it sent, so `select` rebuilds each sampled request from its decision record and the agent's transcript, with the gate's own prompt builder (`ways_agent_core::judge`), and keeps a rebuild only when the request the live engine sent, counted on the recorded model, has exactly the live call's input tokens. The key engine's two shapes, structured output and the forced tool, are both tried, and the one that matches is kept with the request. `run` sends every request through every arm, and `report` summarizes the results. The arms and the selection rule are documented at the top of `src/arms.rs` and `src/select.rs`.

The claude-code arms run in the mod under `mod/`, which `run` starts with `claude -p --plugin-dir mod "/judge-bench <job>"`. The key arms read the Anthropic key from the agent-ways key store and never print it.

The run directory holds transcript text. Keep it under `~/.cache/judge-bench/` and out of the repository: `select`, `run`, `labels` and `summarize` refuse a directory inside a git work tree.

## Commands

```bash
export CARGO_TARGET_DIR=$HOME/.cache/judge-bench-target
cargo build --manifest-path tools/Cargo.toml -p judge-bench
B=$CARGO_TARGET_DIR/debug/judge-bench
RUN=$HOME/.cache/judge-bench/<run-id>

$B ping                      # one call per key-engine model
$B select --out $RUN         # requests.jsonl, selection.tsv, skipped.tsv, strata.tsv
$B run --dir $RUN --mod tools/judge-bench/mod --chunk 20 --gap-ms 300
$B report --dir $RUN         # prints the tables and writes report.md
$B labels --dir $RUN         # labels.md, labels.answers.txt, labels.key.jsonl, labels.strata.json
$B score --dir $RUN --labels $RUN/labels.answers.txt --split dev --misses I6   # dev, test or all
$B summarize --dirs $RUN,$CONTROL                                  # I5's way summaries (Opus 5.5)
$B show --dir $RUN --arm I3 --id <scan_id>                         # the request a key arm sends
$B select --out $CONTROL --ids $CONTROL/ids.txt                    # rebuild listed scans, any date
$B verdicts --dir $CONTROL --arms A,D2,I1,I2,I3                    # P(yes) per candidate beside the live one
```

The input variants I1–I3 (`src/variants.rs`) send D2's request with the question rearranged around the call, an effect line from the command describer (`src/effect.rs`), and wider context. `select` records the parts they read beside each rebuilt request.

`labels` builds the operator's labelling set: every candidate on which arms A, C, D2 and E2 disagree at threshold 0.3, plus 40 on which they agree. `score` reads one `<item> y|n|?` line per item and prints each arm's precision, misfires per 100 candidates, true-negative rate and recall, each with a 95% bootstrap interval that resamples whole ways within each label stratum. It weights each item by the inverse of its chance of being labelled: the label stratum's size over the items labelled in it, times the request stratum's pool over its take from `strata.tsv`, so the rates estimate the window's traffic (`src/score.rs`). A run selected with `--ids` has no `strata.tsv`, and its rates describe the listed requests only. The dev and test halves split by way, so every item of one way is in the same half. A reply that fails to parse, or comes after the lane's deadline, is scored as the live gate's fallback verdict in enforce mode. Every arm is scored as an enforcing gate, and `score` counts the items whose live scan ran in shadow mode or an unknown mode. `labels` refuses to rewrite a key that has changed, since the answers are keyed by item number.

`run` skips a chunk whose results already exist, so a stopped run resumes where it stopped. `--arms A,C` runs only those arms. The report refuses the same arm and trial in two result files, which a run with `--arms` followed by a full run would write; rename one with a `t<n>-` prefix to make it another trial.
