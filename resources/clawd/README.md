# Clawd and the name-tag sketches

Working sketches, kept for reference: a pixel-art "HELLO my name is" sticker, Claude Code's mascot Clawd wearing one, three scenes named after ways, and a party loop where Clawd puts on a sticker, wears it, tears it off and drops it on a growing pile. The names come from the attend session name pool (`tools/agent-identity/src/names.rs`). Nothing here is used by the product.

| File | What it is |
|---|---|
| `badge.py`, `sheet.png` | The sticker alone, four names |
| `clawd.py`, `clawd.png` | Clawd wearing the sticker |
| `scenes.py`, `scenes.png` | Scenes for `delivery/github`, `code/testing/gates` and `meta/compaction-checkpoint` |
| `anim.py`, `party.gif`, `party-keys.png` | The party loop, and its key frames as a contact sheet |

Each script takes its output path as an argument (`anim.py` takes the GIF path and the key-frame sheet path). They need Pillow and the Press Start 2P and Spleen fonts at the paths named at the top of each script.

Clawd is Anthropic's character. The sprite is drawn from the figure shipped inside the Claude Code CLI, and the files that contain it are marked in `REUSE.toml` with `LicenseRef-Anthropic-clawd`: copyright stays with Anthropic PBC and no license is claimed. The sticker, the props and the scene code are ours. Avatars of our own may replace Clawd later.
