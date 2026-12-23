---
description: choosing the capability vocabulary for a project's decision records, splitting the list seeded from the old domains, and acting on the notice that most records sit under one or two domains or capabilities
vocabulary: capability capabilities seeds seeded split refine regroup coarse thin fat notice 50% 60% process group records operator decides one-line description
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: convention -->
# Capabilities from Domains

`adr contract --upgrade` seeds one capability per v0 domain, using the domain's description as its line. The seeds are a starting point. Keep, split, rename or delete each one.

- Split a seed when decisions change its parts independently.
- A record may carry 2–3 capabilities when it changes several.
- `process` holds conventions that apply across the codebase and belong to no product capability: datetime utilities, record numbering, the docs strategy.
- `adr` holds the records themselves, their contract and the tool.

knowledge-graph-system's 9 domains became 18 capabilities (#616), part of it:

| v0 domain | capabilities |
|---|---|
| infra | `jobs`, `deploy`, `backup`, `storage` |
| db | `graph`, `annealing` |
| ingest | `ingest`, `extraction` |
| query | `query`, `grounding` |
| ui | `cli`, `web`, `fuse` |
| meta | `process` |

agent-ways, a tooling project, went from 6 domains to 13 capabilities: `adr`, `docs`, `method`, `matching`, `disclosure`, `authoring`, `cli`, `attend`, `install`, `config`, `governance`, `loop`, `testing` (its `docs/architecture/adr.yaml`).

## When the tool reports a thin vocabulary

`adr contract`, `adr domains` and, under adr/v1, `adr lint` print a notice when at least 40 records sit under 2 or fewer domains or capabilities, or one domain holds 60% of them, or one capability is on 50% of the adr/v1 records. Seeds from such domains give a list as coarse as the domains.

1. Read the records: `adr list --json` gives each one's title and fields; read the Context sections of the large group.
2. Group the records by what their decisions change. Under adr/v1, propose capabilities directly; the domains only allocate numbers.
3. Show the operator each proposed domain or capability with its one-line description and three or four example records. The operator decides.
4. Apply what the operator accepts: edit `capabilities` in `adr.yaml` and each record's `capability` with `adr set`, or move records with `adr domain move --plan`. Run each first with `--whatif`.

The tool changes nothing on its own.

## See Also

- adr/migration(documentation) — parent: bringing existing records and `adr.yaml` to the tool's contract
- adr(documentation) — the commands for this project
