# Recorded fires

`fires.tsv` holds every way fire of the main threads on one machine from 2026-12-21 up to 2026-12-31, when a way still returned after a compaction. The test `session::shown::tests::the_recorded_fires_come_once_to_each_thread` replays them through the gate.

Each row is one way in one thread, tab-separated:

| Column | Meaning |
|---|---|
| 1 | The harness, `codex` or `claude-code` |
| 2 | The thread, numbered |
| 3 | The way, numbered |
| 4 | The compaction epochs in which the way fired, comma-separated and ascending |

Session ids, project paths, commands and way names were replaced by the numbers. Fires with no compaction epoch on their row are left out, and so are the fires after the first in one epoch.
