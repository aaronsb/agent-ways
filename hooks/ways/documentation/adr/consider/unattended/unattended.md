---
description: settling a design decision while nobody is there to answer, overnight, in a goal loop or under a grant to carry on alone; whose words to cite as approval, and recording an advisor's answer on the decision record
vocabulary: overnight unattended nobody around asleep away absent goal condition grant carry on alone advisor second model skeptic whose approval design decision record
when:
  file_exists: docs/architecture/adr.yaml
scope: agent
refire: 0.15
---
<!-- epistemic: convention -->
# Considering a Decision When No One Is Present

A run under `/goal`, any unattended run, or work under the operator's grant to carry on alone (choices/interview) completes the consider step with no human reply.

- The goal condition, or the operator's grant, is their stated intent. Cite it as the `operator` basis at `level: directed`: `said` quotes the condition or the grant verbatim, `via` names the goal or the grant, and the session.
- You may put the probes to an advisor: a second model, or the `skeptic` subagent. Give the advisor the goal condition or the operator's words, and ask whether the decision serves that intent.
- Record the advisor's answer as a `considered` entry attributed to the advisor: `adr consider N --operator advisor --said "..." --via "<which advisor and model, and the run>"`. Pass `--operator advisor` every time, since the default is the git user.
- That entry is a complete record of an autonomous run. Nothing flags it or asks for a human answer later.

## See Also

- adr/consider(documentation) — parent: the probes, the canary, and recording an operator's answer
- choices/interview(meta) — the operator's grant to carry on alone
- goals(meta) — goal mode and the condition it runs toward
