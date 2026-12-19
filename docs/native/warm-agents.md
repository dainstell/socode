# Warm agents

An agent that just answered keeps running, so the conversation's next
message starts at once. One that stopped has to start again first: the agent
CLI itself, its MCP servers (SOCode's own and the user's) and the
conversation it resumes (`--resume`, `thread/resume`, `session/load`). That
takes a few seconds, and it is most of what makes a reply in SOCode feel
slower than the same agent left open in a terminal.

## Settings → Performance

| Setting | Choices | Default | Effect |
| --- | --- | --- | --- |
| **Keep idle agents ready** | None, 1, 2, 3, 5, 10, 20 | 5 on a new install; earlier installs keep their choice (3 unless changed) | How many agent processes wait between turns, across conversations and providers. Past the limit the longest-idle one stops, except for conversations on screen. None starts a new process for every turn, and nothing is prewarmed while typing. |
| **Stop idle agents after** | 15 minutes to 24 hours, or Never | 30 minutes | How long an idle process waits for its conversation's next turn. Never keeps it until the limit above, a [project sleep](project-sleep.md) or quitting SOCode. |

The onboarding asks both in its **Performance** step, after Agents, with a
shorter list of choices; Settings has them all. Changes apply at once, to
processes already waiting too.

Before 2026-12-19 an idle process stopped after a fixed 3 minutes and at
most 5 were kept; the setting lived under Providers → Advanced.

## What keeps a Claude Code process

A Claude Code process is reused by the conversation's next turn when the
turn's launch would be the same. These change between turns without a new
process, over Claude Code's control channel, before the prompt is sent:

| Change | Control request |
| --- | --- |
| Model, including the 1M context choice | `set_model` |
| Effort level (ultracode included) and Fast mode | `apply_flag_settings` (`effortLevel`, `ultracode`, `fastMode`), Claude Code 2.1.50 and later |
| Plan mode, and Supervised, Auto-accept edits and Auto access | `set_permission_mode` |

These still start a new process, because only a launch sets them: read-only
access (it narrows the tools), full access (it allows bypassing
permissions), going from no effort level to one or back (ultrathink counts
as none: it only prefixes the prompt), always-on thinking, hooks, Claude in
Chrome, the account, the folder, and SOCode's tools for the conversation.

If Claude Code turns a change down or does not answer it within 4 seconds,
the warm process is stopped and the turn starts a fresh one with the new
choices. When the refusal says the request is unknown, or nothing answers,
that Claude Code binary is remembered until SOCode quits and its processes
go back to restarting on every change.

Codex, OpenCode and the ACP agents keep their processes the same way but
still restart on any change of model or access.

## Code

- `crates/socode-core/src/provider/parked.rs`: the idle pool, its limit and
  timeout (`configure`, `configure_timeout`), and `take`, which switches a
  warm process's options before a turn uses it.
- `crates/socode-core/src/provider/live_options.rs`: which options are live,
  the control requests for a change, and the key a process is found by.
- `crates/socode-gpui/src/settings/pages/performance.rs`: the Settings page
  and the choices both it and the onboarding offer.
