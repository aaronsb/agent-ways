#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# ADR record way macro: the adr/v1 record format, for a project whose
# adr.yaml declares that contract and whose vendored tool can write it. The
# parent way's macro prints the short adr/v0 format itself, so for any other
# project this prints nothing.

PROJECT_DIR="$CLAUDE_PROJECT_DIR"
source "${BASH_SOURCE[0]%/*}/../contract.sh"

# `ways` exports the project's ADR tool path when it has one.
ADR_SCRIPT="${WAYS_ADR_TOOL:-}"
[[ -n "$ADR_SCRIPT" ]] || exit 0
[[ "$(declared_contract "$PROJECT_DIR")" == "adr/v1" ]] || exit 0
v1_capable "$(tool_version "$PROJECT_DIR/$ADR_SCRIPT")" || exit 0

echo "## Record Format (adr/v1)"
echo ""
echo "Every record declares \`contract: adr/v1\`, a \`kind\` (decision, spec or evidence, or what adr.yaml declares), a \`capability\` from the vocabulary, and a \`status\` (proposed, accepted, rejected, abandoned, superseded, archived)."
echo ""
echo "A decision decides. A spec describes behaviour that is kept current and stays editable. Evidence records a finding, survey, audit, measurement or exploration at a point in time, and a decision cites it in its \`basis\`."
echo ""
echo "A record's number is its permanent identity. Its folder under \`docs/architecture/\` is its area, and a domain's band only allocates new numbers."
echo ""
echo "A decision also carries a \`verb\` (add, cut, change, retire, constrain), a \`basis\`, and \`agent: {name, model}\`. Each basis entry names one source: operator, evidence, standard, upstream, or precedent. A precedent names the record the decision rests on."
echo ""
echo "An operator basis records \`level\`, \`said\` and \`via\`. The level says who made the call: \`authored\`, the operator wrote the record; \`directed\`, the operator made the call and the agent wrote it up; \`guided\`, the operator gave direction or a constraint and the agent decided within it. Write one only when the operator actually said it: quote written channels verbatim, trimmed to the words that answer with \`…\` at each cut and context added in \`[brackets]\`, and mark a spoken one \`paraphrase: true\`. The agent makes the technical calls and grounds them in the basis. The Summary's probes are one or two checks of the operator's intent, asked in their terms; record any answer with \`consider\`, and \`accept\` does not wait on one. With no one present, as under \`/goal\` or a grant to carry on, an advisor may answer, recorded with \`consider --operator advisor\`. An optional canary, a deliberately wrong and harmless probe asked with the probes, is recorded with \`--canary caught|missed\` on whichever entry answered it. When you ask the operator, use plain words, not the field names (adr/consider)."
echo ""
echo "A decision may carry \`observable\`: a list of what should be seen, run or tried when it holds, as plain lines or mappings with whatever keys suit. It is optional, and may be added after acceptance. When drafting an add or change, ask the operator what should be observable; they may name it, decline, or leave the observing to you, in which case run the work and iterate until you can show it, then record what you used."
echo ""
echo "Records link through \`supersedes\`, \`amends: ADR-N#section\`, \`extends\` and \`decided_by\`. A different direction names what it replaces: it supersedes the decision it replaces, or amends the section it changes in a broader one. A change on the same topic alters the record itself (Conventions below)."
echo ""
echo "A cut or retire is enacted once the removal lands: \`$ADR_SCRIPT enact <n> <commit>\` sets \`enacted: \"<commit>\"\` on the accepted decision."
echo ""
echo "### Summary"
echo ""
echo "Every decision opens with \`## Summary\`, written so someone who did not take part can judge it: what is decided, what it trades away, whether it is one-way (said first when it is), one or two probes that check the operator's intent, labelled confident or not confident, and an inversion naming the two ends the decision sits between."
echo ""
echo "### Conventions"
echo ""
echo "The tool checks each record's fields and sections, and that its references resolve. It does not check the conventions below. This way teaches them, and review catches a record that breaks them."
echo ""
echo "- Edit an accepted record in place where that keeps it correct and readable, so its text says what is decided now. The accepted decision is the record read top to bottom; a passage it marks as superseded or replaced is history."
echo "- Where an edit changes what a record decided, put a dated note at the edited passage: the date, the operator's words or the reason, and what the text said before. For example: \`> Edited 2026-10-24: the operator said \"...\". It read: \"...\"\`. A typo, a stale path or a clearer sentence needs no note."
echo "- Append a dated section for what adds to a record: evidence found later, a correction worth reading as its own event, an amendment."
echo "- When a decision is reversed, replaced or rejected on substantially the same topic, alter its record: edit the Summary, Decision and Consequences to argue for what is decided now, with dated notes."
echo "- Record a different direction or concept, or a change that overlaps the record by less than about half, as a new decision that names what it replaces through \`supersedes\` or \`amends\`. Edit the passages it replaces to say so, with a dated note citing it."
echo "- Quote the operator in their own words. Leave quotations, the Summary's probes as asked, and the \`basis\`, \`considered\` and \`concern\` entries as written; a later answer is another entry."
echo ""
echo "Git keeps every earlier version of a record and who changed it. Read them with \`git log -p\`."
