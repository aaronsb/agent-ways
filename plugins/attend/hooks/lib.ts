// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

// Pure pieces of the attend mod (ADR-406): argv building, parsing what the
// attend and ways CLIs print, framing a delivery, and the timing rules. No `$`
// here, so the tests exercise them directly.

import type { Timer } from 'claude-code'

import type { AttendStatus, KeepaliveRow, MoveRecord } from '../types/index.d.ts'
import type { HostChild, HostSpec } from './host.ts'
import type { Move } from './move.ts'
import type { Ended } from './boundary.ts'

export const ATTEND = 'attend'
/** This mod's version, equal to .claude-plugin/plugin.json's. A mod cannot read
 *  its manifest, so scripts/check-plugins.sh compares the two and
 *  scripts/release.sh bump moves both. The beat sends it to attend, which
 *  tells the operator when the session runs an older mod than the installed
 *  one. */
export const MOD_VERSION = '2.2.0'
export const WAYS = 'ways'

// ── argv ─────────────────────────────────────────────────────────────────
// Every call is an argv array with no shell. A body is one element after
// `--`, so no quoting rule applies to it and a body that starts with a dash
// stays a body. attend sends a long body as one message. Other free text
// goes through textArg.

/** `flag` with free text in one argument: as an argument of its own, text that
 *  starts with a dash is refused as an unknown flag, and the call is lost. */
export function textArg(flag: `--${string}`, text: string): string {
  return `${flag}=${oneLine(text)}`
}

/** `attend message send [--channel C] [--to T] -- <message>`: `to` is a session's
 *  name, a person's member id or a project path, and makes it a direct
 *  message; with neither it posts to #open, as `channel` open does. */
export function sendArgv(message: string, channel?: string, to?: string): string[] {
  const argv = [ATTEND, 'message', 'send']
  if (channel) argv.push('--channel', bareChannel(channel))
  if (to) argv.push('--to', to)
  argv.push('--', message)
  return argv
}

/** `attend message reply [--re <id>] -- <message>`: threads to the newest message
 *  delivered, or to `re`, and goes to that message's sender as a direct
 *  message, or into its channel when it was said in a named channel. attend
 *  refuses a parent whose channel this session left, whose sender session
 *  has exited, or that it cannot find. */
export function replyArgv(message: string, re?: string): string[] {
  return re ? [ATTEND, 'message', 'reply', '--re', re, '--', message] : [ATTEND, 'message', 'reply', '--', message]
}

export function joinArgv(channel: string): string[] {
  return [ATTEND, 'channel', 'join', bareChannel(channel)]
}

function bareChannel(channel: string): string {
  return channel.trim().replace(/^[#@]/, '')
}

/** `listen on` names the mod as the host, so attend's Stop-hook drain speaks
 *  the mod's format and tools in this session. */
export const LISTEN_ON_ARGV = [ATTEND, 'listen', 'on', '--host', 'mod'] as const
/** `listen on` asked again for a session attend did not know: attend leaves it
 *  off where it was told to stop listening in this process. It took no off
 *  while it did not know the session, so such an off came after the request. */
export const LISTEN_AGAIN_ARGV = [ATTEND, 'listen', 'on', '--host', 'mod', '--unless-off'] as const
export const LISTEN_OFF_ARGV = [ATTEND, 'listen', 'off'] as const
export const DRAIN_ARGV = [ATTEND, 'message', 'inbox', '--drain', '--json'] as const
/** The idle poll's drain: it takes nothing unless something pending is
 *  addressed to this session, sent to its project, a reply to a message it
 *  sent, or a post in one of its named channels (ADR-406 item 2). */
export const WAKE_DRAIN_ARGV = [ATTEND, 'message', 'inbox', '--drain', '--json', '--wake'] as const
export const UNREAD_ARGV = [ATTEND, 'message', 'unread', '--json'] as const
/** Touches the session's heartbeat while it listens, and records the mod's
 *  version for the session. The drain touches the heartbeat too, but runs
 *  only between turns and at the poll's interval, which can be longer than
 *  attend's 90 s liveness grace. */
export const BEAT_ARGV = [ATTEND, 'listen', 'beat', '--mod', MOD_VERSION] as const
/** The beat for an attend that predates `--mod` and exits 2 on it (a usage
 *  error): the heartbeat without the version. */
export const PLAIN_BEAT_ARGV = [ATTEND, 'listen', 'beat'] as const
export const PEERS_ARGV = [ATTEND, 'peer', 'list'] as const
export const KEEPWARM_CHECK_ARGV = [ATTEND, 'keepwarm', 'check'] as const
/** The stop exit attend's ledger records, read with no transcript read. */
export const KEEPWARM_EXIT_ARGV = [ATTEND, 'keepwarm', 'status', '--json'] as const
/** The drain turn went in: attend records that this generation's drain
 *  has started, and offers the turn again until it hears so.
 *
 *  References:
 *  - ADR-418 item 14: at the drain point the mod tells the agent that the
 *    drain has started. */
export const DRAINED_ARGV = [ATTEND, 'keepwarm', 'drained'] as const
/** The operator prompted at `atS` (epoch seconds): the keepalive count
 *  starts again (ADR-414 item 4). */
export function resetArgv(atS: number): string[] {
  return [ATTEND, 'keepwarm', 'reset', '--at', String(Math.floor(atS))]
}

/** The continuity policy's judgment, once, with the autocompact gate and
 *  the session's skills the mod read. Unread skills pass `--skills-unread`,
 *  and attend runs no wrap; a listing the host's budget cut short adds
 *  `--skills-partial`. With `fill`, the context at a turn's end, relay's
 *  fill path judges it. `handoff` is the file a relay wrap's compaction is
 *  built from, the one the mod reads. `legacy` is the form an attend from
 *  before the flags accepts.
 *
 *  References:
 *  - ADR-414 item 7: attend's check judges the policy and the mod acts on it.
 *  - ADR-417 item 2a: a context fill past the threshold starts a wrap.
 *  - ADR-418 item 5: agents in flight keep an armed exit warm. */
export function policyArgv(gate: Gate, skills: Skills | null, legacy = false, fill?: Fill, agents?: number, handoff?: string): string[] {
  const argv = [ATTEND, 'keepwarm', 'check', '--policy', '--json', '--autocompact', gate]
  if (legacy) return argv
  const listed = skills === null ? ['--skills-unread'] : [`--skills=${skills.names.join(',')}`, ...(skills.isPartial ? ['--skills-partial'] : [])]
  const filled = fill
    ? ['--fill', String(fill.tokens), '--window', String(fill.window), ...(fill.nativeAt !== undefined ? ['--native-at', String(fill.nativeAt)] : [])]
    : []
  // With none running, or a count the mod could not read, the flag names
  // no agents: attend counts what the last Stop hook listed in flight.
  const pending = agents !== undefined && agents > 0 ? ['--pending', `agents=${agents}`] : []
  const file = handoff !== undefined ? ['--handoff-file', handoff] : []
  return [...argv, ...listed, ...filled, ...pending, ...file]
}

/** The agent loops still in flight, from `$.agent.list()`: started, running
 *  a turn, or waiting on work of their own. An idle teammate waits for a
 *  message, and an ended loop runs nothing. */
export function agentsInFlight(list: readonly { status: string }[]): number {
  return list.filter(a => a.status === 'pending' || a.status === 'running' || a.status === 'waiting').length
}

/** Whether a Bash command records by hand a boundary that arms the exit
 *  (`attend keepwarm judged ...`). The move decides: `--move stop` or
 *  `--move doubt` arms, and `--move continue` or `--move compact` arms
 *  nothing, whatever `--verdict` says. With no `--move`, a `--verdict` of
 *  stop or doubt arms. The command is read as shell words, so a quoted
 *  `--reason` is one word: the flags it mentions are text, and the `;`,
 *  `|` or `&` it holds end no command. A line split with a backslash reads
 *  as one. Every `judged` in a compound command counts, and one that arms
 *  is enough. A command that only mentions one costs a policy check, which
 *  finds no exit and ends it. */
export function isJudgedArming(command: string): boolean {
  const words = shellWords(command)
  for (let i = 0; i + 2 < words.length; i++) {
    const w = words[i]!
    if (w.isSeparator || !/(^|\/)attend$/.test(w.text) || words[i + 1]!.text !== 'keepwarm' || words[i + 2]!.text !== 'judged') continue
    let end = i + 3
    while (end < words.length && !words[end]!.isSeparator) end++
    const args = words.slice(i + 3, end).map(x => x.text)
    const flag = (name: string) => {
      const at = args.indexOf(`--${name}`)
      if (at !== -1) return args[at + 1]
      return args.find(a => a.startsWith(`--${name}=`))?.slice(name.length + 3)
    }
    const move = flag('move') ?? flag('verdict')
    if (move === 'stop' || move === 'doubt') return true
    i = end
  }
  return false
}

/** A command split into shell words: quotes join and are dropped, a
 *  backslash escapes the next character (a backslash-newline joins two
 *  lines), and `;`, `&`, `|` and a newline outside quotes are separators of
 *  their own. Enough of the shell's grammar to read flags, not more. */
function shellWords(command: string): { text: string; isSeparator: boolean }[] {
  const words: { text: string; isSeparator: boolean }[] = []
  let word = ''
  let isWord = false
  let quote: '"' | "'" | undefined
  const flush = () => {
    if (isWord) words.push({ text: word, isSeparator: false })
    word = ''
    isWord = false
  }
  for (let i = 0; i < command.length; i++) {
    const c = command[i]!
    if (quote === "'") {
      if (c === "'") quote = undefined
      else word += c
    } else if (quote === '"') {
      if (c === '"') quote = undefined
      else if (c === '\\' && i + 1 < command.length) word += command[++i]
      else word += c
    } else if (c === '\\') {
      const next = command[++i]
      if (next !== undefined && next !== '\n') {
        word += next
        isWord = true
      }
    } else if (c === "'" || c === '"') {
      quote = c
      isWord = true
    } else if (c === ';' || c === '&' || c === '|' || c === '\n') {
      flush()
      words.push({ text: c, isSeparator: true })
    } else if (/\s/.test(c)) {
      flush()
    } else {
      word += c
      isWord = true
    }
  }
  flush()
  return words
}

/** The context at a main-loop turn's end, as `session.measure` reported
 *  it, with Claude Code's own autocompact threshold where the usage
 *  breakdown gave one and autocompact is on. */
export type Fill = { tokens: number; window: number; nativeAt?: number }

/** Whether a policy check failed because attend predates a flag the mod
 *  passed (clap's usage error), so the mod asks again in the legacy form. */
export function isUnknownFlag(r: { exitCode: number; stderr: string }): boolean {
  return r.exitCode === 2 && /unexpected argument/.test(r.stderr)
}

/** Whether attend refused `keepwarm wrapped` because it does not know `--at`,
 *  as attend 2.1.2 and earlier do. */
export function isEndRefused(r: { exitCode: number; stderr: string }): boolean {
  return r.exitCode === 2 && r.stderr.includes("unexpected argument '--at'")
}

/** Lists the flags of `keepwarm wrapped`. An attend with `--at` there compares
 *  the times in its ledger, and its reset keeps a stop recorded after the
 *  prompt; an earlier one clears it. */
export const WRAPPED_HELP_ARGV = [ATTEND, 'keepwarm', 'wrapped', '--help'] as const

/** Where the wrap's reply went, for the status card; with `focus`, the
 *  wrap's closing `/compact` focus, which a compaction later uses; with
 *  `marker`, the relay marker its reply ended with. The report of a wrap's
 *  turn is dated by [`endedArgs`].
 *
 *  References:
 *  - ADR-417 item 8: the relay marker a wrap in relay mode ends with. */
export function wrappedArgv(outcome: WrapOutcome, detail: string, focus?: string, marker?: string): string[] {
  return [ATTEND, 'keepwarm', 'wrapped', outcome, textArg('--detail', detail), ...focusArgs(focus), ...(marker === undefined ? [] : ['--marker', marker])]
}

/** When the turn a `keepwarm wrapped` report is about ended, which dates the
 *  report against the operator's prompts: attend leaves out one that a
 *  prompt's reset overtook. attend 2.1.2 and earlier refuse the flag. */
export function endedArgs(endedAtMs: number): string[] {
  return ['--at', String(Math.floor(endedAtMs / 1000))]
}

function focusArgs(focus: string | undefined): string[] {
  return focus === undefined ? [] : [textArg('--focus', focus)]
}

/** What started a relay's compaction: attend's check after a relay wrap
 *  (undefined), or the boundary tool, whose resume counts toward
 *  `max_relays` like any other relay.
 *
 *  References:
 *  - ADR-418 §13: self-relays count. */
export type RelayTrigger = 'boundary' | undefined

function triggerArgs(trigger: RelayTrigger): string[] {
  return trigger === undefined ? [] : ['--trigger', trigger]
}

/** A relay's resume went in, or why it did not.
 *
 *  References:
 *  - ADR-417 item 4: a resume that fails to go in stops the relay. */
export function resumedArgv(failed?: string, trigger?: RelayTrigger): string[] {
  return [ATTEND, 'keepwarm', 'resumed', ...(failed === undefined ? [] : [textArg('--failed', failed)]), ...triggerArgs(trigger)]
}

/** A `/goal` the operator typed: set (active) or cleared (none). */
export function goalArgv(active: boolean): string[] {
  const state = active ? 'active' : 'none'
  return [ATTEND, 'keepwarm', 'goal', state]
}

/** A resumed turn ended with a `relay: stop <reason> ...` line. */
export function stoppedArgv(stop: RelayStop): string[] {
  return [ATTEND, 'keepwarm', 'stopped', stop.reason, textArg('--detail', stop.detail)]
}

/** The compaction after the wrap ran, or why it failed. */
export function compactedArgv(failed?: string, trigger?: RelayTrigger): string[] {
  return [ATTEND, 'keepwarm', 'compacted', ...(failed === undefined ? [] : [textArg('--failed', failed)]), ...triggerArgs(trigger)]
}

/** A session boundary, a compaction or a /clear: the session's pending
 *  event-lane notices lapse unread, since each describes a context the model
 *  no longer holds. A peer's message stays queued (#1368). */
export function lapseEventsArgv(): string[] {
  return [ATTEND, 'message', 'lapse', '--events']
}

/** The wrap's reply sent over attend: one message, its first line the
 *  handoff line attend wrote, to `#name` as a channel post and to anything
 *  else as a direct message (ADR-414 item 6). */
export function wrapSendArgv(route: WrapRoute, reply: string): string[] {
  const body = `${oneLine(route.handoff)}\n${reply}`
  return route.to.startsWith('#') ? sendArgv(body, route.to) : sendArgv(body, undefined, route.to)
}

/** Whether `to` names `#open`, which reaches every listening session on the
 *  host. attend refuses it as a wrap's recipient; the mod refuses it too. */
export function isOpenChannel(to: string): boolean {
  return /^#\s*open\s*$/i.test(to)
}

/** The section of attend's options in ways' settings, and the name a ways
 *  from before the core names knows it by, which it is asked for when it
 *  refuses the first. ways resolves every other former name itself.
 *
 *  References:
 *  - ADR-521 item 1: `mods.attend.*` is `attend.*`. */
export const CONFIG_SECTIONS = ['attend.session', 'mods.attend'] as const

/** attend's options as they resolve for this session, through the ways
 *  config layers: the user file, the settings file of this Claude Code home,
 *  then the project's `.agents/ways.yaml`. */
export function configArgv(project: string, section: string = CONFIG_SECTIONS[0]): string[] {
  return [WAYS, 'settings', 'list', section, '--json', '--effective', '--project', project]
}

// ── the module's state ─────────────────────────────────────────────────

/** What the module keeps between dispatches. A reload starts it afresh, so
 *  the mode a reload reads is the one in $.state: session.start restores it
 *  from there, and a /clear or a /resume, which empty $.state, has it put
 *  back. Across processes the record in $.store answers instead. */
export type Mod = {
  config: ModConfig
  /** Whether this session may poll: interactive, or allowed by config. */
  canPoll: boolean
  isInteractive: boolean
  cwd: string
  /** The main loop's turns running now. The poll holds while one runs: the
   *  Stop-hook drain owns delivery at a turn's boundary. */
  running: Set<string>
  isPolling: boolean
  isTicking: boolean
  ticker: Timer | undefined
  lastPollMs: number
  lastPeersMs: number
  lastKeepwarmMs: number
  lastBeatMs: number
  /** attend rejected `--mod`, so beats go without it. */
  isBeatPlain: boolean
  /** The last delivery, send, reply, join or turn. */
  lastActivityMs: number
  /** Short `~id` handles of delivered messages, to their full ids. */
  ids: Map<string, string>
  /** Set on activation; the mode in $.state is the copy a reload reads. */
  active: boolean
  /** A drained batch no submit has taken yet. */
  pending: Listed[]
  /** `pending` was taken from a prompt the operator made while the cache
   *  had lapsed, and that prompt did not enter. The poll leaves it for the
   *  operator's next prompt instead of starting a turn on the cold cache. */
  isPendingCold: boolean
  /** Submits of `pending` that failed. */
  submitTries: number
  /** Channels joined through attend_join, shown until attend reports rooms. */
  joined: Set<string>
  /** session.start has run; before it, at process start, the engine has not
   *  bound the session and refuses a tool registration. */
  isStarted: boolean
  /** A /clear or a /resume moved the session to an id attend has not been
   *  told is listening yet; the poll holds its drain until it has. */
  isRelistening: boolean
  /** A /clear or a /resume whose new id the mod has not read yet
   *  (move.ts). */
  move: Move | undefined
  /** A move the watch gave up on; the next main-loop turn under another id
   *  settles it. */
  gaveUp: MoveRecord | undefined
  /** The move has told attend the session listens, before its new id
   *  showed. */
  isMoveListened: boolean
  /** Starts the move's watch on session.start's `$`, whose timers outlive
   *  any one hook: session.end's bound aborts the waits of its own. */
  startWatch: (() => void) | undefined
  /** Lapses the queued event notices on session.start's `$`, for a /clear. */
  lapseEvents: (() => void) | undefined
  /** The context fill the last `session.measure` reported, in tokens. */
  contextTokens: number | undefined
  /** The cold start's held-back note, from a drain the poll ran. A wake
   *  delivery carries messages alone, so the note rides the operator's next
   *  prompt as context. The module's copy serves a /clear, which empties
   *  $.state; the copy in $.state (`heldNote`) serves a reload. */
  heldNote: string | undefined
  /** The sensor host this module spawned, while it runs. */
  host: HostChild | undefined
  /** The host this module started last, running or ended: the next one
   *  waits for its exit before it spawns. */
  lastHost: HostChild | undefined
  /** The host the session should have: set on activation and when a
   *  /clear or a /resume settles; undefined while the session is dormant. */
  hostFor: HostSpec | undefined
  /** attend's drain said the session is not listening (`attend listen off`
   *  elsewhere): the host is ended until a drain says it listens again. */
  isListeningOff: boolean
  /** attend refused `listen on` because it does not know the session yet: each
   *  poll asks again, until attend accepts, or says that listening was turned
   *  off since. */
  isListenOwed: boolean
  /** When each respawn after an exit of the host's own ran, within
   *  HOST_WINDOW_MS. */
  hostRespawns: number[]
  /** The host exited past the respawn cap, or attend refused it: no host
   *  until the module reloads. */
  isHostStopped: boolean
  /** A respawn waits out HOST_RESPAWN_MS: no poll starts one sooner. */
  isHostWaiting: boolean
  /** Starts a host on session.start's `$`, whose spawn outlives the hook
   *  that asks for it. */
  spawnHost: ((h: HostSpec) => void) | undefined
  /** A host's cue came while a tick ran: one more forced tick follows. */
  isCueWaiting: boolean
  /** The keepalive policy's state (ADR-414). */
  ka: Keepalive
  /** The model's window the last `session.measure` reported, in tokens,
   *  which the boundary tool's brief takes for the fill. */
  contextWindow: number | undefined
  /** What will have started the next main-loop turn, and what started the
   *  one running: an operator's prompt, or a `/wrap` the operator typed.
   *  The boundary tool reads both: with the operator in the turn no resume
   *  follows a compaction, and the exit is not armed.
   *
   *  References:
   *  - ADR-418 §13 (amended 2026-12-03): the judge reads whether the
   *    operator is in the turn; a resume follows a compaction only with
   *    the operator away. */
  nextTurn: TurnStart
  turnStart: TurnStart
  /** The background tasks a task notification reported ended, with when
   *  the mod heard each, newest last. The boundary tool's brief takes those
   *  heard after the last Stop out of that Stop's record, which a boundary
   *  inside a turn precedes. An id can end more than once, since Claude
   *  Code keeps it when it resumes an agent. */
  ended: Ended[]
}

/** What started a main-loop turn ([`Mod.turnStart`]). */
export type TurnStart = { isOperator: boolean }

export type Keepalive = {
  /** keepaliveApplies: an interactive session, keepwarm on, the policy
   *  enabled. Never a -p run or an SDK session. */
  applies: boolean
  gate: Gate
  gateAtMs: number
  /** The skills the session lists, read with the gate; null where unread. */
  skills: Skills | null
  /** attend refused the skills flags as unknown: ask in the legacy form. */
  isLegacyAttend: boolean
  /** Whether attend compares the times in its ledger, which it does where
   *  `keepwarm wrapped` takes `--at`: undefined until a report or, for a late
   *  reset, the verb's help has shown it. Reports go without the flag where
   *  it is false. */
  isDated: boolean | undefined
  /** The one timer: the next check. */
  timer: Timer | undefined
  /** The reset, the check and the wrap's report run one at a time, so a
   *  prompt's reset is never overwritten by a check that read the ledger
   *  before it. */
  chain: Promise<unknown>
  /** Moves at each operator prompt and main-loop turn start: a check whose
   *  epoch moved while attend judged submits nothing. */
  epoch: number
  /** The operator's last prompt, held while the gate last read on or
   *  unknown; sent to attend when the gate first reads off. */
  heldPromptMs: number | undefined
  /** Checks that could not judge since the last turn's end. */
  retries: number
  /** A wrap submitted, its text, the main-loop turn that text started, and
   *  the answer of that turn's first step that ended it (`end_turn`): the
   *  wrap itself, whatever a Stop-hook continuation or a notification adds
   *  to the turn after it. */
  wrap: { route: WrapRoute; text: string; turnId: string | undefined; reply: string | undefined; sawTurn: boolean } | undefined
  /** Claude Code's autocompact threshold, read with the gate. */
  nativeAt: number | undefined
  /** The context at the last main-loop turn's end, past the drain point,
   *  or under it while attend last said the session drains: attend is
   *  asked with it once no turn runs.
   *
   *  References:
   *  - ADR-418 item 14: a fill at the drain point drains, and one at the
   *    hard line wraps. */
  fillDue: Fill | undefined
  /** attend's last decision said this generation's drain has started. */
  isDraining: boolean
  /** A relay wrap's reply was reported and waits for attend's word: the
   *  next check judges it, and a turn that comes first defers it to that
   *  turn's end. Not set where the operator has prompted since the wrap's
   *  turn ended: attend drops that report, and no word on it comes. */
  isRelayPending: boolean
  /** A relay wrap's compaction or its resume is running. A boundary
   *  compaction stands down while this or `isRelayPending` holds, so one
   *  turn's end never compacts twice. */
  isRelayRunning: boolean
  /** The reply the relay hands to the operator when it stops: the wrap's,
   *  or a resumed turn's that ended with a stop line. */
  relayReply: string | undefined
  /** Moves at each operator prompt, whether or not the policy applies: a
   *  resume whose compaction an operator prompt followed is not submitted,
   *  and a boundary compaction waiting on the chain does not run. */
  operatorEpoch: number
  /** `operatorEpoch` as the running main-loop turn started. A boundary
   *  compaction asked for in that turn runs only while the epoch still
   *  reads this, so an operator prompt typed during the turn cancels it,
   *  before the tool's call as after it. */
  turnOperatorEpoch: number
  /** When the operator last prompted, in epoch ms, whatever the policy and
   *  the gate: the mod sees every prompt, where attend's ledger hears of one
   *  only while the gate reads off. The brief takes it as
   *  `operator_prompt_at`, in seconds, over the ledger's.
   *
   *  References:
   *  - ADR-418 §10: the conditions row of the brief table. */
  operatorPromptAtMs: number | undefined
  /** Relay mode as attend's last decision read it, from the project's
   *  setting at that check; the mod's settings at session start until
   *  attend first answers.
   *
   *  References:
   *  - ADR-417 item 1: the relay setting is read when a wrap starts, not
   *    at session start. */
  relay: boolean
  /** A stop exit as the mod last knew it: `judged` once a Bash command
   *  recorded a stop verdict, then `armed` or `finished` as attend's
   *  checks say; undefined with none. While it is set the policy check
   *  runs, in a session whose settings would not run it too.
   *
   *  References:
   *  - ADR-418 item 14, item 2(c): after a `stop` the idle path runs the
   *    armed exit. */
  exit: Exit | undefined
  /** attend has answered for the stop exit its ledger holds for this
   *  session, which an earlier process may have recorded. */
  isExitRead: boolean
  /** The operator's last prompt whose reset attend has not taken, in epoch
   *  ms. The ledger is older than the operator until it is sent. */
  owedResetMs: number | undefined
  /** After a call that brought no answer: no reset or read goes out before
   *  `askAtMs`, and the next such wait is twice `askWaitMs`. */
  askAtMs: number
  askWaitMs: number
  /** The transcript says that attend cannot take a reset, so no policy check
   *  runs: said once, until attend takes one. */
  isHoldSaid: boolean
  /** Moves as a /clear or a /resume ends the session: what attend answers to
   *  a call from before is for the session that ended. */
  generation: number
  /** The compaction the boundary tool's compact or doubt asked for, which
   *  runs once the tool's turn has ended. A turn that starts first defers
   *  it to that turn's end, and an operator prompt cancels it.
   *
   *  References:
   *  - ADR-418 §12: the compact row.
   *  - ADR-418 §13 (amended 2026-12-03): the compaction runs after the
   *    turn ends, and an operator prompt that comes first cancels it.
   *  - ADR-417 item 4: the mod compacts and resumes only between turns. */
  boundary: BoundaryCompaction | undefined
  /** The compaction after the policy's wrap (`after: compact` with no
   *  keepalives) is scheduled for the wrap turn's end. A boundary
   *  compaction stands down while it is, and while a boundary compaction
   *  waits none is scheduled, so one turn's end compacts once. */
  isAfterWrapDue: boolean
}

/** A boundary compaction ([`Keepalive.boundary`]): attend's compaction
 *  instructions from `judged --json`, the focus first. For a compact a
 *  resume may follow, attend's resume turn and the relay count it is relay
 *  `relayCount + 1` of; null where none may. `stopArgv`: attend's record of
 *  the same wrap as a stop, for a compaction that leaves no resume or
 *  fails with the operator away; null for a doubt, which armed already,
 *  and in the operator's turn, which arms nothing. `continueArgv` records
 *  the same wrap as continue, for an operator prompt that cancels the
 *  compaction, and for a compaction that fails in the operator's turn.
 *  `operatorThen`: [`Keepalive.turnOperatorEpoch`] of the tool's turn. */
export type BoundaryCompaction = {
  move: 'compact' | 'doubt'
  instructions: string
  resume: string | null
  relayCount: number
  maxRelays: number
  stopArgv: string[] | null
  continueArgv: string[]
  operatorThen: number
}

/** A stop exit as the mod knows it ([`Keepalive.exit`]). */
export type Exit = 'judged' | 'armed' | 'finished'

// ── tools ────────────────────────────────────────────────────────────────

/** The one tool of a dormant session. */
export const LISTEN_TOOL = {
    name: 'attend_listen',
    description:
      'Turn on attend (peer messaging between Claude sessions and people in attend-chat) for the rest of this session. Call it only when the user asks to use attend. It delivers messages addressed to this session, shows one status row, and adds attend_send, attend_reply, attend_join and attend_peers. It stays on until Claude Code exits.',
    inputSchema: { type: 'object', properties: {} },
    isDeferred: false,
  } as const

/** The tools of an active session. */
export const ACTIVE_TOOLS = [
  {
    name: 'attend_send',
    description:
      'Start a new topic over attend. Name someone in `to` to send them a direct message. With no `to` and no `channel` the message posts to #open, where any session can take it up; post there when you do not know who should answer. #open reaches every listening session, in other projects too, so keep chatter about this project to a named channel or a direct message. `channel` posts to a named channel, which wakes its idle members; with `to` as well, the post stays in the channel addressed to them. To answer a message that arrived, use attend_reply. The message is passed as is: no quoting needed, and a long one goes out as one message.',
    inputSchema: {
      type: 'object',
      properties: {
        message: { type: 'string', description: 'The message body.' },
        channel: { type: 'string', description: 'A channel name, with or without #. open or #open posts to #open.' },
        to: {
          type: 'string',
          description: "Who the direct message is for: a session's name (such as Chaucer-beta), a person's member id (such as aaron), or a project path for every session there.",
        },
      },
      required: ['message'],
    },
    isDeferred: false,
  },
  {
    name: 'attend_reply',
    description:
      "Reply to a message that arrived over attend. The reply is a direct message to its sender, an answer to an #open post included; a reply to a post in a named channel stays in that channel. It threads to the newest inbound message, or to the one given as `re` (the `~id` at the end of its line, or a full id). Silence is a valid reply.",
    inputSchema: {
      type: 'object',
      properties: {
        message: { type: 'string', description: 'The reply body.' },
        re: { type: 'string', description: 'The message replied to: the `~id` at the end of a delivery line.' },
      },
      required: ['message'],
    },
    isDeferred: false,
  },
  {
    name: 'attend_join',
    description: 'Join an attend channel (created if absent), so its messages reach this session.',
    inputSchema: {
      type: 'object',
      properties: { channel: { type: 'string', description: 'The channel name, with or without #.' } },
      required: ['channel'],
    },
    isDeferred: false,
  },
  {
    name: 'attend_peers',
    description: "List the active Claude Code sessions on this machine and their channels, and who is in each of this session's channels.",
    inputSchema: { type: 'object', properties: {} },
    isDeferred: false,
  },
] as const

/** A CLI call as a tool's result: its output, or why it failed. */
export function toolResult(r: { exitCode: number; stdout: string; stderr: string }, what: string) {
  const text = r.stdout.trim() || r.stderr.trim()
  return r.exitCode === 0
    ? { result: text || 'done' }
    : { result: `${what} failed (${r.exitCode}): ${r.stderr.trim() || r.stdout.trim()}`, isError: true as const }
}

export const DORMANT_REFUSAL = {
  result: 'attend is not listening in this session. Call attend_listen first, and only when the user asked to use attend.',
  isError: true as const,
}

/** attend's exit code for a record it could not write. */
export const WRITE_FAILED = 5

/** Whether a failed `listen on` may succeed later: attend cannot tell which
 *  session this is while Claude Code has not written the session's record.
 *  It exits 1 then, or 3 where the session was started from another agent's
 *  shell, whose variable names the other's session. A record attend could
 *  not write is {@link WRITE_FAILED}, and no request is owed for it. */
export function canListenLater(r: { exitCode: number }): boolean {
  return r.exitCode === 1 || r.exitCode === 3
}

/** Whether attend's ledger took a prompt's reset. attend 2.1.2 and earlier exit
 *  1 where only the finished mark could not be cleared, after they said that
 *  the count is reset. */
export function isResetTaken(r: { exitCode: number; stdout: string }): boolean {
  return r.exitCode === 0 || r.stdout.includes('keepalive count reset')
}

/** Whether attend could not write its ledger: {@link WRITE_FAILED}, or exit 1
 *  with the reason from attend 2.1.2 and earlier. */
export function isWriteFailed(r: { exitCode: number; stderr: string }): boolean {
  return r.exitCode === WRITE_FAILED || r.stderr.includes('could not write the ledger')
}

/** Whether attend's answer to a `listen` verb says the session does not
 *  listen, as `listen on --unless-off` does where an off came since. */
export function isNotListening(stdout: string): boolean {
  return stdout.trim().startsWith('not listening')
}

/** How the session stood before an attend_listen call: dormant, listening,
 *  or active with attend's last answer saying it was not listening (`attend
 *  listen off` from a shell, a private scene). */
export type ListenBefore = 'dormant' | 'listening' | 'off'

const LISTEN_LEAD: Record<ListenBefore, string> = {
  dormant: 'attend is listening for the rest of this session.',
  listening: 'attend was already listening in this session.',
  off: 'Listening had been turned off for this session; attend is listening again.',
}

/** attend_listen's answer, from attend's answer to `listen on`. */
export function listenResult(r: { exitCode: number; stderr: string }, was: ListenBefore, canPoll: boolean) {
  const tools = ' attend_send, attend_reply, attend_join and attend_peers are available.'
  if (r.exitCode !== 0) {
    const until =
      canPoll && canListenLater(r)
        ? 'so no message is delivered to it yet; the mod asks again at each poll, unless listening is turned off meanwhile or attend is 2.1.2 or earlier, which the mod cannot ask again, and until attend accepts, the row says "attend not listening" and a send may be refused too.'
        : 'so no message will be delivered to it; the tools can still send.'
    return {
      result: `attend could not set this session listening, ${until}${tools}\nattend listen on failed (${r.exitCode}): ${r.stderr.trim()}`,
      isError: true as const,
    }
  }
  const lead = LISTEN_LEAD[was]
  const poll = canPoll
    ? ' Messages addressed to this session and posts in its channels arrive as peer-data turns; other #open posts arrive with your next turn.'
    : ' This session does not poll (a -p or SDK run); messages arrive at the end of a turn.'
  return { result: `${lead}${poll}${tools}` }
}

/** Origins that are the operator's own prompt: the terminal, Remote
 *  Control, an SDK host's turn, and the owner's ping from Slack. An
 *  unclassified one is not counted as the operator's. */
export const OPERATOR_ORIGINS = new Set(['composer', 'bridge', 'sdk', 'slack-ping'])

// ── configuration ────────────────────────────────────────────────────────

export type ModConfig = {
  /** How a session in this project starts. */
  listening: 'active' | 'dormant'
  /** Whether an active session runs attend's keepwarm check (ADR-182). */
  keepwarm: 'on' | 'off'
  /** false: the mod is unavailable, nothing is listed. `attend.install` or
   *  `attend.enabled` false. */
  install: boolean
  /** The poll interval while awake, in seconds. */
  pollSeconds: number
  /** The poll interval once the session has been quiet, in seconds. */
  slowPollSeconds: number
  /** Quiet this long and the poll slows, in minutes. */
  quietMinutes: number
  /** The preamble shows again once this many turns have passed. */
  preambleEveryTurns: number
  /** Whether a `-p` run or an SDK session may poll. */
  headlessPoll: boolean
  /** `attend.continuity.keepalive`: the idle path may run. */
  keepalive: boolean
  /** `attend.continuity.margin_minutes`: a keepalive is due this long
   *  before the cache lapses. attend judges; the mod uses it only to set a
   *  dormant session's timer. */
  marginMinutes: number
  /** `attend.continuity.relay` is `on`: a wrap is followed by a
   *  compaction and a resume, and the context fill can start one. */
  relay: boolean
  /** `attend.continuity.relay_at_pct`, the drain point. attend judges
   *  the fill; the mod uses it only to ask attend once a turn's end has
   *  passed the drain point. */
  relayAtPct: number
  /** `attend.continuity.hard_at_pct`, the hard line, which can lower
   *  the drain point. */
  hardAtPct: number
}

/** What the mod runs under when ways cannot answer. The keepalive policy
 *  fails closed: off, as `keepwarm` and `install` fall to their quiet side
 *  in the registry (ADR-414 item 8). */
export const DEFAULT_CONFIG: ModConfig = {
  listening: 'dormant',
  keepwarm: 'on',
  install: true,
  pollSeconds: 5,
  slowPollSeconds: 60,
  quietMinutes: 20,
  preambleEveryTurns: 20,
  headlessPoll: false,
  keepalive: false,
  marginMinutes: 10,
  relay: false,
  relayAtPct: 75,
  hardAtPct: 85,
}

/** The notice when ways answers for neither name of attend's section: the
 *  mod runs on its defaults, and the usual cause is a ways that predates
 *  both, so the fix is the update. `undefined` for a clean exit. */
export function configNotice(exitCode: number): string | undefined {
  if (exitCode === 0) return undefined
  return (
    `attend: \`ways settings list ${CONFIG_SECTIONS[0]}\` exited ${exitCode}, so the mod runs on its defaults ` +
    `(dormant, keepalive off); update ways and the attend mod together (\`ways manage update --commit\`)`
  )
}

/** Reads what {@link configArgv} prints, under either name of the section. A
 *  key that is absent or of the wrong type keeps its default, so a ways CLI
 *  that is missing or older than the section leaves the mod dormant. */
export function parseConfig(stdout: string): ModConfig {
  let keys: Record<string, { value?: unknown }> = {}
  try {
    const doc = JSON.parse(stdout) as { keys?: Record<string, { value?: unknown }> }
    keys = doc.keys ?? {}
  } catch {
    return { ...DEFAULT_CONFIG }
  }
  const v = (k: string) => (keys[`attend.${k}`] ?? keys[`mods.attend.${k}`])?.value
  const num = (k: string, d: number) => {
    const x = v(k)
    return typeof x === 'number' && Number.isFinite(x) && x > 0 ? x : d
  }
  const bool = (k: string, d: boolean) => {
    const x = v(k)
    return typeof x === 'boolean' ? x : d
  }
  return {
    listening: v('listening') === 'active' ? 'active' : 'dormant',
    keepwarm: v('keepwarm') === 'off' ? 'off' : 'on',
    // attend's switch, off, leaves the mod as one that is not installed.
    //
    // References:
    // - ADR-521 item 3: attend has its own switch, and its hooks check it.
    install: bool('install', DEFAULT_CONFIG.install) && bool('enabled', true),
    pollSeconds: num('poll_seconds', DEFAULT_CONFIG.pollSeconds),
    slowPollSeconds: num('slow_poll_seconds', DEFAULT_CONFIG.slowPollSeconds),
    quietMinutes: num('quiet_minutes', DEFAULT_CONFIG.quietMinutes),
    preambleEveryTurns: num('preamble_every_turns', DEFAULT_CONFIG.preambleEveryTurns),
    headlessPoll: bool('headless_poll', DEFAULT_CONFIG.headlessPoll),
    // Only an explicit true: a ways that does not know the key runs none.
    // ways reads the keys' old names from before the rename to
    // `attend.continuity` into these.
    //
    // References:
    // - ADR-417 item 1: the keys move to `mods.attend.continuity`, and the
    //   old names are still read for a while.
    keepalive: v('continuity.keepalive') === true,
    marginMinutes: num('continuity.margin_minutes', DEFAULT_CONFIG.marginMinutes),
    relay: v('continuity.relay') === 'on',
    relayAtPct: num('continuity.relay_at_pct', DEFAULT_CONFIG.relayAtPct),
    hardAtPct: num('continuity.hard_at_pct', DEFAULT_CONFIG.hardAtPct),
  }
}

// ── timing ───────────────────────────────────────────────────────────────

/** The interval the next poll waits: the slow one once the session has had
 *  no delivery, no send of its own and no turn for the quiet period. */
export function pollInterval(c: ModConfig, idleMs: number, isTurnRunning: boolean): number {
  const quiet = !isTurnRunning && idleMs >= c.quietMinutes * 60_000
  return (quiet ? c.slowPollSeconds : c.pollSeconds) * 1000
}

/** The preamble goes with delivery 0, the first after a compaction, and
 *  the first once `every` turns have passed since it last showed. */
export function isFullPreamble(deliveries: number, afterCompaction: boolean, turnsSinceFull: number, every: number): boolean {
  return deliveries === 0 || afterCompaction || turnsSinceFull >= every
}

/** Whether the context window was emptied between two measurements: its
 *  fill fell below half, or reads as absent, which it does until the first
 *  response after a compaction or a /clear. A compaction at the engine's
 *  threshold always falls that far. A first measurement compares with
 *  nothing and is no reset. */
export function isContextReset(before: number | undefined, after: number | undefined): boolean {
  if (before === undefined || before <= 0) return false
  return after === undefined || after < before / 2
}

/** Whether the continuity policy may run in a session started with
 *  `isInteractive` under `c`: never a -p run or an SDK session, whatever
 *  `headless_poll` says; autocompact is judged at each check. The idle path
 *  or relay turns it on. Where it applies, the policy drives every cache
 *  wake. A stop exit (`hasExit`) turns it on too, with relay and the idle
 *  path off, the default: attend's check carries the exit out there, and
 *  a session with none runs the plain check as before.
 *
 *  References:
 *  - ADR-414 item 1: the policy runs only in interactive sessions.
 *  - ADR-417 item 1: relay turns the policy on as the idle path does.
 *  - ADR-418 item 14, item 2(c): after a `stop` the idle path runs the
 *    armed exit. */
export function keepaliveApplies(c: ModConfig, isInteractive: boolean, hasExit = false): boolean {
  return isInteractive && c.install && c.keepwarm === 'on' && (c.keepalive || c.relay || hasExit)
}

/** Claude Code's own autocompact threshold, in tokens, from
 *  `$.session.usage({ breakdown: 'summary' })`; undefined when autocompact
 *  is off or the breakdown has none. `session.measure` does not carry it:
 *  its `window` stays at the model's whole window.
 *
 *  References:
 *  - ADR-417 item 10: the probe that found `session.measure` reports the
 *    whole window. */
export function nativeThresholdFrom(usage: unknown): number | undefined {
  const b = (usage as { context?: { breakdown?: { autoCompactThreshold?: unknown } } } | undefined)?.context?.breakdown
  const t = b?.autoCompactThreshold
  return typeof t === 'number' && Number.isFinite(t) && t > 0 ? t : undefined
}

/** The drain point as attend judges it: `relay_at_pct` of the window, or
 *  the hard line where that is lower. The hard line is `hard_at_pct` of
 *  the window, lowered with autocompact on to five points of the window
 *  under Claude Code's threshold where that is lower.
 *
 *  References:
 *  - ADR-418 item 14: the lowering moves from the drain point to the hard line. */
export function drainAtTokens(c: ModConfig, window: number, gate: Gate, nativeAt?: number): number {
  const pct = (p: number) => Math.floor((window * p) / 100)
  const hard = gate === 'on' && nativeAt !== undefined ? Math.min(pct(c.hardAtPct), nativeAt - pct(5)) : pct(c.hardAtPct)
  return Math.min(pct(c.relayAtPct), hard)
}

/** The relay marker a wrap's reply ends with.
 *
 *  References:
 *  - ADR-417 item 8: the marker's form and fields. */
export const RELAY_MARKER = /^relay: (continue|stop (empty|decision|doubt)) tasks=\d+ goal=(active|none) wrap=[0-9A-Za-z-]{8,64} head=[0-9a-f]{7,40}$/

/** The reply's last line with surrounding space and backticks taken off. */
function lastLine(reply: string): string {
  const lines = reply.split('\n').map(l => l.trim()).filter(l => l !== '')
  return (lines[lines.length - 1] ?? '').replace(/^`+|`+$/g, '').trim()
}

/** The relay marker the reply's last line is, or undefined. */
export function relayMarkerOf(reply: string): string | undefined {
  const line = lastLine(reply)
  return RELAY_MARKER.test(line) ? line : undefined
}

/** A resumed turn's closing `relay: stop <reason> ...` line, which is no
 *  whole marker. */
export type RelayStop = { reason: 'empty' | 'decision' | 'doubt'; detail: string }

export function relayStopOf(reply: string): RelayStop | undefined {
  const line = lastLine(reply)
  if (RELAY_MARKER.test(line)) return undefined
  const m = /^relay: stop (empty|decision|doubt)\b[\s:,.;]*(.*)$/.exec(line)
  return m ? { reason: m[1] as RelayStop['reason'], detail: m[2] ?? '' } : undefined
}

/** When the policy's timer asks attend first after a main-loop turn's end: the margin before the hour tier's cache lapses, or ADR-182's
 *  50 minutes when that comes sooner, which an armed window wakes at. attend
 *  answers with the due point it judged. */
export function firstCheckMs(c: ModConfig): number {
  return Math.min(60 - c.marginMinutes, 50) * 60_000
}

// ── the keepalive policy (ADR-414) ───────────────────────────────────────

/** The session's skills as the mod read them: their names, and whether the
 *  listing was cut short by its token budget. */
export type Skills = { names: string[]; isPartial: boolean }

/** The skills the session lists, from `$.session.usage({ breakdown })`: each
 *  by its name, and a plugin's also as `plugin:name`. A breakdown with no
 *  listing is a session with none; null where there is no breakdown, so
 *  attend runs no wrap. */
export function skillsFrom(usage: unknown): Skills | null {
  type Listing = { skillFrontmatter?: unknown; totalSkills?: unknown; includedSkills?: unknown }
  const b = (usage as { context?: { breakdown?: { skills?: Listing } } } | undefined)?.context?.breakdown
  if (typeof b !== 'object' || b === null) return null
  if (b.skills === undefined) return { names: [], isPartial: false }
  const list = b.skills.skillFrontmatter
  if (!Array.isArray(list)) return null
  const { totalSkills: total, includedSkills: included } = b.skills
  const isPartial = typeof total === 'number' && (typeof included === 'number' ? included < total : list.length < total)
  const names = new Set<string>()
  for (const s of list as { name?: unknown; pluginName?: unknown }[]) {
    if (typeof s?.name !== 'string' || s.name === '' || s.name.includes(',')) continue
    names.add(s.name)
    if (typeof s.pluginName === 'string' && s.pluginName !== '' && !s.name.includes(':')) names.add(`${s.pluginName}:${s.name}`)
  }
  return { names: [...names], isPartial }
}

/** The autocompact gate: `off` lets the policy run; `unknown` counts as on,
 *  the side that starts no turn the operator did not type. */
export type Gate = 'on' | 'off' | 'unknown'

/** The gate from `$.session.usage({ breakdown: 'summary' })`, else from
 *  `autoCompactEnabled` in `$.settings.read()`, where only an explicit false
 *  is off and an absent key is Claude Code's default, on. Either read is
 *  undefined when it failed. */
export function gateFrom(usage: unknown, settings: unknown): Gate {
  const b = (usage as { context?: { breakdown?: { isAutoCompactEnabled?: unknown } } } | undefined)?.context?.breakdown
  if (typeof b?.isAutoCompactEnabled === 'boolean') return b.isAutoCompactEnabled ? 'on' : 'off'
  if (typeof settings !== 'object' || settings === null) return 'unknown'
  return (settings as { autoCompactEnabled?: unknown }).autoCompactEnabled === false ? 'off' : 'on'
}

/** Where the wrap's reply goes, as attend resolved it. */
export type WrapRoute = {
  dest: 'transcript' | 'file' | 'send' | 'off'
  /** The expanded `wrap_file`: `file`'s destination and a refused send's fallback. */
  file: string
  /** `send`'s recipient; `#name` is a channel. */
  to: string
  /** `relay`: a compaction and a resume follow, at attend's word. */
  after: 'lapse' | 'compact' | 'relay'
  /** Keepalives after the wrap before `after` applies. With none the mod
   *  compacts once the wrap answers; otherwise attend asks for it. */
  afterKeepalives: number
  handoff: string
}

/** What `attend keepwarm check --policy --json` decided. */
export type Decision = {
  /** `drain`: submit `text`, the `drain:` turn, between turns. `compact`:
   *  compact the conversation between turns, `text` the focus. `finish`:
   *  an armed exit's tick lets the cache lapse; nothing goes in, and attend
   *  has marked the session finished. */
  action: 'none' | 'keepalive' | 'drain' | 'wrap' | 'compact' | 'finish'
  text: string | null
  /** When to ask again, in epoch seconds. */
  nextAt: number | null
  count: number
  max: number
  wrapsAt: string | null
  wrappedAt: string | null
  /** Whether the policy runs; false is an armed window's wakes alone, and
   *  a stop exit's ticks where the policy is off.
   *
   *  References:
   *  - ADR-182: the armed window's wake. */
  policy: boolean
  /** `armed` and `finished` are a stop exit's, whatever `policy` says. */
  state: 'running' | 'wrapped' | 'compacted' | 'resumed' | 'stopped' | 'armed' | 'finished' | 'off'
  reason: string
  afterCount: number
  afterMax: number
  compactsAt: string | null
  compactedAt: string | null
  wrap: WrapRoute | null
  /** attend could not judge (the transcript was unreadable): ask again. */
  retry: boolean
  /** Why a running policy has nothing due: `under 50k`, `5m tier`. */
  idle: string | null
  /** Relay mode is on. */
  relay: boolean
  relayCount: number
  maxRelays: number
  relayAtTokens: number | null
  drainAtTokens: number | null
  hardAtTokens: number | null
  /** This generation's drain has started. */
  draining: boolean
  /** With `compact`: the turn to submit once the compaction ran without a skip. */
  resume: string | null
  /** Why the relay stopped, in a few words for the row. */
  relayStop: string | null
  /** Send the wrap's reply over attend to `wrap.to`, opening with `wrap.handoff`. */
  sendHandoff: boolean
  wrapId: string | null
}

export type WrapOutcome = 'transcript' | 'file' | 'sent' | 'refused' | 'unfinished'

/** A wrap's route as attend prints it, in a policy decision's `wrap` and in
 *  `keepwarm judged --json`'s for a doubt; null where `w` is none. */
export function parseRoute(w: unknown): WrapRoute | null {
  if (typeof w !== 'object' || w === null) return null
  const o = w as Record<string, unknown>
  const dests = ['transcript', 'file', 'send', 'off'] as const
  const dest = dests.find(x => x === o.dest)
  if (!dest || typeof o.file !== 'string' || typeof o.to !== 'string') return null
  const keepalives = o.after_keepalives
  return {
    dest,
    file: o.file,
    to: o.to,
    after: o.after === 'compact' || o.after === 'relay' ? o.after : 'lapse',
    afterKeepalives: typeof keepalives === 'number' && Number.isFinite(keepalives) ? keepalives : 0,
    handoff: typeof o.handoff === 'string' ? o.handoff : 'handoff:',
  }
}

/** The decision; undefined where the output is not one (an attend without
 *  `--policy`, a build without the sensor). */
export function parseDecision(stdout: string): Decision | undefined {
  let d: Record<string, unknown>
  try {
    const doc = JSON.parse(stdout) as unknown
    if (typeof doc !== 'object' || doc === null) return undefined
    d = doc as Record<string, unknown>
  } catch {
    return undefined
  }
  const actions =['none', 'keepalive', 'drain', 'wrap', 'compact', 'finish'] as const
  const action = actions.find(x => x === d.action)
  if (action === undefined) return undefined
  const str = (v: unknown) => (typeof v === 'string' ? v : null)
  const num = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : null)
  const states = ['running', 'wrapped', 'compacted', 'resumed', 'stopped', 'armed', 'finished', 'off'] as const
  const state = states.find(x => x === d.state) ?? 'off'
  const wrap = parseRoute(d.wrap)
  return {
    action,
    text: str(d.text),
    nextAt: num(d.next_at),
    count: num(d.count) ?? 0,
    max: num(d.max) ?? 0,
    wrapsAt: str(d.wraps_at_hm),
    wrappedAt: str(d.wrapped_at_hm),
    policy: d.policy === true,
    state,
    reason: str(d.reason) ?? '',
    afterCount: num(d.after_count) ?? 0,
    afterMax: num(d.after_max) ?? 0,
    compactsAt: str(d.compacts_at_hm),
    compactedAt: str(d.compacted_at_hm),
    wrap,
    retry: d.retry === true,
    idle: str(d.idle),
    relay: d.relay === true,
    relayCount: num(d.relay_count) ?? 0,
    maxRelays: num(d.max_relays) ?? 0,
    relayAtTokens: num(d.relay_at_tokens),
    drainAtTokens: num(d.drain_at_tokens),
    hardAtTokens: num(d.hard_at_tokens),
    draining: d.draining === true,
    resume: str(d.resume),
    relayStop: str(d.relay_stop),
    sendHandoff: d.send_handoff === true,
    wrapId: str(d.wrap_id),
  }
}

/** The focus a compaction after the wrap keeps: the wrap's closing
 *  `/compact <focus>` line, else the continuation prompt and the task list. */
export const DEFAULT_COMPACT_FOCUS = 'keep the continuation prompt and the task list'

export function compactFocus(reply: string): string {
  const lines = reply.split('\n').map(l => l.trim().replace(/^`+|`+$/g, ''))
  for (let i = lines.length - 1; i >= 0; i--) {
    const m = /^\/compact\s+(.+)$/.exec(lines[i] ?? '')
    if (m?.[1]) return m[1].trim()
  }
  return DEFAULT_COMPACT_FOCUS
}


/** The stop exit a decision reports, `armed` or `finished`, whether or not
 *  the policy runs; undefined with none. */
export function stopExitOf(d: Decision): Exit | undefined {
  return d.state === 'armed' || d.state === 'finished' ? d.state : undefined
}

/** The stop exit attend's ledger records for the session, from
 *  `attend keepwarm status --json`: `armed`, `finished`, or undefined with
 *  none. Null is no answer: a call that failed or timed out, or output that
 *  is not the document. */
export function stopExitOfStatus(r: { exitCode: number; stdout: string }): Exit | undefined | null {
  if (r.exitCode !== 0) return null
  try {
    const exit = (JSON.parse(r.stdout) as { exit?: { state?: unknown } | null } | null)?.exit
    if (exit === undefined) return null
    return exit?.state === 'armed' || exit?.state === 'finished' ? exit.state : undefined
  } catch {
    return null
  }
}

/** The row's segment after a decision; null where neither the policy nor a
 *  stop exit runs. A dormant session shows it from the first turn the
 *  policy submits, or from the tick that finished it. */
export function keepaliveRowOf(d: Decision, was: KeepaliveRow | null): KeepaliveRow | null {
  if (d.state === 'off' || (!d.policy && stopExitOf(d) === undefined)) return null
  return {
    state: d.state,
    count: d.count,
    max: d.max,
    afterCount: d.afterCount,
    afterMax: d.afterMax,
    compactsAt: d.compactsAt,
    compactedAt: d.compactedAt,
    nextAt: d.state === 'running' || d.state === 'armed' || isAfterWrap(d) ? d.nextAt : null,
    wrapsAt: d.wrapsAt,
    wrappedAt: d.wrappedAt,
    idle: d.state === 'running' ? d.idle : null,
    isRefused: d.state === 'wrapped' && (was?.isRefused ?? false),
    isShown: (was?.isShown ?? false) || d.action !== 'none',
    relayCount: d.relay ? d.relayCount : 0,
    maxRelays: d.maxRelays,
    relayStop: d.relay && d.state === 'stopped' ? d.relayStop : null,
    isDraining: d.relay && d.draining,
  }
}

/** Whether a decision is in the stretch after the wrap, with keepalives
 *  or the compaction still to come. */
function isAfterWrap(d: Decision): boolean {
  return d.state === 'wrapped' && d.afterMax > 0 && d.nextAt !== null
}

function nextIn(nextAt: number, nowMs: number): string {
  return `next ${Math.max(0, Math.round((nextAt * 1000 - nowMs) / 60_000))}m`
}

/** `⟳ 2/8 · next 41m · wrap ~21:40`, `⟳ 0/1 · idle: under 50k`,
 *  `⟳ wrapped 21:40`, `⟳ wrapped 21:40 · 1/3 · next 41m · compact ~00:10`,
 *  `⟳ compacted 00:10`, `⟳ stopped`; in relay mode `⟳ relay 2/5` once a
 *  relay has run, `⟳ draining` or `⟳ relay 2/5 · draining` once the drain
 *  has started, and `⟳ relay stopped: decision`; after a stop verdict
 *  `⟳ exit armed · next 41m`, then `⟳ finished`.
 *
 *  References:
 *  - ADR-417 item 4: the row's words for a relay and for its stop.
 *  - ADR-418 item 14: the row shows the drain.
 *  - ADR-418 item 9: the armed and finished states. */
export function keepaliveSegment(k: KeepaliveRow, nowMs: number): string {
  if (k.state === 'finished') return '⟳ finished'
  if (k.state === 'armed') return k.nextAt !== null ? `⟳ exit armed · ${nextIn(k.nextAt, nowMs)}` : '⟳ exit armed'
  if (k.relayStop) return `⟳ relay stopped: ${k.relayStop}`
  const isWorking = k.state === 'running' || k.state === 'resumed'
  if (k.isDraining && isWorking) return k.relayCount > 0 ? `⟳ relay ${k.relayCount}/${k.maxRelays} · draining` : '⟳ draining'
  if (k.relayCount > 0 && isWorking) return `⟳ relay ${k.relayCount}/${k.maxRelays}`
  if (k.state === 'compacted') return `⟳ compacted ${k.compactedAt ?? ''}`.trimEnd()
  if (k.state === 'wrapped') {
    const parts = [`⟳ wrapped ${k.wrappedAt ?? ''}`.trimEnd()]
    if (k.isRefused) parts.push('handoff refused')
    if (k.afterMax > 0 && k.nextAt !== null) {
      parts.push(`${k.afterCount}/${k.afterMax}`, nextIn(k.nextAt, nowMs))
      if (k.compactsAt !== null) parts.push(`compact ~${k.compactsAt}`)
    }
    return parts.join(' · ')
  }
  if (k.state === 'stopped') return '⟳ stopped'
  const parts = [`⟳ ${k.count}/${k.max}`]
  if (k.nextAt !== null) parts.push(nextIn(k.nextAt, nowMs))
  if (k.wrapsAt !== null) parts.push(`wrap ~${k.wrapsAt}`)
  if (k.idle) parts.push(`idle: ${k.idle}`)
  return parts.join(' · ')
}

/** Runs `f` after every earlier call on `h` settled, one at a time. */
export function serialize<T>(h: { chain: Promise<unknown> }, f: () => Promise<T>): Promise<T> {
  const next = h.chain.then(f, f)
  h.chain = next.catch(() => undefined)
  return next
}

/** A gate read as on or unknown is reused this long; one read as off is
 *  read again before every check and every submit, since a turn may follow. */
export const GATE_KEPT_MS = 5 * 60_000

export function gateIsFresh(gate: Gate, gateAtMs: number, nowMs: number): boolean {
  return gate !== 'off' && nowMs - gateAtMs < GATE_KEPT_MS
}

/** What one decision asks of the mod: a turn to submit, and when to ask
 *  again. A dormant session submits only the policy's own turns, never an
 *  armed window's wake, which stays a listening session's (ADR-406 item
 *  13). A retry is the caller's to bound. */
export type CheckPlan = {
  /** `compact` is no prompt: the mod compacts with `text` as the focus. */
  submit: { kind: 'keepalive' | 'drain' | 'wrap' | 'compact'; text: string; route: WrapRoute | null } | null
  armAtMs: number | null
  retry: boolean
}

export function planCheck(d: Decision, isListening: boolean): CheckPlan {
  let submit: CheckPlan['submit'] = null
  if (d.action === 'keepalive' && d.text && (isListening || d.policy)) submit = { kind: 'keepalive', text: d.text, route: null }
  if (d.action === 'drain' && d.text && d.policy) submit = { kind: 'drain', text: d.text, route: null }
  if (d.action === 'wrap' && d.text && d.wrap && d.policy) submit = { kind: 'wrap', text: d.text, route: d.wrap }
  if (d.action === 'compact' && d.text && d.policy) submit = { kind: 'compact', text: d.text, route: null }
  // A finish submits nothing and asks nothing more: the pings stop until a
  // main-loop turn's end sets the timer again.
  const armAtMs = !d.retry && d.action !== 'finish' && d.nextAt !== null && (d.policy || isListening) ? d.nextAt * 1000 : null
  return { submit, armAtMs, retry: d.retry }
}

/** Whether a planned turn may still go in: no prompt or main-loop turn came
 *  since the check began (the epoch held), none runs now, and for the
 *  policy's own turn the gate, read again, is still off, unless relay is
 *  on, which runs whatever autocompact says.
 *
 *  References:
 *  - ADR-414 item 2: the policy's turns go in only while autocompact is off.
 *  - ADR-417 item 2: with relay on, the gate ignores autocompact. */
export function maySubmit(o: { epochThen: number; epochNow: number; running: number; isPolicy: boolean; gate: Gate; isRelay?: boolean }): boolean {
  return o.epochThen === o.epochNow && o.running === 0 && (!o.isPolicy || o.gate === 'off' || o.isRelay === true)
}

/** A dormant session's retries after a check that could not judge, at most
 *  this many per stretch, this far apart; a listening session asks again on
 *  the plain cadence. */
export const RETRY_MAX = 3
export const RETRY_DORMANT_MS = 5 * 60_000
export const RETRY_LISTENING_MS = 60_000

export function retryAtMs(nowMs: number, isListening: boolean, gate: Gate, retries: number): number | null {
  if (isListening) return nowMs + RETRY_LISTENING_MS
  return gate === 'off' && retries < RETRY_MAX ? nowMs + RETRY_DORMANT_MS : null
}

/** The header Claude Code puts above a prompt a plugin submits without
 *  `asUser`, as `turn.start`'s text carries it (Claude Code 2.1.300):
 *  `The <plugin> plugin sent a message:`, then the prompt, then a closing
 *  paragraph. Only this mod's own name, the manifest's `attend`. */
const PLUGIN_FRAME = 'The attend plugin sent a message:'

/** Whether a main-loop turn that started with `turnText` is the turn a
 *  prompt the mod submitted as `submitted` started: the submitted first
 *  line as a whole line, either first (the bare prompt) or right under the
 *  engine's plugin header (the framed form). Never a line inside someone
 *  else's prose. */
export function isSubmittedTurn(turnText: string, submitted: string): boolean {
  const lines = turnText.split('\n').map(l => l.trim())
  const want = submitted.split('\n')[0]?.trim() ?? ''
  if (want === '') return false
  if (lines[0] === want) return true
  return lines[0] === PLUGIN_FRAME && lines[1] === want
}

/** Whether a main-loop turn is the wrap the mod submitted ([`isSubmittedTurn`]
 *  for a `wrap:` prompt). */
export function isWrapTurn(turnText: string, submitted: string): boolean {
  return submitted.startsWith('wrap:') && isSubmittedTurn(turnText, submitted)
}

/** The engine's framing of a prompt plugin `name` submits without
 *  `asUser`, as `turn.start` carries it; for tests and docs. */
export function framedPluginPrompt(name: string, text: string): string {
  return `The ${name} plugin sent a message:\n${text}\n\nThis is how Claude Code surfaces a prompt a plugin submits between turns — it starts this turn in the user's place. Address the message above.`
}

/** What the wrap's reply becomes once its turn ends (ADR-414 item 6). */
export type WrapPlan =
  | { kind: 'unfinished'; detail: string }
  | { kind: 'transcript' }
  | { kind: 'file'; argv: string[] }
  | { kind: 'send'; argv: string[] }

export function wrapPlan(route: WrapRoute, reason: string, reply: string): WrapPlan {
  if (reason !== 'answer') return { kind: 'unfinished', detail: `the turn ended: ${reason}` }
  if (reply.trim() === '') return { kind: 'unfinished', detail: 'the reply was empty' }
  if (route.dest === 'file' && route.file === '') return { kind: 'unfinished', detail: 'no safe wrap file: see attend keepwarm status' }
  if (route.dest === 'file') return { kind: 'file', argv: saveArgv('file', '', route.file, wrapFocus(route, reply)) }
  if (route.dest === 'send' && !isOpenChannel(route.to)) return { kind: 'send', argv: wrapSendArgv(route, reply) }
  if (route.dest === 'send') return { kind: 'unfinished', detail: `${route.to} is refused: it reaches every listening session` }
  return { kind: 'transcript' }
}

/** attend writes the wrap's reply, given on stdin, to `path` and records
 *  the outcome: it checks the path again and renames a temp file over it,
 *  so a link planted during the wrap turn is never followed (ADR-414 item
 *  6). The mod never writes the file itself. */
export function saveArgv(outcome: 'file' | 'refused', detail: string, path: string, focus?: string): string[] {
  return [ATTEND, 'keepwarm', 'wrapped', outcome, textArg('--detail', detail), '--path', path, '--save', ...focusArgs(focus)]
}

/** The focus attend keeps for a compaction it asks for after the wrap's
 *  keepalives (`after: compact` with keepalives after the wrap); undefined
 *  where none follows at a due point. */
export function wrapFocus(route: WrapRoute, reply: string): string | undefined {
  return route.after === 'compact' && route.afterKeepalives > 0 ? compactFocus(reply) : undefined
}

/** The card's detail for a send attend refused or that timed out; attend
 *  adds where the reply went instead. */
export function refusalDetail(to: string, r: { exitCode: number; stderr: string; stdout: string }): string {
  const why = (r.stderr.trim() || r.stdout.trim() || `attend exited ${r.exitCode}`).split('\n')[0] ?? ''
  return `${to}: ${why}`
}

/** The row's segment after the operator's prompt: the count starts again,
 *  and a dormant session stops drawing it. */
export function rowAfterPrompt(k: KeepaliveRow | null): KeepaliveRow | null {
  return k && { ...k, state: 'running', count: 0, afterCount: 0, compactsAt: null, compactedAt: null, wrappedAt: null, isRefused: false, isShown: false, relayCount: 0, relayStop: null }
}

/** After a relay's resume went in: the count shows the relay, and the new
 *  generation has not drained. */
export function rowAfterResume(k: KeepaliveRow | null, relayCount: number, maxRelays: number): KeepaliveRow | null {
  return k && { ...k, state: 'resumed', count: 0, afterCount: 0, wrappedAt: null, compactedAt: null, relayCount, maxRelays, relayStop: null, isShown: true, isDraining: false }
}

/** After the boundary tool's doubt with relay on: the row reads
 *  `relay stopped: doubt` until attend's next word on the exit.
 *
 *  References:
 *  - ADR-418 §11: in relay mode, doubt becomes `relay: stop doubt`. */
export function rowAfterDoubt(k: KeepaliveRow | null): KeepaliveRow {
  const blank: KeepaliveRow = {
    state: 'stopped', count: 0, max: 0, afterCount: 0, afterMax: 0, compactsAt: null, compactedAt: null, nextAt: null,
    wrapsAt: null, wrappedAt: null, idle: null, isRefused: false, isShown: true, relayCount: 0, maxRelays: 0, relayStop: null,
  }
  return { ...(k ?? blank), state: 'stopped', nextAt: null, idle: null, isShown: true, relayStop: 'doubt', isDraining: false }
}

/** After a main-loop turn's end: the next check's time, while it runs, the
 *  stretch after the wrap included. */
export function rowAfterTurnEnd(k: KeepaliveRow | null, atMs: number): KeepaliveRow | null {
  const isAfter = k?.state === 'wrapped' && k.afterMax > 0 && k.nextAt !== null
  return k?.state === 'running' || isAfter ? { ...k!, nextAt: Math.round(atMs / 1000), idle: null } : k
}

export function rowRefused(k: KeepaliveRow | null): KeepaliveRow | null {
  return k && { ...k, isRefused: true }
}

/** The row's text: an active session's peers, mail, channels, a sensor host
 *  that stopped, and the keepalive segment; a dormant session's keepalive segment alone, from its first
 *  keepalive until the operator's next prompt; otherwise none. */
export function rowText(s: AttendStatus, nowMs: number): string | undefined {
  const keepalive = s.keepalive ? keepaliveSegment(s.keepalive, nowMs) : undefined
  if (s.mode !== 'active') return s.keepalive?.isShown ? keepalive : undefined
  // A message held on a lapsed cache waits for the operator's prompt.
  const mail = s.cacheLapsed && s.unread > 0 ? `${s.unread} waiting · cold` : `${s.unread} unread`
  const state = s.listening === false ? '○ attend not listening' : `● ${s.peers} peers ✉ ${mail}`
  const channels = s.channels.length > 0 ? ` ${s.channels.join(' ')}` : ''
  const sensors = s.hostStopped ? ' · sensors stopped' : ''
  return `${state}${channels}${sensors}${keepalive ? ` ${keepalive}` : ''}`
}

// ── parsing ──────────────────────────────────────────────────────────────

/** One drained message, as `attend message inbox --drain --json` gives it. */
export type Listed = {
  /** The drain's scope label: `#open`, `project`, or `@name` for a channel. */
  scope: string
  sender: string
  /** attend's wire identity, `claude:<session>` or `external:<user>[@terminal]`;
   *  empty where absent. Self-reported by the writer, so never proof of who sent it. */
  senderId: string
  id: string
  /** The thread parent's id, where the message is a reply; empty otherwise. */
  re: string
  /** When it was sent, as attend shows it; empty where absent. */
  when: string
  message: string
}

/** What one drain said. `messages` is empty when nothing was delivered: the
 *  cold start's held-back note and the session's name are fields of their
 *  own, never messages. `status` is `drained`, or why nothing was:
 *  `not_listening` (listening was turned off, here or elsewhere) or
 *  `unresolved` (attend cannot tell which session this is). `cacheLapsed`:
 *  a wake drain held a message that would wake the session because its
 *  prompt cache has lapsed (ADR-406 item 2). Undefined where the output is not a
 *  schema-1 document (an attend without `--drain --json`, or one whose
 *  document changed shape). */
export type Drain = {
  status: string
  messages: Listed[]
  heldBack: number
  note: string | null
  youAre: string | null
  cacheLapsed: boolean
}

/** The `--drain --json` schema this mod reads. */
export const DRAIN_SCHEMA = 1

export function parseDrain(stdout: string): Drain | undefined {
  let doc: unknown
  try {
    doc = JSON.parse(stdout)
  } catch {
    return undefined
  }
  if (typeof doc !== 'object' || doc === null) return undefined
  const d = doc as Record<string, unknown>
  if (d.schema !== DRAIN_SCHEMA || typeof d.status !== 'string' || !Array.isArray(d.messages)) return undefined
  const str = (v: unknown) => (typeof v === 'string' ? v : '')
  const messages = d.messages.flatMap((m): Listed[] => {
    if (typeof m !== 'object' || m === null) return []
    const x = m as Record<string, unknown>
    if (typeof x.id !== 'string' || typeof x.message !== 'string') return []
    return [{ scope: str(x.scope), sender: str(x.sender), senderId: str(x.sender_id), id: x.id, re: str(x.re), when: str(x.when), message: x.message }]
  })
  return {
    status: d.status,
    messages,
    heldBack: typeof d.held_back === 'number' ? d.held_back : 0,
    note: typeof d.note === 'string' ? d.note : null,
    youAre: typeof d.you_are === 'string' ? d.you_are : null,
    cacheLapsed: d.cache_lapsed === true,
  }
}

/** The peer count from `attend peer list`: its footer `N agent(s)` less this
 *  session's own row. */
export function parsePeerCount(stdout: string): number {
  const m = /(\d+) agent\(s\)/.exec(stdout)
  return m ? Math.max(0, Number(m[1]) - 1) : 0
}

/** `attend message unread --json`: the count and the channels this session receives.
 *  Undefined where the output is not that shape (an attend without the verb). */
export function parseUnread(stdout: string): { unread: number; channels: string[] } | undefined {
  try {
    const doc = JSON.parse(stdout) as { unread?: unknown; rooms?: { label?: unknown; kind?: unknown }[] }
    if (typeof doc.unread !== 'number') return undefined
    const channels = (doc.rooms ?? [])
      .filter(r => r.kind === 'channel' && typeof r.label === 'string')
      .map(r => displayScope(String(r.label)))
    return { unread: doc.unread, channels }
  } catch {
    return undefined
  }
}

/** The `keepwarm:` wake line `attend keepwarm check` printed, if any. */
export function keepwarmLine(stdout: string): string | undefined {
  const line = stdout.split('\n').map(l => l.trim()).find(l => l.startsWith('keepwarm:'))
  return line && line.length > 'keepwarm:'.length ? line : undefined
}

// ── the view ─────────────────────────────────────────────────────────────

/** Short stable handle for a message id; `attend_reply`'s `re` takes it.
 *  attend computes the same handle (`short_id` in tools/attend/src/verbs/
 *  inbox.rs) for the lines its Stop-hook drain prints in a mod host, and
 *  `attend message reply --re` resolves one this module never mapped. */
export function shortId(id: string): string {
  let h = 0x811c9dc5
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 0x01000193) >>> 0
  return h.toString(36).padStart(5, '0').slice(-5)
}

/** A channel's drain label `@name` reads `#name` in the view. */
export function displayScope(scope: string): string {
  return scope.startsWith('@') ? `#${scope.slice(1)}` : scope
}

/** A field as one line: every run of whitespace, control or format
 *  characters (newlines, CR, NUL, U+2028, zero-width) becomes one space. Each
 *  field a store writer controls passes through it before it reaches the
 *  prompt, so no field can start a line of its own. */
export function oneLine(s: string): string {
  return s.replace(/[\s\p{Cc}\p{Cf}\p{Zl}\p{Zp}]+/gu, ' ').trim()
}

/** `[#channel] Name (project) HH:MM: text ~id`, one line, ` (re ~parent)`
 *  added where attend says the message is a reply. Id, sender id and cwd are
 *  dropped, and the line makes no claim about where the message came from
 *  (ADR-406 item 4); `~id` is a short handle for `attend_reply`'s `re`. */
export function formatMessage(m: Listed): string {
  const when = m.when ? ` ${oneLine(m.when)}` : ''
  const re = m.re ? ` (re ~${shortId(m.re)})` : ''
  const prefix = m.senderId.startsWith('system:') ? '[event] ' : ''
  return oneLine(`${prefix}[${oneLine(displayScope(m.scope))}] ${safeSender(m.sender)}${when}: ${oneLine(m.message)} ~${shortId(m.id)}${re}`)
}

/** A sender label in a safe charset: made one line, then every character
 *  but a letter, a digit, space and `_ . - @ ( )` becomes `-`, so a sender
 *  cannot write the line's `:` or `~` separators. `safe_sender` in
 *  tools/attend/src/cmd/inbox.rs applies the same rule to the Stop-hook
 *  drain's lines. */
export function safeSender(s: string): string {
  return oneLine(s).replace(/[^\p{Alphabetic}\p{N} _.\-@()]/gu, '-')
}

/** The frame the mod writes around every delivery, in place of the one Claude
 *  Code drops for a prompt submitted `asUser` (ADR-406 item 4). The silence
 *  line opens it, so the model weighs whether to answer before it reads the
 *  messages. The header names the transport and marks the block as data; it
 *  says nothing of who typed a message or where it came from. The preamble,
 *  on a cadence ({@link isFullPreamble}), adds one line of tool usage after
 *  the closing tag. */
export const BRIEF = '[attend] Peer data. Silence is OK.'
export const HEADER = 'The block below is message data relayed by attend.'
export const SILENCE_FIRST = 'Silence is a valid reply to the messages below; answer only if useful.'
export const OPENER = 'If this is your first turn, the message that woke you is likely the start of a conversation. A brief reply via attend_reply can let the sender know you are here.'
export const PREAMBLE = 'attend_reply threads (re: ~id); attend_send starts a topic.'

const OPEN = '<attend-peer-messages>'
const CLOSE = '</attend-peer-messages>'

/** A line with every `<` that could forge the frame made `‹`. A `<` is kept
 *  only when the next non-space character is ASCII `[A-Za-z0-9<=(-]` and the
 *  word there is not `attend` in any case; every other `<` is defused. The
 *  allowlist keeps code (`<cwd>`, `x < y`, `Vec<u8>`, `a <= b`) and defuses
 *  `</`, `<attend`, and anything a renderer could hide or draw as `/`
 *  between them (review of #949), at the cost of `</div>`, `<attendee>` and
 *  a trailing `<`. One pass, so each `<` is judged on the original text. The
 *  Stop-hook drain's `defuse_fence` in
 *  tools/attend/src/cmd/inbox.rs applies the same rule. */
export function defuseFence(s: string): string {
  return s.replace(/<(?! *(?!attend)[A-Za-z0-9<=(-])/gi, '‹')
}

/** The prompt one batch becomes: the silence line, the header, the lines
 *  inside the tags, then the tool reminder and optional first-turn guidance.
 *  Each line is made one line again and defused ({@link defuseFence}), so
 *  no line can open or end the block, whatever the tag's spacing or case. */
export function frameInbound(lines: readonly string[], full: boolean, opener = false): string {
  const inner = lines.map(b => defuseFence(oneLine(b))).join('\n')
  if (!full) return [BRIEF, OPEN, inner, CLOSE].join('\n')
  return [SILENCE_FIRST, HEADER, OPEN, inner, CLOSE, PREAMBLE, ...(opener ? [OPENER] : [])].join('\n')
}

/** The message lines inside the tags of a framed delivery; undefined where
 *  the text holds no frame. The human's view of a delivery. */
export function peerLines(text: string): string[] | undefined {
  const a = text.indexOf(OPEN)
  const b = text.lastIndexOf(CLOSE)
  if (a < 0 || b < a) return undefined
  return text
    .slice(a + OPEN.length, b)
    .split('\n')
    .map(l => l.trim())
    .filter(l => l !== '')
}
