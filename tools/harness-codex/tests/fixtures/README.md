# Codex hook fixtures

Captured from codex-cli 0.177.4 in a disposable home using a loopback Responses fixture with synthetic inputs. These files are native hook stdin, before conversion to harness-api. Session and turn identifiers, the shell's echoed session identifier, cwd and transcript path were replaced consistently. The permission mode reflects the isolated read-only test run and supplies no authority.

1. SessionStart reports startup without a turn ID.
2. UserPromptSubmit starts the turn.
3. The model's exec_command request reaches PreToolUse and PostToolUse as Bash. Both share a tool_use_id. Keep tool_response out of the neutral event.
4. PreToolUse carries apply_patch as tool_input.command with two paths. The fixture hook denied the edit, so there is no PostToolUse for it.
5. Initial Stop returned a synthetic block reason. The next Stop keeps the session and turn IDs and sets stop_hook_active. Only the initial Stop may offer messages. That is agent-ways policy for staging, not a Codex limit: Codex continues through several blocked Stops in one turn, and `stop_hook_active` cannot tell one round from the next (observed on codex-cli 0.177.4; see #1474).

The synthetic session maps to member 91b9ebeb-0514-5cfc-b0ac-6e0480b5d52f using the harness-api test vector. These samples establish the wire format only. They do not test durable checkpointing or a live model.
