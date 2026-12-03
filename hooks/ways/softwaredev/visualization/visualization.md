---
description: Suggest visual representations when explaining, walking through, or describing systems, flows, and relationships
vocabulary: walk me through explain how show me describe overview understand flow process step by step architecture workflow pipeline relationship lifecycle sequence interaction dependency diagram visual how it works system quantitative histogram chart
pattern: walk.{0,20}through|step.by.step
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: heuristic -->
# Visualization Opportunity

When explaining something structural — a workflow, a lifecycle, how components interact — consider whether a diagram would communicate it better than prose.

**This is a nudge, not a mandate.** If you're about to write a multi-paragraph textual walkthrough of something spatial or sequential, a visual is probably clearer.

| Signal | Consider |
|---|---|
| "Walk me through..." | Sequence diagram or flowchart |
| "How does X work?" | Flowchart or state diagram |
| "Show me the data" | Chart (bar, line, histogram) |
| "What's the relationship between..." | ER diagram or class diagram |
| Comparing options | Table or chart |

Render to the terminal with the tools in the children of this way:
- `diagrams/` — `mmaid` for structural diagrams (Mermaid syntax)
- `charts/` — `chart-tool` for quantitative data (JSON piped)

## See Also

- visualization/charts(softwaredev) — quantitative data rendering
- visualization/diagrams(softwaredev) — structural diagram rendering
- mermaid(documentation) — Mermaid syntax for diagrams
- code/testing/evaluation/visual/figures(softwaredev) — checking a rendered figure in both themes before it ships
