// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

// attend's agent-facing driver in Claude Code.
//
// Dormant is plain Claude Code: one tool, `attend_listen`, and no polling,
// delivery or row of this module's. A session is active from session start
// when its project resolves `attend.listening: active` through the ways
// config, or from the agent's attend_listen call; it stays active until
// Claude Code exits. While active the mod polls attend, delivers peer
// messages as framed turns, serves the send/reply/join/peers tools, draws one
// status row, drives keepwarm, and keeps the session's sensor host running.
//
// The continuity policy runs in every interactive
// session with the mod, dormant ones included, while autocompact is off or
// relay is on: attend judges, and this module supplies the operator's
// prompts, the autocompact gate, the context fill and the wrap's relay
// marker, submits the keepalive, wrap and resume turns, compacts, and
// routes the wrap's reply. A dormant session polls nothing, delivers
// nothing and joins nothing for it: one timer, set again at each main-loop
// turn's end. Where the policy applies, it drives every cache wake,
// keepwarm's armed windows included.
//
// Every message travels through attend's signal store by the attend CLI, as
// an argv array with no shell. The mod never uses $.session.send.
//
// References:
// - ADR-406: the attend mod as attend's driver in Claude Code.
// - ADR-414: the keepalive policy, which is the continuity policy's idle path.
// - ADR-417: relay mode and the context fill trigger of the continuity policy.
// - ADR-182: keepwarm's cache wakes and the windows that arm them.
// - ADR-416 item 2: the sensor host the mod spawns for a listening session.

import { atom, read, update } from 'claude-code'
import type { EngineInterface, ProcessRunResult, PromptSubmitInput, PromptSubmitResult, Register, Timer } from 'claude-code'

import type { AttendStatus, KeepaliveRow, MoveRecord } from '../types/index.d.ts'
import { adoptMove, claimGaveUp, claimMove, readOutcome, recordMove, recordOf } from './move.ts'
import type { Move } from './move.ts'
import {
  ACTIVE_TOOLS,
  CONFIG_SECTIONS,
  DEFAULT_CONFIG,
  configNotice,
  DORMANT_REFUSAL,
  OPERATOR_ORIGINS,
  WRITE_FAILED,
  canListenLater,
  isNotListening,
  LISTEN_AGAIN_ARGV,
  listenResult,
  toolResult,
  LISTEN_TOOL,
  BEAT_ARGV,
  PLAIN_BEAT_ARGV,
  DRAIN_ARGV,
  DRAINED_ARGV,
  KEEPWARM_CHECK_ARGV,
  KEEPWARM_EXIT_ARGV,
  LISTEN_OFF_ARGV,
  LISTEN_ON_ARGV,
  PEERS_ARGV,
  UNREAD_ARGV,
  WAKE_DRAIN_ARGV,
  configArgv,
  formatMessage,
  frameInbound,
  compactFocus,
  compactedArgv,
  lapseEventsArgv,
  goalArgv,
  isOpenChannel,
  nativeThresholdFrom,
  drainAtTokens,
  relayMarkerOf,
  relayStopOf,
  resumedArgv,
  rowAfterDoubt,
  rowAfterResume,
  stoppedArgv,
  wrapSendArgv,
  endedArgs,
  isResetTaken,
  isEndRefused,
  isUnknownFlag,
  WRAPPED_HELP_ARGV,
  isWriteFailed,
  skillsFrom,
  wrapFocus,
  firstCheckMs,
  isContextReset,
  gateFrom,
  gateIsFresh,
  isWrapTurn,
  maySubmit,
  planCheck,
  refusalDetail,
  resetArgv,
  saveArgv,
  retryAtMs,
  rowAfterPrompt,
  rowAfterTurnEnd,
  rowRefused,
  rowText,
  serialize,
  wrapPlan,
  isFullPreamble,
  joinArgv,
  agentsInFlight,
  stopExitOf,
  stopExitOfStatus,
  isJudgedArming,
  keepaliveApplies,
  keepaliveRowOf,
  parseDecision,
  policyArgv,
  wrappedArgv,
  keepwarmLine,
  oneLine,
  parseConfig,
  parseDrain,
  parsePeerCount,
  parseUnread,
  peerLines,
  pollInterval,
  replyArgv,
  sendArgv,
  shortId,
} from './lib.ts'
import type { BoundaryCompaction, Decision, Exit, Fill, Gate, Keepalive, Listed, Mod, ModConfig, RelayTrigger, WrapOutcome, WrapRoute } from './lib.ts'
import {
  BOUNDARY_TOOL,
  BRIEF_ARGV,
  briefArgv,
  handoffPathArgv,
  handoffPathFailure,
  handoffPathRefusal,
  parseHandoffPath,
  agentLines,
  answerOf,
  boundaryInput,
  boundaryResult,
  followRecord,
  hasTasks,
  isBusy,
  briefInput,
  doubtOf,
  drainsNow,
  finishedTaskIds,
  handoffCarries,
  inFlightOf,
  judgeArgv,
  judgedArgv,
  parseArgv,
  parseBrief,
  parseJudgeOut,
  parseRecorded,
  refusalOf,
  refusedResult,
  relaysOf,
  requestOf,
  settle,
  taskLines,
  withEnded,
  wrapFirst,
} from './boundary.ts'
import type { AfterCompact, HandoffSent, InFlight, Judged } from './boundary.ts'
import { claudePid, cuesIn, hostArgv, hostEndText, hostOfRecord, hostRecord, hostSpecFor, isHostRefused, respawnAfterExit, HOST_EXIT_WAIT_MS, HOST_RESPAWN_MS, HOST_RESPAWNS } from './host.ts'
import type { HostChild, HostEnd, HostSpec } from './host.ts'


type $ = EngineInterface

const DEFAULTS = {
  mode: 'dormant',
  listening: null,
  peers: 0,
  unread: 0,
  channels: [],
  deliveries: 0,
  afterCompaction: false,
  turnsSinceFull: 0,
  sinceCompaction: null,
  startedAtMs: null,
  heldNote: null,
  cacheLapsed: false,
  keepalive: null,
  move: null,
  hostStopped: false,
  hostFor: null,
} satisfies AttendStatus

const status = atom({ plugin: 'attend', key: 'status' } as const, DEFAULTS)

// Tools are listed as mcp__attend__<name>; the matchers below spell them out,
// so the validator can read them.
const PLUGIN = 'attend'


// A drain that finds messages waits this long and drains again, so a burst
// arrives as one turn.
const BATCH_MS = 2_000
// The peer count and the keepwarm check run at most this often.
const PEERS_EVERY_MS = 30_000
const KEEPWARM_EVERY_MS = 60_000
// The heartbeat is touched this often, a third of attend's 90 s liveness
// grace (ADR-129), during a turn and at the slow interval alike.
const BEAT_EVERY_MS = 30_000
// Polls that retry a batch whose submit failed before it is let go.
const SUBMIT_TRIES = 3
// The $.store key naming the sessions that listened where the project's
// config would not start them listening, newest last, so a resume of one
// comes back listening (ADR-411).
const LISTENED = 'listened'
const LISTENED_KEPT = 50
// A /clear or a /resume tells attend the id that goes on after this long.
const RELISTEN_MS = 1_000
// A reset or a read of the ledger that attend did not answer is repeated
// after the first wait, and each later wait is twice the last, up to the
// longest.
const ASK_FIRST_MS = 5_000
const ASK_MAX_MS = 10 * 60_000
// The keepalive policy: a gate read as on or unknown is read again after
// this long, one read as off before every check, since a turn may follow
// it; the check reads the transcript and the settings through ways; the
// first check waits until session start has set the session listening or
// dormant; a check that could not run asks again.
const POLICY_TIMEOUT_MS = 30_000
const POLICY_START_MS = 1_000
// A submitted wrap whose turn has not started after this long, or has not
// answered by the time the cache lapses, is reported unfinished.
const WRAP_START_MS = 10 * 60_000
const WRAP_LAPSE_MS = 60 * 60_000
// A relay wrap's answer, a fill past relay's threshold, or a stop line is
// judged this long after the turn's end, between turns.
const RELAY_CHECK_MS = 1_000
// The boundary tool's calls: the brief's probes take about 2 s and 250 ms
// of grace for each that hangs; ways waits out the judgement's deadline on
// a key engine; the parse reads one answer.
const BRIEF_TIMEOUT_MS = 8_000
/** How long `ways handoff path` may take. */
const HANDOFF_PATH_TIMEOUT_MS = 5_000
const JUDGE_TIMEOUT_MS = 60_000
const PARSE_TIMEOUT_MS = 15_000

// agent-ways theme (tools/agent-theme/themes/agent-ways.theme).
const SUBTLE = '#3a3a3c'
const FG = '#d0d0d0'

async function readStatus($: $): Promise<AttendStatus> {
  return { ...DEFAULTS, ...(await read($, status)) }
}

async function updateStatus($: $, f: (s: AttendStatus) => AttendStatus) {
  await update($, status, s => f({ ...DEFAULTS, ...s }))
}

/** One CLI call; a command that cannot start reads as exit 127. */
async function run($: $, argv: readonly string[], timeoutMs = 15_000, stdin?: string): Promise<ProcessRunResult> {
  try {
    return await $.process.run(argv, stdin === undefined ? { timeoutMs } : { timeoutMs, stdin })
  } catch (err) {
    return { exitCode: 127, stdout: '', stderr: String(err), isStdoutTruncated: false, isStderrTruncated: false }
  }
}

/** Whether this process has said that ways could not answer for its
 *  settings: said once, not at every read. */
let configNoticeShown = false

async function readConfig($: $, cwd: string): Promise<ModConfig> {
  let r = await run($, configArgv(cwd), 10_000)
  // Exit 2: a ways from before the core names has no such section.
  if (r.exitCode === 2) r = await run($, configArgv(cwd, CONFIG_SECTIONS[1]), 10_000)
  if (r.exitCode === 0) return parseConfig(r.stdout)
  const notice = configNotice(r.exitCode)
  if (notice && !configNoticeShown) {
    configNoticeShown = true
    await $.ui.toast(notice)
  }
  return { ...DEFAULT_CONFIG }
}

async function registerListen($: $) {
  await $.tool.register(LISTEN_TOOL)
}

/** The tools of an active session. Registering one again with the same
 *  spec changes nothing, so every path that finds the session active
 *  registers them, a reloaded module's session.start included. */
async function registerActiveTools($: $) {
  for (const tool of ACTIVE_TOOLS) await $.tool.register(tool)
}

/** Tells attend this session is listening, with the mod as its host; the
 *  next drain applies the cold-start rule: what was addressed to the project
 *  since this Claude Code process started arrives, and what `#open` and the
 *  channels carry from now on. An answer that can change is owed: the poll
 *  asks again ({@link canListenLater}). */
async function listenOn($: $, mod: Mod): Promise<ProcessRunResult> {
  const r = await run($, LISTEN_ON_ARGV)
  mod.isListenOwed = canListenLater(r)
  if (r.exitCode === 0) endWaits(mod.ka)
  await updateStatus($, s => ({ ...s, listening: r.exitCode === 0 }))
  return r
}

/** Asks again for the listening attend could not give. attend checks and
 *  enrolls in one step: where listening was turned off since, it stays off,
 *  and the request is dropped for good. So it is with an attend that cannot
 *  check, which refuses the flag. A failed write settles nothing: the
 *  session is known by then, and the next poll asks once more. */
async function listenAgain($: $, mod: Mod) {
  const r = await run($, LISTEN_AGAIN_ARGV)
  // An attend_listen call settled it while attend answered.
  if (!mod.isListenOwed || canListenLater(r) || r.exitCode === WRITE_FAILED) return
  mod.isListenOwed = false
  // attend knows the session now, so its ledger can answer.
  if (r.exitCode === 0) endWaits(mod.ka)
  if (r.exitCode !== 0 || isNotListening(r.stdout)) return
  mod.isListeningOff = false
  await updateStatus($, s => ({ ...s, listening: true }))
  syncHost(mod)
}

/** The sessions that listened, newest last, as $.store holds them. */
async function readListened($: $): Promise<string[]> {
  const v = await $.store.get(LISTENED)
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []
}

/** Whether the project's config starts this session listening on its own,
 *  so a resume of it needs no record. */
function startsActive(mod: Mod): boolean {
  return mod.config.listening === 'active' && mod.canPoll
}

/** Records that session `id` listened, keeping the newest LISTENED_KEPT,
 *  where the config would not reproduce it and the record does not list it
 *  already. $.store has no versioned write, so two processes recording at
 *  once can lose one id; writing this rarely keeps that window small. The
 *  record serves a later resume and never this session: a store that fails
 *  is logged and the session goes on. */
async function rememberListening($: $, mod: Mod, id: string) {
  if (startsActive(mod)) return
  try {
    const ids = await readListened($)
    if (ids.includes(id)) return
    ids.push(id)
    await $.store.set(LISTENED, ids.slice(-LISTENED_KEPT))
  } catch (err) {
    $.ui.log(`attend: could not record this session for a resume: ${String(err)}`)
  }
}

/** Sends attend the reset of the operator's prompt at `atMs`. A prompt clears
 *  the stop exit and the pending relay wrap the mod knows of, so one that
 *  stands was recorded after it. attend 2.1.2 and earlier would clear that
 *  too, so there the reset is dropped: nothing is owed, the policy checks go
 *  on, and a stop finishes the session. Whether attend compares the times is
 *  asked until attend answers once; a call with no answer drops this reset, as
 *  that loses no stop, and the next one asks again. */
async function sendReset($: $, ka: Keepalive, atMs: number): Promise<ProcessRunResult | 'dropped'> {
  if (ka.exit !== undefined || ka.isRelayPending) {
    if (ka.isDated === undefined) {
      const help = await run($, WRAPPED_HELP_ARGV)
      if (help.exitCode === 0) ka.isDated = /--at\b/.test(help.stdout)
    }
    if (!ka.isDated) return 'dropped'
  }
  return run($, resetArgv(atMs / 1000))
}

/** Brings attend's ledger and the mod into step: first the reset of an
 *  operator prompt attend has not taken, then the stop exit the ledger still
 *  holds, which an earlier process of a resumed session may have recorded.
 *  The ledger compares the two times, so after the reset what it holds is
 *  the truth. A call with no answer is repeated, by whatever asks next once
 *  the wait is over: a poll, a policy check, a main-loop turn's end or a
 *  prompt. The waits double from ASK_FIRST_MS to ASK_MAX_MS, so an attend
 *  that is gone costs one call in ten minutes. Nothing is asked while a
 *  /clear or a /resume settles.
 *
 *  It runs on the keepalive chain, so a caller on the chain must not await
 *  it.
 *
 *  References:
 *  - ADR-418 item 9: an operator prompt disarms the exit. */
async function settleLedger($: $, mod: Mod) {
  const ka = mod.ka
  if (ka.isExitRead && ka.owedResetMs === undefined) return
  await serialize(ka, async () => {
    const now = await $.clock.now()
    if (!mod.isInteractive || mod.config.keepwarm !== 'on' || mod.move || mod.gaveUp || now < ka.askAtMs) return
    const generation = ka.generation
    const wait = () => {
      ka.askWaitMs = Math.min(Math.max(ka.askWaitMs * 2, ASK_FIRST_MS), ASK_MAX_MS)
      ka.askAtMs = now + ka.askWaitMs
    }
    const at = ka.owedResetMs
    if (at !== undefined) {
      const r = await sendReset($, ka, at)
      if (generation !== ka.generation) return
      if (r !== 'dropped' && !isResetTaken(r)) {
        // Said once: an operator away finds no other sign that keepwarm stands
        // still. attend that does not know the session yet needs no word.
        if (ka.applies && !ka.isHoldSaid && (isWriteFailed(r) || !canListenLater(r))) {
          ka.isHoldSaid = true
          $.ui.log(`attend: could not record your last prompt (${oneLine(r.stderr) || `exit ${r.exitCode}`}); keepwarm sends nothing until it can`)
        }
        return wait()
      }
      ka.isHoldSaid = false
      // A later prompt owes a reset of its own.
      if (ka.owedResetMs === at) ka.owedResetMs = undefined
    }
    if (!ka.isExitRead) {
      const exit = stopExitOfStatus(await run($, KEEPWARM_EXIT_ARGV))
      // An answer from before a prompt is stale: the prompt asks again.
      if (generation !== ka.generation || ka.owedResetMs !== undefined) return
      if (exit === null) return wait()
      ka.isExitRead = true
      if (exit !== undefined) {
        setExit(mod, exit)
        await armKeepalive($, mod, now + POLICY_START_MS)
      }
    }
    ka.askWaitMs = 0
  }).catch(() => {
    // The module unloaded, which refuses its calls.
  })
}

/** Makes session `id` active for the rest of the process: listening, the
 *  poll, the sensor host, and the record a resume reads; the caller has
 *  registered the tools. Idempotent. `isAsked` is the agent's attend_listen
 *  call, which also starts a host that stopped. Returns attend's answer to
 *  `listen on`. */
async function activate($: $, mod: Mod, id: string, isAsked = false): Promise<ProcessRunResult> {
  mod.active = true
  let r: ProcessRunResult
  try {
    mod.config = await readConfig($, mod.cwd)
    mod.canPoll = mod.canPoll || mod.config.headlessPoll
    // The config read again may change whether the policy applies: one judge
    // per ledger, the policy's timer or the poll's plain check.
    const didApply = mod.ka.applies
    await settleLedger($, mod)
    mod.ka.applies = keepaliveApplies(mod.config, mod.isInteractive, mod.ka.exit !== undefined)
    mod.ka.relay = mod.config.relay
    if (mod.ka.applies && !didApply) await armKeepalive($, mod, (await $.clock.now()) + POLICY_START_MS)
    if (!mod.ka.applies) mod.ka.timer?.cancel()
    mod.lastActivityMs = await $.clock.now()
    await updateStatus($, s => ({ ...s, mode: 'active' as const }))
    r = await listenOn($, mod)
  } finally {
    mod.isRelistening = false
  }
  // The host for this id, once attend has the session listening. A reload
  // takes up the host $.state kept, and a /clear's move gives a new id the
  // old one to move the stores from. A host that stopped starts again when
  // the agent asks; its respawns keep their window, so one that keeps dying
  // stops again.
  const kept = hostOfRecord((await readStatus($)).hostFor)
  await setHostFor($, mod, hostSpecFor(id, mod.hostFor, kept, mod.move ?? mod.gaveUp))
  if (isAsked) mod.isHostStopped = false
  mod.isListeningOff = r.exitCode !== 0
  syncHost(mod)
  await rememberListening($, mod, id)
  if (mod.canPoll) {
    startTicker($, mod)
    $.clock.after(0, () => void tick($, mod, true))
  }
  return r
}

// ── following a /clear or an in-session /resume (move.ts) ──────────────
//
// The watch runs here, in the hooks module's own file, since the engine
// follows `$` only into functions declared in it; move.ts holds the state
// and its rules. watchMove runs on session.start's `$` (mod.startWatch), as
// session.end's bound aborts the waits of its own.

/** Starts the watch of the module's move: the hold at once, so a reload
 *  finds the move, then the reads on the backoff. One timer at a time. */
function watchMove($: $, mod: Mod) {
  const m = mod.move
  if (!m) return
  m.timer?.cancel()
  m.timer = $.clock.after(0, () => void holdFirst($, mod, m))
}

async function holdFirst($: $, mod: Mod, m: Move) {
  if (mod.move !== m) return
  try {
    await holdMove($, mod, recordOf(m))
  } catch {
    // Each read writes the hold again.
  }
  if (mod.move !== m) return
  m.timer = $.clock.after(m.delayMs, () => void stepMove($, mod, m))
}

/** One read of the id: settle on an id that did not end, otherwise wait
 *  longer (readOutcome). A read that fails counts as no change and is
 *  logged once; past the give-up the session stays as the hold left it. */
async function stepMove($: $, mod: Mod, m: Move) {
  if (mod.move !== m) return
  m.timer = undefined
  let id: string | undefined
  try {
    await holdMove($, mod, recordOf(m))
    id = await $.session.id()
  } catch (err) {
    m.failures += 1
    if (m.failures === 1) $.ui.log(`attend: could not read the session id after a /clear or a /resume: ${String(err)}`)
  }
  const next = readOutcome(mod, m, id)
  if (next.kind === 'settle' && id !== undefined) return void (await finishMove($, mod, id, next.record))
  if (next.kind === 'give-up') {
    const last = next.record.ended[next.record.ended.length - 1] ?? ''
    $.ui.log(`attend: the session id still reads ${last} ${Math.round(m.waitedMs / 1000)} s after a /${next.record.reason}; the next turn under another id records it`)
    try {
      await releaseMove($)
    } catch {
      // The record in $.state goes with the next settle, or the process.
    }
    return
  }
  if (next.kind === 'wait') m.timer = $.clock.after(next.delayMs, () => void stepMove($, mod, m))
}

/** A main-loop turn: settles the move, or one the watch gave up on, when
 *  `$.session.id()` names an id that did not end; otherwise the watch goes
 *  on. A turn under the new id so does not wait for the next read. */
async function settleIfMoved($: $, mod: Mod) {
  try {
    const id = await $.session.id()
    const m = mod.move
    if (m) {
      const record = claimMove(mod, m, id)
      if (record) await finishMove($, mod, id, record)
      return
    }
    const given = claimGaveUp(mod, id)
    if (given) await settleMove($, mod, id, given)
  } catch (err) {
    $.ui.log(`attend: could not read the session id after a /clear or a /resume: ${String(err)}`)
  }
}

async function finishMove($: $, mod: Mod, id: string, record: MoveRecord) {
  try {
    await settleMove($, mod, id, record)
  } finally {
    await releaseMove($)
  }
}

async function releaseMove($: $) {
  await updateStatus($, s => ({ ...s, move: null }))
}

/** Before each read of the id: the move stays in $.state, which Claude Code
 *  empties after session.end, so a reload takes the watch up; a session
 *  that was listening keeps its mode there, so a reload finds it active, and
 *  attend is told once that the session listens, whatever id it sees now.
 *  The next delivery carries the preamble: the model's context changed as
 *  at a compaction. */
async function holdMove($: $, mod: Mod, m: MoveRecord) {
  const s = await readStatus($)
  const isKept = s.move !== null && s.move.ended.join(' ') === m.ended.join(' ')
  if (isKept && (!m.wasOn || isActive(s))) return
  // The count since the last compaction: a /clear starts the conversation
  // again, so the count starts now, as from a session's start and not a
  // compaction; a /resume loads a transcript the mod
  // did not see, so the count is unknown until the mod sees a compaction.
  //
  // References:
  // - ADR-418 §13 (amended 2026-12-03): the judge reads the turns and
  //   minutes since the last compaction.
  const now = await $.clock.now()
  const since = isKept ? {} : { sinceCompaction: m.reason === 'clear' ? { turns: 0, atMs: now, isCompaction: false } : null, startedAtMs: null }
  await updateStatus($, t => ({
    ...t,
    ...since,
    move: m,
    hostFor: hostRecord(mod.hostFor),
    hostStopped: mod.isHostStopped,
    ...(m.wasOn ? { mode: 'active' as const, afterCompaction: true, turnsSinceFull: 0, heldNote: mod.heldNote ?? null } : {}),
  }))
  if (m.wasOn && !mod.isMoveListened) {
    mod.isMoveListened = true
    await listenOn($, mod)
  }
}

/** The session goes on under `id`, which is none of the ids that ended. An
 *  active session, or a /resume to a session that listened, records the id
 *  and tells attend the id is listening; the poll holds its drain until
 *  then. */
async function settleMove($: $, mod: Mod, id: string, m: MoveRecord) {
  try {
    // attend may still name the session that ended for RELISTEN_MS more.
    // Not awaited: the guard below goes up before a poll can run.
    void $.clock.now().then(now => (mod.ka.askAtMs = now + RELISTEN_MS), () => undefined)
    const goesOn = m.wasOn || mod.active || (m.reason === 'resume' && (await readListened($)).includes(id))
    if (!goesOn) return
    mod.isRelistening = true
    // The host for the new id is known now, and $.state holds it, written
    // before the move is released, so a reload before the host starts still
    // passes --moved-from. An inactive session's activation picks it.
    if (mod.active) mod.hostFor = hostSpecFor(id, mod.hostFor, undefined, m)
    await updateStatus($, s => ({
      ...s,
      mode: 'active' as const,
      afterCompaction: true,
      turnsSinceFull: 0,
      heldNote: mod.heldNote ?? null,
      hostFor: hostRecord(mod.hostFor),
      hostStopped: mod.isHostStopped,
    }))
    await rememberListening($, mod, id)
    if (mod.active) {
      // A stopped host is not started; the spec waits in $.state.
      $.clock.after(RELISTEN_MS, () =>
        void listenOn($, mod).finally(() => {
          mod.isRelistening = false
          syncHost(mod)
        }),
      )
    } else {
      mod.active = true
      await registerActiveTools($)
      $.clock.after(RELISTEN_MS, () => void activate($, mod, id))
    }
  } catch (err) {
    // No timer will lower the guard, so the poll would stay held.
    mod.isRelistening = false
    $.ui.log(`attend: could not carry listening to the session that goes on: ${String(err)}`)
  }
}

/** Whether the context fill reads as absent, as it does after a compaction
 *  until the next response; a /compact that failed or was cancelled leaves
 *  it reported. Where usage cannot be read, it counts as cleared: an extra
 *  preamble costs one line. */
async function isFillCleared($: $): Promise<boolean> {
  try {
    return (await $.session.usage()).context.tokens === undefined
  } catch {
    return true
  }
}

/** How many of the newest messages the first turn reads to tell a new
 *  conversation from a resumed one. */
const REPLY_PROBE = 16

/** Whether the transcript holds a reply from before the turn that starts:
 *  an assistant message among the newest few. A new conversation holds
 *  none; one resumed holds its history, loaded by the first prompt. A
 *  read that fails or is denied counts as a reply, the side that leaves
 *  the count unknown.
 *
 *  Claude Code before `last` existed (2.1.312 takes `{ agentId, as }` or
 *  nothing) rejects the option before any read, so a rejected read is
 *  tried again with no option and the newest rows taken from its end. */
async function hasEarlierReply($: $): Promise<boolean> {
  const read = async () => {
    try {
      return await $.session.messages({ last: REPLY_PROBE })
    } catch {
      const r = await $.session.messages()
      return 'deny' in r ? r : r.slice(-REPLY_PROBE)
    }
  }
  try {
    const r = await read()
    return 'deny' in r || r.some(m => m.role === 'assistant')
  } catch {
    return true
  }
}

/** The next delivery shows the preamble in full, and the notices that
 *  queued before the compaction lapse unread: they describe a context the
 *  model no longer holds. A peer's message stays queued. The count of
 *  turns and minutes since the last compaction, which the boundary tool's
 *  brief gives the judge, starts again here.
 *
 *  References:
 *  - ADR-418 §13 (amended 2026-12-03): the judge reads the turns and
 *    minutes since the last compaction. */
async function markCompacted($: $) {
  const now = await $.clock.now()
  await updateStatus($, s => ({ ...s, afterCompaction: true, sinceCompaction: { turns: 0, atMs: now, isCompaction: true }, startedAtMs: null }))
  await lapseEvents($)
}

/** The boundary's lapse of the session's queued event notices; a failure is
 *  logged, since the next drain would deliver what should have lapsed. */
async function lapseEvents($: $) {
  const r = await run($, lapseEventsArgv())
  if (r.exitCode !== 0) $.ui.log(`attend: could not lapse the notices queued before the boundary (exit ${r.exitCode})`)
}

// ── the sensor host ────────────────────────────────────────────────────
//
// One `attend sensor host` per listening session, a child of this module:
// spawned on activation, ended while attend says the session is not
// listening, spawned again for the new id once a /clear or a /resume
// settles (a /clear's with --moved-from), and after an exit of its own,
// HOST_RESPAWNS times in ten minutes at most. Each line on its stdout is a
// signal it wrote to the store, and forces a tick so the poll delivers it.
// Nothing here locks: the module keeps one host. One it ends lingers until
// it next looks at its stop flag, so the next host waits for that exit, up
// to HOST_EXIT_WAIT_MS, before it spawns. A reload's unload ends the old
// module's host, which the new module has no handle on and cannot wait
// for, so the two can overlap while the old one lingers.
//
// References:
// - ADR-416 item 2: the host's life under the mod, its cue and its cap.

/** Starts or ends the host to match the session: one for `mod.hostFor`
 *  while attend has it listening, the session may poll, the respawns have
 *  not run out and none is waiting out its delay. A host for another id is
 *  ended first. */
function syncHost(mod: Mod) {
  const isHeld = mod.isListeningOff || !mod.canPoll || mod.isHostStopped || mod.isHostWaiting
  const want = isHeld ? undefined : mod.hostFor
  const h = mod.host
  if (h && want && h.session === want.session) return
  if (h) endHost(mod, h)
  if (want) mod.spawnHost?.(want)
}

function endHost(mod: Mod, h: HostChild) {
  if (mod.host === h) mod.host = undefined
  h.isEnding = true
  h.stop()
}

/** The host the session wants, in the module and in $.state, which a
 *  /clear empties and a reload reads. */
async function setHostFor($: $, mod: Mod, want: HostSpec) {
  mod.hostFor = want
  await updateStatus($, s => ({ ...s, hostFor: hostRecord(want) }))
}

/** One host's life, on session.start's `$`: wait for the host before it to
 *  exit, spawn this one directly (argv[0] is attend), read it until it ends
 *  or the module ends it, then decide what its end leads to. stderr goes to
 *  the debug log. */
async function runHost($: $, mod: Mod, want: HostSpec) {
  const prior = mod.lastHost
  let stopRead = () => {}
  const stopped = new Promise<'stop'>(resolve => (stopRead = () => resolve('stop')))
  let end: (() => Promise<unknown>) | undefined
  let markExited = () => {}
  const h: HostChild = {
    ...want,
    isEnding: false,
    stop: () => {
      stopRead()
      void end?.()
    },
    exited: new Promise<void>(resolve => (markExited = resolve)),
  }
  mod.host = h
  mod.lastHost = h
  let result: HostEnd
  let failed: string | undefined
  try {
    if (prior) await exitOf($, prior)
    let parent: string | undefined
    try {
      parent = claudePid(await $.process.hookEnv())
    } catch {
      // An engine without it: the host watches its own parent alone.
    }
    if (h.isEnding) return
    const child = $.process.spawn({ argv: hostArgv(want, mod.cwd, parent) })
    // Ending the read kills the child. With a pull in flight, as the loop
    // below always has, the return settles once the stream has ended, so
    // once the child has gone.
    let closing: Promise<unknown> | undefined
    end = () => (closing ??= child.return({ code: null, signal: 'SIGTERM' }).catch(() => undefined))
    if ((await readStatus($)).hostStopped) await updateStatus($, s => ({ ...s, hostStopped: false }))
    let held = ''
    for (;;) {
      const r = await Promise.race([child.next(), stopped])
      if (r === 'stop') {
        await end()
        return
      }
      if (r.done) {
        result = r.value as HostEnd
        break
      }
      if (r.value.stream === 'stderr') {
        $.ui.log(`attend sensor host: ${r.value.text.trimEnd()}`, { to: 'debug' })
        continue
      }
      const read = cuesIn(held, r.value.text)
      held = read.held
      if (read.cues > 0) cue($, mod)
    }
  } catch (err) {
    failed = String(err)
  } finally {
    markExited()
  }
  if (h.isEnding) return
  await hostEnded($, mod, h, result, failed)
}

/** Waits for `prior` to exit, at most HOST_EXIT_WAIT_MS. */
async function exitOf($: $, prior: HostChild) {
  let timer: { cancel: () => void } | undefined
  await new Promise<void>(resolve => {
    timer = $.clock.after(HOST_EXIT_WAIT_MS, resolve)
    void prior.exited.then(resolve)
  })
  timer?.cancel()
}

/** A cue from the host: a tick now, or once the one running ends. */
function cue($: $, mod: Mod) {
  if (mod.isTicking) {
    mod.isCueWaiting = true
    return
  }
  void tick($, mod, true, true)
}

/** The host ended on its own: spawned again after HOST_RESPAWN_MS within
 *  the cap; past it, or refused, stopped until the module reloads, with the
 *  row saying so. Messages go on arriving either way. */
async function hostEnded($: $, mod: Mod, h: HostChild, result: HostEnd, failed: string | undefined) {
  // Before the first await: a poll meanwhile starts no host.
  mod.isHostWaiting = true
  if (mod.host === h) mod.host = undefined
  const why = hostEndText(result, failed)
  const plan = isHostRefused(result) ? undefined : respawnAfterExit(mod.hostRespawns, await $.clock.now())
  if (plan?.respawn) {
    mod.hostRespawns = plan.respawns
    $.ui.log(`attend: the sensor host ended (${why}); it starts again in ${HOST_RESPAWN_MS / 1000} s`, { to: 'debug' })
    $.clock.after(HOST_RESPAWN_MS, () => {
      mod.isHostWaiting = false
      syncHost(mod)
    })
    return
  }
  mod.isHostStopped = true
  mod.isHostWaiting = false
  await updateStatus($, s => ({ ...s, hostStopped: true }))
  const reason = plan ? `it ended ${HOST_RESPAWNS + 1} times in ten minutes, last ${why}` : why
  $.ui.log(`attend: the sensor host stopped (${reason}); sensor reports stop until attend_listen is called again or the mod reloads, and messages still arrive`)
}

function startTicker($: $, mod: Mod) {
  mod.ticker?.cancel()
  const every = Math.max(1, Math.min(mod.config.pollSeconds, 5)) * 1000
  mod.ticker = $.clock.every(every, () => void tick($, mod, false))
}

/** One beat of the poll: touch the heartbeat, drain while idle, refresh the
 *  row, run the keepwarm check. `force` skips the poll's interval
 *  (activation, a turn's end, a host's cue); `isCue` leaves the peer list
 *  to its own interval. The heartbeat keeps its own interval, so a
 *  turn or a slow poll longer than attend's grace does not leave the session
 *  looking gone. */
async function tick($: $, mod: Mod, force: boolean, isCue = false) {
  // Set before the first await, so two ticks never run at once.
  if (mod.isTicking) return
  mod.isTicking = true
  try {
    if (!(await isOn($, mod))) return
    const now = await $.clock.now()
    if (now - mod.lastBeatMs >= BEAT_EVERY_MS) {
      mod.lastBeatMs = now
      if (mod.isBeatPlain) {
        await run($, PLAIN_BEAT_ARGV)
      } else if ((await run($, BEAT_ARGV)).exitCode === 2) {
        // An older attend: a usage error on --mod. Beat without it from now on.
        mod.isBeatPlain = true
        await run($, PLAIN_BEAT_ARGV)
      }
    }
    const isTurnRunning = mod.running.size > 0
    const interval = pollInterval(mod.config, now - mod.lastActivityMs, isTurnRunning)
    if (!force && now - mod.lastPollMs < interval) return
    mod.lastPollMs = now
    if (!isTurnRunning && !mod.isRelistening) {
      await poll($, mod)
      void settleLedger($, mod)
    }
    await refreshUnread($, mod)
    // A cue forces the poll alone: a burst of signals lists no more peers.
    if ((force && !isCue) || now - mod.lastPeersMs >= PEERS_EVERY_MS) await refreshPeers($, mod)
    // Where the keepalive policy applies, its own timer drives every wake.
    const isPlain = !mod.ka.applies
    if (isPlain && mod.config.keepwarm === 'on' && mod.running.size === 0 && now - mod.lastKeepwarmMs >= KEEPWARM_EVERY_MS) {
      mod.lastKeepwarmMs = now
      await keepwarm($)
    }
  } finally {
    mod.isTicking = false
    if (mod.isCueWaiting) {
      mod.isCueWaiting = false
      $.clock.after(0, () => void tick($, mod, true, true))
    }
  }
}

/** One wake drain; on messages, a plain drain after BATCH_MS, then one
 *  prompt for the batch. The wake drain delivers only once something pending
 *  would wake the session (a message addressed to it, or a post in one of
 *  its named channels), and then delivers all that is pending. A
 *  turn is submitted only when the drain delivered at least one message: the
 *  cold start's held-back note and the session's name are fields of the
 *  drain's document, never a message. The note is kept for the operator's
 *  next prompt.
 *
 *  A session its config started listening polls from its start like any
 *  other. attend's cold start holds back what was sent before the session
 *  began (ADR-404 D3b), so what wakes a new session is mail sent to it
 *  since, and a session with no turn yet has no cache to lapse.
 *
 *  The drain marks what it delivers read before the prompt is submitted, so
 *  the batch waits in `mod.pending` until a submit takes it. A submit that
 *  fails, or that a hook drops, leaves the batch there and the next poll
 *  tries it again before draining more, up to SUBMIT_TRIES times. */
async function poll($: $, mod: Mod) {
  if (mod.isPolling || mod.isPendingCold) return
  mod.isPolling = true
  try {
    if (mod.pending.length === 0) {
      // attend did not know this session yet. Until it does, nothing is
      // listening and there is nothing to drain.
      if (mod.isListenOwed) {
        await listenAgain($, mod)
        if (mod.isListenOwed) return
      }
      // Only what is addressed to the session, or posted in one of its
      // named channels, starts a turn; other #open posts wait for its next
      // one (ADR-406 item 2).
      const first = parseDrain((await run($, WAKE_DRAIN_ARGV)).stdout)
      if (!first) return
      // Listening turned off elsewhere (attend listen off, a private scene),
      // or an identity attend cannot resolve: the row says so.
      const listening = first.status === 'drained'
      // Listening again after it was off: a join, or `attend listen on`
      // from a shell, enrolls the session without a host, and listening off
      // dropped the one the mod recorded. Recording the mod again keeps the
      // Stop hook delivering at the end of each turn.
      if (listening && mod.isListeningOff) await listenOn($, mod)
      // The host runs while attend has the session listening.
      if (listening || first.status === 'not_listening') {
        mod.isListeningOff = !listening
        syncHost(mod)
      }
      const was = await readStatus($)
      if (was.listening !== listening || was.cacheLapsed !== first.cacheLapsed) {
        await updateStatus($, s => ({ ...s, listening, cacheLapsed: first.cacheLapsed }))
      }
      if (first.note) await setHeldNote($, mod, first.note)
      if (first.messages.length === 0) return
      const msgs = [...first.messages]
      await updateStatus($, s => ({ ...s, unread: Math.max(s.unread, msgs.length) }))
      await new Promise<void>(resolve => $.clock.after(BATCH_MS, resolve))
      const second = parseDrain((await run($, DRAIN_ARGV)).stdout)
      if (second) msgs.push(...second.messages)
      mod.pending = msgs
      mod.submitTries = 0
    }
    if (await deliver($, mod, mod.pending)) {
      mod.pending = []
    } else if (++mod.submitTries >= SUBMIT_TRIES) {
      // Read by attend and refused by the session: they stay readable with
      // attend message inbox, and the poll goes on to new messages.
      await $.ui.toast(`attend: ${mod.pending.length} message(s) could not be delivered; attend message inbox lists them`)
      mod.pending = []
    }
  } finally {
    mod.isPolling = false
  }
}

/** Submits one framed batch, which starts a turn in an idle session.
 *  Resolves whether the prompt entered; the preamble counters move only
 *  when it did. */
async function deliver($: $, mod: Mod, msgs: readonly Listed[]): Promise<boolean> {
  // A check in flight submits nothing behind this turn.
  mod.ka.epoch += 1
  mod.lastActivityMs = await $.clock.now()
  for (const m of msgs) {
    mod.ids.set(shortId(m.id), m.id)
    if (m.re) mod.ids.set(shortId(m.re), m.re)
  }
  const s = await readStatus($)
  const full = isFullPreamble(s.deliveries, s.afterCompaction, s.turnsSinceFull, mod.config.preambleEveryTurns)
  const opener = s.deliveries === 0 && s.turnsSinceFull === 0 && !s.afterCompaction
  const entered = await $.prompt
    .submit({ text: frameInbound(msgs.map(formatMessage), full, opener), asUser: true })
    .then(r => r.drop === undefined)
    .catch(() => false)
  if (!entered) return false
  await updateStatus($, t => ({
    ...t,
    deliveries: t.deliveries + 1,
    afterCompaction: false,
    turnsSinceFull: full ? 0 : t.turnsSinceFull,
  }))
  return true
}

/** Keeps the held-back note, or clears it, in the module and in $.state. */
async function setHeldNote($: $, mod: Mod, note: string | undefined) {
  mod.heldNote = note
  await updateStatus($, s => ({ ...s, heldNote: note ?? null }))
}

/** The operator's prompt while a message waits on a lapsed cache, or while
 *  a held-back note waits: one drain, and what it delivered rides `e` as
 *  context, the note with it, rather than as a turn of its own. The
 *  operator sees what went, in the transcript under their prompt
 *  ({@link showWithPrompt}). A prompt that does not enter leaves the
 *  messages in `mod.pending`, and the note in `mod.heldNote`: taken on a
 *  lapsed cache they wait for the operator's next prompt, otherwise the poll
 *  submits the messages as it does a batch whose submit failed. */
async function enterWithPending($: $, mod: Mod, e: PromptSubmitInput, next: (e: PromptSubmitInput) => Promise<PromptSubmitResult>, isCold: boolean) {
  // A batch an earlier cold prompt failed to carry goes first.
  const carried = mod.isPendingCold ? mod.pending : []
  const d = parseDrain((await run($, DRAIN_ARGV)).stdout)
  if (!d && carried.length === 0) return next(e)
  if (d) {
    const listening = d.status === 'drained'
    if ((await readStatus($)).listening !== listening) await updateStatus($, s => ({ ...s, listening }))
  }
  const msgs = [...carried, ...(d?.messages ?? [])]
  if (carried.length > 0) {
    mod.pending = []
    mod.isPendingCold = false
  }
  for (const m of msgs) {
    mod.ids.set(shortId(m.id), m.id)
    if (m.re) mod.ids.set(shortId(m.re), m.re)
  }
  const heldNote = d?.note ?? mod.heldNote
  await setHeldNote($, mod, undefined)
  const note = heldNote ? `attend: ${oneLine(heldNote)}` : undefined
  const lines = msgs.map(formatMessage)
  const block = msgs.length > 0 ? frameInbound(lines, true) : undefined
  const attached = [block, note].filter((x): x is string => x !== undefined)
  if (attached.length === 0) return next(e)
  // Read by attend and not entered: they wait in `mod.pending`. Taken on a
  // lapsed cache, they wait for the operator's next prompt, with the row
  // still saying so; otherwise the poll submits them.
  const keep = async () => {
    await setHeldNote($, mod, heldNote)
    if (msgs.length === 0) return
    mod.pending = [...msgs]
    mod.submitTries = 0
    mod.isPendingCold = isCold
    if (isCold) await updateStatus($, s => ({ ...s, cacheLapsed: true, unread: Math.max(s.unread, msgs.length) }))
  }
  let r: PromptSubmitResult
  try {
    r = await next({ ...e, context: [...(e.context ?? []), attached.join('\n')] })
  } catch (err) {
    await keep()
    throw err
  }
  if (r.drop !== undefined) {
    await keep()
    return r
  }
  if (msgs.length > 0) await updateStatus($, t => ({ ...t, deliveries: t.deliveries + 1, afterCompaction: false, turnsSinceFull: 0 }))
  showWithPrompt($, lines, note)
  return r
}

/** What rode the operator's prompt as context, which the engine never draws:
 *  a line saying so, then one dim transcript line per message as a
 *  delivery's row draws them, and the held-back note. The model reads none
 *  of it. */
function showWithPrompt($: $, lines: readonly string[], note: string | undefined) {
  if (lines.length > 0) {
    $.ui.log(`attend: ${lines.length} peer message(s) went to Claude with your prompt`)
    for (const l of lines) $.ui.log(oneLine(l))
  }
  if (note) $.ui.log(note)
}


async function refreshUnread($: $, mod: Mod) {
  const u = parseUnread((await run($, UNREAD_ARGV)).stdout)
  if (!u) return
  await updateStatus($, s => ({ ...s, unread: u.unread, channels: [...new Set([...u.channels, ...mod.joined])] }))
}

async function refreshPeers($: $, mod: Mod) {
  mod.lastPeersMs = await $.clock.now()
  const r = await run($, PEERS_ARGV)
  if (r.exitCode === 0) await updateStatus($, s => ({ ...s, peers: parsePeerCount(r.stdout) }))
}

/** ADR-182's judgment, run by attend; a `keepwarm:` line becomes a turn. */
async function keepwarm($: $) {
  const line = keepwarmLine((await run($, KEEPWARM_CHECK_ARGV, 30_000)).stdout)
  if (line) await $.prompt.submit({ text: line })
}

/** Whether this session is active. The module's own flag answers too, and
 *  puts the mode back in $.state should it be missing there. */
async function isOn($: $, mod: Mod): Promise<boolean> {
  if (isActive(await readStatus($))) return true
  if (!mod.active) return false
  await updateStatus($, s => ({ ...s, mode: 'active' as const }))
  return true
}

function isActive(s: AttendStatus): boolean {
  return s.mode === 'active'
}

function input<T>(e: unknown): Partial<T> {
  return e as Partial<T>
}

// ── the keepalive policy (ADR-414) ──────────────────────────────────────

async function setKeepaliveRow($: $, f: (k: KeepaliveRow | null) => KeepaliveRow | null) {
  await updateStatus($, s => ({ ...s, keepalive: f(s.keepalive) }))
}

/** The autocompact gate (ADR-414 item 2): the usage breakdown, estimated
 *  locally with no request, else `autoCompactEnabled` in the merged
 *  settings, else unknown, which counts as on. `fresh` reads it whatever
 *  was kept, as before a submit. A gate that first reads off sends the
 *  operator's prompt held while it did not. The same breakdown lists the
 *  session's skills, which attend checks `wrap_skill` against. */
async function readGate($: $, ka: Keepalive, fresh = false): Promise<Gate> {
  const now = await $.clock.now()
  if (!fresh && gateIsFresh(ka.gate, ka.gateAtMs, now)) return ka.gate
  let usage: unknown
  try {
    usage = await $.session.usage({ breakdown: 'summary' })
  } catch {
    usage = undefined
  }
  ka.skills = skillsFrom(usage)
  ka.nativeAt = nativeThresholdFrom(usage)
  let settings: unknown
  if (gateFrom(usage, undefined) === 'unknown') {
    try {
      settings = await $.settings.read()
    } catch {
      settings = undefined
    }
  }
  ka.gate = gateFrom(usage, settings)
  ka.gateAtMs = now
  if (ka.gate === 'off' && ka.heldPromptMs !== undefined) {
    const at = ka.heldPromptMs
    const generation = ka.generation
    ka.heldPromptMs = undefined
    const r = await sendReset($, ka, at)
    // A prompt meanwhile may owe a later one.
    if (r !== 'dropped' && !isResetTaken(r) && generation === ka.generation) ka.owedResetMs ??= at
  }
  return ka.gate
}

/** The policy's timer: a check at `atMs`. */
async function armKeepalive($: $, mod: Mod, atMs: number) {
  mod.ka.timer?.cancel()
  const wait = Math.max(0, atMs - (await $.clock.now()))
  mod.ka.timer = $.clock.after(wait, () => {
    mod.ka.timer = undefined
    void checkKeepalive($, mod)
  }) as unknown as Timer
}

/** The stop exit as the mod now knows it, and whether the policy applies
 *  with it: a session whose settings run no policy runs its check while an
 *  exit stands, and the plain check again once none does. True where the
 *  policy applies and did not before, so the caller sets the timer. */
function setExit(mod: Mod, exit: Exit | undefined): boolean {
  const ka = mod.ka
  const didApply = ka.applies
  ka.exit = exit
  ka.applies = keepaliveApplies(mod.config, mod.isInteractive, exit !== undefined)
  if (!ka.applies) {
    ka.timer?.cancel()
    ka.timer = undefined
  }
  return ka.applies && !didApply
}

/** The session ended with a /clear or a /resume: its stop exit and the
 *  prompts its ledger has not heard of go with it, and a check in flight
 *  submits nothing. The session that goes on may hold an exit of its own,
 *  unless it is a new conversation (`isNew`). Makes no call. */
function endLedger(mod: Mod, isNew: boolean) {
  const ka = mod.ka
  ka.generation += 1
  ka.epoch += 1
  setExit(mod, undefined)
  ka.owedResetMs = undefined
  ka.heldPromptMs = undefined
  ka.isExitRead = isNew
  endWaits(ka)
}

/** The next call to the ledger may go out at once, and one that fails is
 *  followed by the first wait again. */
function endWaits(ka: Keepalive) {
  ka.askAtMs = 0
  ka.askWaitMs = 0
}

/** The agent loops in flight, for `--pending`; undefined where the list
 *  cannot be read, so `--pending` names no agents and attend counts the
 *  subagents, teammates and workflows the last Stop hook listed. */
async function agentsRunning($: $): Promise<number | undefined> {
  try {
    return agentsInFlight(await $.agent.list())
  } catch {
    return undefined
  }
}

/** One check: read the gate, ask attend, submit what it returns, and set the
 *  timer for when attend says to ask again. Nothing is due while a main-loop
 *  turn runs, and a prompt or a turn that starts while attend judges (the
 *  epoch moves) cancels the submit. A dormant session with autocompact on
 *  stays plain Claude Code and asks nothing. */
async function checkKeepalive($: $, mod: Mod) {
  const ka = mod.ka
  if (!ka.applies || mod.running.size > 0 || mod.config.keepwarm !== 'on') return
  const epoch = ka.epoch
  // An operator prompt while attend judges disarmed the exit: this
  // decision is older than it.
  const operatorThen = ka.operatorEpoch
  void settleLedger($, mod)
  await serialize(ka, async () => {
    const generation = ka.generation
    const gate = await readGate($, ka)
    // The ledger has not heard of the operator's last prompt: a judgment by
    // it could carry out a stop that the prompt cleared.
    if (ka.owedResetMs !== undefined) {
      await armKeepalive($, mod, Math.max(ka.askAtMs, (await $.clock.now()) + ASK_FIRST_MS))
      return
    }
    const isListening = await isOn($, mod)
    // Relay runs whatever autocompact says, as attend last read it.
    //
    // References:
    // - ADR-417 item 2: with relay on, the gate ignores autocompact.
    if (!isListening && gate !== 'off' && !ka.relay) return
    // The fill a turn's end left past the drain point, or under it while
    // the session drains, judged once.
    const due = ka.fillDue
    ka.fillDue = undefined
    const fill: Fill | undefined = due && { tokens: due.tokens, window: due.window, nativeAt: gate === 'on' ? ka.nativeAt : undefined }
    // Agents still running keep an armed exit warm; attend reads the
    // shells and watchers from the Stop hook itself.
    //
    // References:
    // - ADR-418 item 5: what is in flight is pending.
    const agents = await agentsRunning($)
    const handoff = await sessionHandoff($, mod)
    let r = await run($, policyArgv(gate, ka.skills, ka.isLegacyAttend, fill, agents, 'path' in handoff ? handoff.path : undefined), POLICY_TIMEOUT_MS)
    // An attend from before --skills: ask as before, and keep asking so.
    if (!ka.isLegacyAttend && isUnknownFlag(r)) {
      ka.isLegacyAttend = true
      r = await run($, policyArgv(gate, null, true), POLICY_TIMEOUT_MS)
    }
    // A /clear or a /resume came first: the decision is for the session that
    // ended.
    if (generation !== ka.generation) {
      await armKeepalive($, mod, (await $.clock.now()) + firstCheckMs(mod.config))
      return
    }
    const d: Decision | undefined = r.exitCode === 0 ? parseDecision(r.stdout) : undefined
    const plan = d ? planCheck(d, isListening) : undefined
    if (!d || !plan || plan.retry) {
      const at = retryAtMs(await $.clock.now(), isListening, gate, ka.retries)
      ka.retries += 1
      if (at !== null) await armKeepalive($, mod, at)
      return
    }
    ka.retries = 0
    // attend read the relay setting for this check: it governs what follows.
    ka.relay = d.relay
    ka.isDraining = d.draining
    // attend's word on the stop exit, `policy` false or not. A finish has
    // submitted nothing and attend has marked the session finished.
    //
    // An operator prompt that came while attend judged has reset the exit
    // and the row; a decision from before it neither sets them again.
    //
    // References:
    // - ADR-418 item 12: a stopped session is marked finished.
    // - ADR-418 item 9: an operator prompt disarms the exit.
    if (ka.operatorEpoch === operatorThen) {
      setExit(mod, stopExitOf(d))
      await setKeepaliveRow($, k => keepaliveRowOf(d, k))
    }
    // A relay that stopped hands the reply to the operator, once.
    if (d.sendHandoff && d.wrap) await sendRelayHandoff($, ka, d.wrap, d.text)
    // With relay off, a /wrap's marker was only recorded: nothing waits on it.
    if (!d.relay) {
      ka.isRelayPending = false
      ka.relayReply = undefined
    }
    if (plan.submit) {
      const isPolicy = d.policy
      const gateNow = isPolicy ? await readGate($, ka, true) : gate
      if (!maySubmit({ epochThen: epoch, epochNow: ka.epoch, running: mod.running.size, isPolicy, gate: gateNow, isRelay: d.relay })) {
        if (plan.submit.kind === 'wrap') await run($, wrappedArgv('unfinished', 'a turn started before the wrap went in'))
        // A turn that starts before a relay's compaction defers it: attend
        // records none until the mod reports one ran, so that turn's end
        // judges again. An operator prompt cleared the relay instead: it
        // must not read as pending again, or `sendReset` takes it for newer
        // than that prompt.
        //
        // References:
        // - ADR-417 item 4: the mod compacts and resumes only between turns.
        if (plan.submit.kind === 'compact' && d.relay) {
          if (ka.operatorEpoch === operatorThen) deferRelay($, ka, 'a turn started before it')
        } else if (plan.submit.kind === 'compact') await run($, compactedArgv('a turn started before the compaction'))
        return
      }
      if (plan.submit.kind === 'compact' && d.relay) {
        await relayCompact($, mod, wrapRelay($, mod, d, plan.submit.text))
        return
      }
      if (plan.submit.kind === 'compact') {
        // Between turns, and nothing is due after it: attend recorded it.
        await compactAfterWrap($, ka, plan.submit.text)
        return
      }
      const { text, route } = plan.submit
      if (route) {
        const wrap = { route, text, turnId: undefined, reply: undefined, sawTurn: false }
        ka.wrap = wrap
        // A wrap whose turn never starts, or never answers before the cache
        // lapses, is reported rather than left pending.
        $.clock.after(WRAP_START_MS, () => {
          if (ka.wrap === wrap && wrap.turnId === undefined) {
            void reportUnrouted($, ka, wrap.sawTurn ? 'the wrap\'s turn was not recognised' : 'the wrap\'s turn never started')
          }
        })
        $.clock.after(WRAP_LAPSE_MS, () => {
          if (ka.wrap === wrap) void reportUnrouted($, ka, 'the wrap did not answer before the cache lapsed')
        })
      }
      const isEntered = await $.prompt
        .submit({ text })
        .then(x => x.drop === undefined)
        .catch(() => false)
      if (!isEntered && route) {
        ka.wrap = undefined
        await run($, wrappedArgv('unfinished', 'the wrap prompt did not enter'))
      }
      // A drain turn that did not go in is not reported, so attend offers
      // it again at the next check.
      if (isEntered && plan.submit.kind === 'drain') await run($, DRAINED_ARGV)
    }
    // A session the exit alone ran the policy for goes back to the plain
    // check once attend reports none.
    if (plan.armAtMs !== null && ka.applies) await armKeepalive($, mod, plan.armAtMs)
  })
}

/** The operator is present: the count starts again, and a sent wrap and a
 *  stop are cleared (ADR-414 item 4). attend hears of it only while the
 *  gate last read off; otherwise the prompt is held, and sent when the gate
 *  first reads off, so a session with autocompact on runs nothing. A stop
 *  exit is reset whatever the gate reads: the prompt disarms it, and the
 *  reset clears a finished mark, so peers see the session live again. So is
 *  one the mod has not been able to read: until attend answers, the prompt
 *  owes a reset ({@link settleLedger}).
 *
 *  References:
 *  - ADR-418 item 9: an operator prompt disarms the exit.
 *  - ADR-418 item 12: the operator's return clears the finished mark. */
async function keepaliveOperator($: $, mod: Mod) {
  const ka = mod.ka
  // Never awaited: the prompt must not wait on the chain a check holds.
  const owe = (atMs: number | undefined) => {
    ka.heldPromptMs = undefined
    ka.owedResetMs = atMs
    void settleLedger($, mod)
  }
  if (!ka.applies) {
    if (!ka.isExitRead) owe(ka.operatorPromptAtMs)
    return
  }
  ka.epoch += 1
  // The operator is back: a relay waiting for its compaction submits
  // nothing more (prompt.submit has moved the operator epoch, which stops
  // a resume).
  ka.isRelayPending = false
  ka.fillDue = undefined
  ka.relayReply = undefined
  if (ka.wrap) void reportUnrouted($, ka, 'the operator prompted before the wrap answered')
  // The time hasPromptedSince compares, so attend and the mod agree.
  const now = ka.operatorPromptAtMs ?? (await $.clock.now())
  const gate = await readGate($, ka, true)
  const hadExit = ka.exit !== undefined
  if (gate === 'off' || ka.relay || hadExit || !ka.isExitRead || ka.owedResetMs !== undefined) {
    owe(now)
  } else {
    ka.heldPromptMs = now
  }
  if (hadExit) setExit(mod, undefined)
  await setKeepaliveRow($, k => (ka.applies ? rowAfterPrompt(k) : null))
}

/** A main-loop turn ended, which restarts the clock: the timer is set for
 *  the first point a check could be due, and attend names the due point
 *  there. The wrap's turn routes its reply first. */
async function keepaliveTurnEnded($: $, mod: Mod, e: { turnId: string; reason: string; answer?: string }, endedAtMs: number) {
  const ka = mod.ka
  if (!ka.applies) return
  const isWrap = await routeWrap($, ka, e.turnId, e.reason, e.answer ?? '', endedAtMs)
  if (!isWrap && e.reason === 'answer') await relayTurnEnded($, mod, e.answer ?? '', endedAtMs)
  if (mod.running.size > 0) return
  ka.retries = 0
  // A relay wrap's answer, a stop line, or a fill past the threshold is
  // judged at once, between turns; otherwise the first due point.
  const isSoon = ka.isRelayPending || ka.fillDue !== undefined || ka.relayReply !== undefined
  const at = (await $.clock.now()) + (isSoon ? RELAY_CHECK_MS : firstCheckMs(mod.config))
  await armKeepalive($, mod, at)
  await setKeepaliveRow($, k => rowAfterTurnEnd(k, at))
}

/** Whether the operator has prompted since a turn that ended at `endedAtMs`,
 *  in whole seconds as attend compares. attend then records nothing of that
 *  turn's report, so nothing here may wait for its word on it. */
function hasPromptedSince(ka: Keepalive, endedAtMs: number): boolean {
  const at = ka.operatorPromptAtMs
  return at !== undefined && Math.floor(at / 1000) >= Math.floor(endedAtMs / 1000)
}

/** Reports a wrap's turn to attend, dated by the turn's end: a send can take
 *  long enough for a prompt's reset to reach attend first. An attend from
 *  before `--at` refuses the call and records nothing, so the same report
 *  goes again without it, and so do all later ones. That attend cannot tell
 *  an overtaken report, so the mod keeps it back. A report with the reply on
 *  stdin (`reply`) still goes, since attend writes the wrap file: the stale
 *  outcome it leaves does less harm than a lost handoff. */
async function reportWrapped($: $, ka: Keepalive, argv: string[], endedAtMs: number, reply?: string) {
  await serialize(ka, async () => {
    if (ka.isDated !== false) {
      const r = await run($, [...argv, ...endedArgs(endedAtMs)], undefined, reply)
      if (r.exitCode === 0) ka.isDated = true
      if (!isEndRefused(r)) return
      ka.isDated = false
    }
    if (reply === undefined && hasPromptedSince(ka, endedAtMs)) return
    await run($, argv, undefined, reply)
  })
}

/** A main-loop turn that was not a wrap the mod sent ended: a reply ending
 *  in a relay marker is a `/wrap` whose skill read relay on, reported in
 *  either mode, since attend reads the setting when it judges the marker;
 *  one ending in a `relay: stop` line after a relay stops the relay. Where
 *  the operator has prompted since the turn ended, attend leaves the marker
 *  out, and the mod waits for nothing. A wrap the mod sent then comes here
 *  too, since the prompt cleared it.
 *
 *  References:
 *  - ADR-417 item 2b: a `/wrap` in relay mode ends with the marker.
 *  - ADR-417 item 3: the PreCompact hook asks attend for the last wrap's id.
 *  - ADR-417 item 5: a resumed turn may stop the relay with a stop line. */
async function relayTurnEnded($: $, mod: Mod, answer: string, endedAtMs: number) {
  const ka = mod.ka
  const marker = relayMarkerOf(answer)
  if (marker !== undefined) {
    if (!hasPromptedSince(ka, endedAtMs)) {
      ka.relayReply = answer
      ka.isRelayPending = true
    }
    await reportWrapped($, ka, wrappedArgv('transcript', '', undefined, marker), endedAtMs)
    return
  }
  const stop = relayStopOf(answer)
  if (stop === undefined || ((await readStatus($)).keepalive?.relayCount ?? 0) === 0) return
  ka.relayReply = answer
  await serialize(ka, () => run($, stoppedArgv(stop)))
}

/** The wrap's turn ended: its final reply goes where `wrap` says, and attend
 *  records where it went (ADR-414 item 6). Only the turn the wrap's own
 *  text started is routed; a turn that ended other than with an answer is
 *  written nowhere. */
async function routeWrap($: $, ka: Keepalive, turnId: string, reason: string, answer: string, endedAtMs: number): Promise<boolean> {
  const w = ka.wrap
  if (!w || w.turnId === undefined || w.turnId !== turnId) return false
  ka.wrap = undefined
  // Before the first await: a prompt during the reports or the send below
  // cancels the compaction scheduled after them.
  const epoch = ka.epoch
  // The wrap's own answer, from its first ending step, which stands even
  // when a Stop-hook continuation then ends aborted or in error; the
  // turn's final answer only where no step was seen.
  const reply = w.reply ?? answer
  const plan = wrapPlan(w.route, w.reply !== undefined ? 'answer' : reason, reply)
  // A relay wrap's reply stays in the transcript: attend judges its marker
  // and the handoff, and the next check compacts and resumes, or stops and
  // hands the reply over.
  //
  // References:
  // - ADR-417 item 4: the compaction and the resume after a relay wrap.
  if (w.route.after === 'relay') {
    ka.relayReply = reply
    ka.isRelayPending = plan.kind !== 'unfinished'
    const argv = plan.kind === 'unfinished' ? wrappedArgv('unfinished', plan.detail) : wrappedArgv('transcript', '', undefined, relayMarkerOf(reply))
    await reportWrapped($, ka, argv, endedAtMs)
    return true
  }
  // The wrap's route decides what follows its turn. A boundary compaction
  // from an earlier turn that still waits (deferred into this turn) is
  // cancelled, and attend records its wrap as continue: it would compact
  // with the earlier wrap's handoff in place of this one's.
  //
  // References:
  // - ADR-414 item 6: what follows the policy's wrap is its route.
  const stale = ka.boundary
  if (stale) {
    ka.boundary = undefined
    await serialize(ka, () => cancelBoundary($, stale, "the policy's wrap ended, and its route decides what follows"))
  }
  // An unfinished wrap wrote no handoff, so it records no focus and
  // nothing compacts after it.
  if (plan.kind === 'unfinished') {
    await reportWrapped($, ka, wrappedArgv('unfinished', plan.detail), endedAtMs)
    return true
  }
  const focus = wrapFocus(w.route, reply)
  const report = (o: WrapOutcome, detail = '') => reportWrapped($, ka, wrappedArgv(o, detail, focus), endedAtMs)
  if (plan.kind === 'transcript') await report('transcript')
  // attend writes the file and records the outcome, or why it could not.
  if (plan.kind === 'file') await reportWrapped($, ka, plan.argv, endedAtMs, reply)
  if (plan.kind === 'send') {
    const r = await run($, plan.argv)
    if (r.exitCode === 0) {
      await report('sent', w.route.to)
    } else {
      // Refused (no live session by that name, a channel it cannot post
      // to) or timed out: the reply goes to the file instead.
      const detail = refusalDetail(w.route.to, r)
      if (w.route.file === '') await report('refused', `${detail}; no safe wrap file to keep it in`)
      else await reportWrapped($, ka, saveArgv('refused', detail, w.route.file, focus), endedAtMs, reply)
      if (!hasPromptedSince(ka, endedAtMs)) await setKeepaliveRow($, rowRefused)
    }
  }
  // With keepalives after the wrap, attend asks for the compaction at a
  // due point instead, with the focus reported above.
  if (w.route.after === 'compact' && w.route.afterKeepalives === 0 && ka.epoch === epoch) {
    const instructions = compactFocus(reply)
    ka.isAfterWrapDue = true
    // Between turns: a compaction rejects while a turn runs. A prompt or a
    // turn since the wrap answered (the epoch moved) cancels it.
    $.clock.after(1_000, () => {
      ka.isAfterWrapDue = false
      if (ka.epoch === epoch) void serialize(ka, () => compactAfterWrap($, ka, instructions))
    })
  }
  return true
}

/** A relay's compaction with the handoff as its instructions, then, where
 *  a resume is due and no operator prompt came meanwhile, the resume turn.
 *  Only a compaction that ran without a skip is followed by the resume.
 *  attend hears how each went; after a wrap's relay a failure stops the
 *  relay, and the next check hands the reply over. A compaction that
 *  rejects because a turn started meanwhile is deferred, not failed. The
 *  caller holds the keepalive chain.
 *
 *  The boundary tool's compact and doubt run the same path (`trigger`
 *  boundary): attend hears of each with `--trigger boundary`, so the resume
 *  counts toward `max_relays`; the resume is read once the compaction ran,
 *  and a compaction that ran with no resume due, or that failed, goes to
 *  the run's own `onNoResume` and `onFail`. attend refuses to count a
 *  boundary compaction while a relay wrap is pending (`compacted` exits
 *  non-zero): no resume follows it, and it goes to `onFail`. A relay
 *  wrap's run sets `isRelayRunning`, which a boundary compaction stands
 *  down for.
 *
 *  References:
 *  - ADR-417 item 4: the compaction and the resume after a relay wrap.
 *  - ADR-418 item 2, item 14: the drain from `relay_at_pct`, which refuses
 *    `continue` until a compaction, a resume or a fill under the drain
 *    point ends it (ADR-417 item 2(a), as amended).
 *  - ADR-418 §13: self-relays count toward `max_relays`; a boundary
 *    compaction ends the drain as a relay's does. */
async function relayCompact($: $, mod: Mod, r: RelayRun) {
  if (r.trigger !== undefined) return compactAndResume($, mod, r)
  // A relay wrap's own run: a boundary compaction stands down meanwhile.
  mod.ka.isRelayPending = false
  mod.ka.isRelayRunning = true
  try {
    await compactAndResume($, mod, r)
  } finally {
    mod.ka.isRelayRunning = false
  }
}

/** The body of [`relayCompact`]. */
async function compactAndResume($: $, mod: Mod, r: RelayRun) {
  const ka = mod.ka
  const operatorThen = ka.operatorEpoch
  const epochThen = ka.epoch
  const isWrapRelay = r.trigger === undefined
  let failed: string | undefined
  try {
    const c = await $.session.compact({ instructions: r.instructions })
    if (c.skip !== undefined) failed = `skipped: ${String(c.skip)}`
  } catch (err) {
    // A turn that started after attend's word rejects the compaction:
    // attend recorded none, and that turn's end judges again.
    if (mod.running.size > 0 || ka.epoch !== epochThen) {
      if (ka.operatorEpoch === operatorThen) r.defer('a turn started while it ran')
      return
    }
    failed = String(err)
  }
  if (failed !== undefined) {
    $.ui.log(`attend: the relay's compaction failed: ${failed}`)
    await run($, compactedArgv(failed, r.trigger))
    await r.onFail()
    return
  }
  await markCompacted($)
  const counted = await run($, compactedArgv(undefined, r.trigger))
  if (!isWrapRelay && counted.exitCode !== 0) {
    $.ui.log(`attend: attend did not count the boundary's compaction (${oneLine(counted.stderr || counted.stdout) || `exit ${counted.exitCode}`}), so no resume follows it`)
    await r.onFail()
    return
  }
  // Once attend recorded the compaction it has cleared its drain. The
  // check that ordered it still said draining, and the resume's turn may
  // reach the boundary tool before any turn's end refreshes the flag. A
  // report attend refused keeps its drain and the flag, so the next turn's
  // end still reports the low fill that ends it.
  if (counted.exitCode === 0) ka.isDraining = false
  if (ka.operatorEpoch !== operatorThen) return
  const resume = await r.resume()
  if (resume === null) {
    await r.onNoResume()
    return
  }
  const isEntered = await $.prompt
    .submit({ text: resume })
    .then(x => x.drop === undefined)
    .catch(() => false)
  await run($, resumedArgv(isEntered ? undefined : 'the resume prompt did not enter', r.trigger))
  if (isEntered) {
    if (isWrapRelay) ka.relayReply = undefined
    await setKeepaliveRow($, k => rowAfterResume(k, r.relayCount + 1, r.maxRelays))
  } else {
    await r.onFail()
  }
}

/** One relay compaction ([`relayCompact`]): its instructions; the resume,
 *  read once the compaction ran, null for none; the count before it; what
 *  started it; how a turn that started defers it; and what follows a
 *  compaction or resume that failed, and one that ran with no resume. */
type RelayRun = {
  instructions: string
  resume: () => Promise<string | null>
  relayCount: number
  maxRelays: number
  trigger: RelayTrigger
  defer: (why: string) => void
  onFail: () => Promise<void>
  onNoResume: () => Promise<void>
}

/** A relay after a wrap, at attend's word in `d`: a failure stops the relay,
 *  and the next check hands the reply over. */
function wrapRelay($: $, mod: Mod, d: Decision, instructions: string): RelayRun {
  const judgeAgain = async () => {
    $.clock.after(RELAY_CHECK_MS, () => void checkKeepalive($, mod))
  }
  return {
    instructions,
    resume: async () => d.resume,
    relayCount: d.relayCount,
    maxRelays: d.maxRelays,
    trigger: undefined,
    defer: why => deferRelay($, mod.ka, why),
    onFail: judgeAgain,
    onNoResume: async () => {},
  }
}

/** A relay's compaction waits for the turn that started before it could
 *  run: logged, and judged again once that turn ends.
 *
 *  References:
 *  - ADR-417 item 4: a turn before the compaction cancels it, and the next
 *    turn's end judges again. */
function deferRelay($: $, ka: Keepalive, why: string) {
  ka.isRelayPending = true
  $.ui.log(`attend: the relay's compaction waits for the turn that started: ${why}; that turn's end judges again`)
}

/** A stopped relay's reply, sent over attend to the route's recipient,
 *  opening with its handoff line, which names why the relay stopped; a
 *  refused send is written to the wrap file instead. Where this module
 *  holds no reply (it reloaded since the wrap), attend's `handoff`, the
 *  handoff file's text, is sent in its place. The boundary tool's doubt
 *  passes the handoff file's text as `text`, which is sent whatever reply
 *  the module holds. Returns where it went.
 *
 *  References:
 *  - ADR-417 item 5: a stopped relay hands its reply to the operator.
 *  - ADR-418 §11: doubt sends the handoff to the operator over attend. */
async function sendRelayHandoff($: $, ka: Keepalive, route: WrapRoute, handoff: string | null, text?: string): Promise<HandoffSent> {
  const reply = text ?? ka.relayReply ?? handoff ?? 'The reply is in the session transcript.'
  if (text === undefined) ka.relayReply = undefined
  if (isOpenChannel(route.to)) return { kind: 'unsent', why: `${route.to} reaches every listening session` }
  const r = await run($, wrapSendArgv(route, reply))
  if (r.exitCode === 0) return { kind: 'sent', to: route.to }
  const why = refusalDetail(route.to, r)
  if (route.file === '') return { kind: 'unsent', why }
  const saved = await run($, saveArgv('refused', why, route.file), undefined, reply)
  return saved.exitCode === 0 ? { kind: 'saved', to: route.to, file: route.file } : { kind: 'unsent', why }
}

/** The compaction after the wrap, with the wrap's focus; attend records
 *  that it ran, or why it did not. A compaction attend recorded ends the
 *  drain, here as in attend. The caller holds the keepalive chain.
 *
 *  References:
 *  - ADR-417 item 4: the compaction after a wrap.
 *  - ADR-418 item 2, item 14: the drain, which a compaction ends. */
async function compactAfterWrap($: $, ka: Keepalive, instructions: string) {
  let failed: string | undefined
  try {
    const r = await $.session.compact({ instructions })
    if (r.skip === undefined) await markCompacted($)
    else failed = `skipped: ${String(r.skip)}`
  } catch (err) {
    failed = String(err)
    $.ui.log(`attend: the compaction after the wrap failed: ${failed}`)
  }
  // The row took attend's word before the compaction ran.
  if (failed !== undefined) await setKeepaliveRow($, k => (k?.state === 'compacted' ? { ...k, state: 'wrapped', compactedAt: null } : k))
  const recorded = await run($, compactedArgv(failed))
  if (failed === undefined && recorded.exitCode === 0) ka.isDraining = false
}

/** A wrap that went in and was never routed: its turn never started or
 *  was not recognised, or never ended with an answer before the cache
 *  lapsed, or the operator prompted first. attend records it as unfinished.
 *  The wrap is cleared before the first await, so a caller may fire it. */
async function reportUnrouted($: $, ka: Keepalive, why: string) {
  ka.wrap = undefined
  await serialize(ka, () => run($, wrappedArgv('unfinished', why)))
}

// ── the boundary tool ───────────────────────────────────────────────────
//
// The agent's wrap ends with attend_boundary, in any turn. The handler
// checks the handoff, gathers the brief, applies the mod's refusals, and
// only then asks the judge; it settles the judge's verdict with the agent's
// call and records the move with attend, which decides whether a
// compaction may run and whether a resume follows it, and arms the exit on
// stop and doubt. The mod carries out the move attend recorded. A doubt
// sends the handoff to the operator at once; a compact, and a doubt with
// relay on and the operator away, compact once the tool's turn has ended,
// with attend's instructions, the focus first, through the relay's
// compaction path. boundary.ts holds the rules.

/** One boundary call: a refusal, or the verdict and the move.
 *
 *  References:
 *  - ADR-418 §10: the refusals come first and none reaches the judge.
 *  - ADR-418 §11: doubt sends the handoff to the operator over attend.
 *  - ADR-418 §12: the stop, compact and continue rows.
 *  - ADR-418 §13: the mod refuses to arm the exit until the handoff with
 *    the wrap's id exists; self-relays count toward `max_relays`. Amended
 *    2026-12-03: a compact call carries a focus and is judged in any turn,
 *    one the operator started or a typed `/wrap` ran included. */
async function boundary($: $, mod: Mod, e: unknown) {
  const input = boundaryInput(e)
  if ('error' in input) return { result: input.error, isError: true as const }
  // The relay setting as it stands now, as a wrap reads it; ways that
  // cannot answer reads relay off, the side that never resumes. Relay
  // runs only where keepwarm does: with keepwarm off no tick carries a
  // relay out, so the boundary runs as relay off.
  //
  // References:
  // - ADR-417 item 1: the relay setting is read when a wrap starts.
  const config = await readConfig($, mod.cwd)
  const relay = isRelayOn(mod, config)
  const handoff = await readHandoff($, mod, input.wrapId)
  if ('refusal' in handoff) return { result: handoff.refusal, isError: true as const }
  // An operator prompt that started this turn, or one queued while it
  // runs, which starts the next.
  const operatorTurn = mod.turnStart.isOperator || mod.nextTurn.isOperator
  const status = await readStatus($)
  const agents = await inFlightAgents($)
  const r = await run($, briefArgv(handoff.path, mod.cwd), BRIEF_TIMEOUT_MS, briefInput({
    agents,
    tasks: await taskList($),
    window: mod.contextWindow,
    operatorPromptAtMs: mod.ka.operatorPromptAtMs,
    ended: mod.ended,
    operatorInTurn: operatorTurn,
    compactedThisSession: status.sinceCompaction?.isCompaction,
    turnsSinceCompaction: status.sinceCompaction?.turns,
    compactedAtMs: status.sinceCompaction?.atMs,
    focus: input.focus,
  }))
  const brief = r.exitCode === 0 ? parseBrief(r.stdout) : undefined
  // The wrap the mod asked for owns what follows it.
  const w = mod.ka.wrap
  const isModWrap = w?.turnId !== undefined && mod.running.has(w.turnId)
  // The drain point as the turn-end fill path reads it, the lowest attend
  // could find the fill past.
  const drainAt = mod.contextWindow === undefined ? undefined : drainAtTokens(mod.config, mod.contextWindow, 'on', mod.ka.nativeAt)
  const facts = { inFlight: inFlightOf(brief, agents), draining: relay && drainsNow(mod.ka.isDraining, brief, drainAt), operatorTurn, isModWrap }
  const refused = refusalOf(input.own, facts)
  if (refused) return refusedResult(refused, relay)
  const { judged, isFallback } = brief
    ? await judgeBoundary($, handoff.path, r.stdout)
    : { judged: doubtOf(`the brief could not be gathered (attend keepwarm brief exited ${r.exitCode})`), isFallback: true }
  const settled = settle(input.own, judged.verdict, facts, relay, isFallback)
  if (config.relay && !relay) settled.notes.unshift('Relay is on, but keepwarm is off, so no tick carries a relay out: this boundary runs as relay off.')
  const argvOf = (move: Parameters<typeof judgedArgv>[1]) => judgedArgv(input.wrapId, move, judged, input.own, operatorTurn, input.focus, handoff.path)
  const recorded = await serialize(mod.ka, () => run($, argvOf(settled.record)))
  if (recorded.exitCode !== 0) return boundaryResult({ judged, plan: settled, relay, recorded, isArmed: false })
  const rec = parseRecorded(recorded.stdout)
  // attend's recorded move wins, and its instructions and resume are the
  // only ones the mod compacts and resumes with.
  const { plan, again } = followRecord(settled, rec, operatorTurn)
  let isArmed = rec?.isArmed ?? (plan.record === 'stop' || plan.record === 'doubt')
  let isActedOn = rec?.isActedOn ?? true
  if (again !== undefined) {
    const r2 = await serialize(mod.ka, () => run($, argvOf(again)))
    const rec2 = r2.exitCode === 0 ? parseRecorded(r2.stdout) : undefined
    isArmed = again === 'stop' && r2.exitCode === 0 && (rec2?.isArmed ?? true)
    isActedOn = rec2?.isActedOn ?? isActedOn
  }
  // With keepwarm off no tick acts on the exit, and the mod runs no check.
  if (isArmed && isActedOn) await armJudged($, mod)
  // attend resolves where the doubt's handoff goes and its handoff line.
  let sent: HandoffSent | undefined
  if (plan.isHandoffSent) sent = rec?.route ? await sendRelayHandoff($, mod.ka, rec.route, null, handoff.text) : { kind: 'no-route' }
  const relays = relaysOf(brief)
  if ((plan.move === 'compact' || plan.move === 'doubt') && rec?.instructions) {
    mod.ka.boundary = {
      move: plan.move,
      instructions: rec.instructions,
      // Relay runs only where keepwarm does: elsewhere no resume follows.
      resume: plan.move === 'compact' && relay ? rec.resume : null,
      relayCount: relays?.n ?? 0,
      maxRelays: relays?.max ?? 0,
      // With the operator in the turn, nothing the compaction leads to
      // arms the exit.
      stopArgv: plan.move === 'compact' && !operatorTurn ? argvOf('stop') : null,
      continueArgv: judgedArgv(input.wrapId, 'continue', judged, input.own, false, undefined, handoff.path),
      operatorThen: mod.ka.turnOperatorEpoch,
    }
  }
  if (plan.move === 'doubt') await setKeepaliveRow($, rowAfterDoubt)
  const after: AfterCompact =
    rec?.resume && relay
      ? { resume: true, relays }
      : { resume: false, why: rec?.noResume ?? (relay ? 'attend gave no resume' : 'relay does not run in this session'), isOperatorTurn: operatorTurn }
  return boundaryResult({ judged, plan, relay, recorded, isArmed, isActedOn, after, hasFocus: input.focus !== undefined, sent })
}

/** Whether relay runs for the boundary tool: the relay setting, where
 *  keepwarm runs the policy that carries a relay out. */
function isRelayOn(mod: Mod, config: ModConfig): boolean {
  return config.relay && keepaliveApplies(config, mod.isInteractive)
}

/** attend armed the exit: the policy check carries it out, in a session
 *  whose settings run none too, as for a stop recorded by hand. While a
 *  main-loop turn runs, its end sets the timer. */
async function armJudged($: $, mod: Mod) {
  if (mod.ka.exit !== undefined) return
  setExit(mod, 'judged')
  if (mod.running.size === 0) await armKeepalive($, mod, (await $.clock.now()) + firstCheckMs(mod.config))
}

/** A main-loop turn ended with a boundary compaction waiting: it runs
 *  between turns, unless a turn starts first, which defers it to that
 *  turn's end. An operator prompt that comes first cancels it: one that
 *  arrives once it waits clears it (prompt.submit), and one typed in the
 *  tool's own turn, before the call or after it, has moved the operator
 *  epoch since that turn started, which the compaction checks
 *  ([`compactBoundary`]). It stands down while a relay wrap is pending or
 *  running, since that relay compacts and resumes at the same turn's end,
 *  and while the compaction after the policy's wrap is due, since that
 *  wrap's route decides what follows it.
 *
 *  References:
 *  - ADR-417 item 4: the mod compacts and resumes only between turns.
 *  - ADR-418 §13 (amended 2026-12-03): the compaction runs after the turn
 *    ends, and an operator prompt that comes first cancels it. */
function scheduleBoundary($: $, mod: Mod) {
  const b = mod.ka.boundary
  if (!b || mod.running.size > 0) return
  // The relay's own check runs at this turn's end too: it is the one that
  // compacts. So does the compaction after the policy's wrap.
  if (isCompactionOwned(mod.ka)) {
    mod.ka.boundary = undefined
    standDown($, mod.ka)
    return
  }
  const epoch = mod.ka.epoch
  $.clock.after(RELAY_CHECK_MS, () => {
    if (mod.ka.boundary !== b) return
    if (mod.running.size > 0 || mod.ka.epoch !== epoch) {
      $.ui.log("attend: the boundary's compaction waits for the turn that started before it; it runs once that turn ends")
      return
    }
    mod.ka.boundary = undefined
    if (isCompactionOwned(mod.ka)) {
      standDown($, mod.ka)
      return
    }
    void serialize(mod.ka, () => compactBoundary($, mod, b))
  })
}

/** A relay wrap is pending or running: it owns the compaction. */
function isRelayBusy(ka: Keepalive): boolean {
  return ka.isRelayPending || ka.isRelayRunning
}

/** A relay wrap, or the compaction after the policy's wrap, owns this turn
 *  end's one compaction. */
function isCompactionOwned(ka: Keepalive): boolean {
  return isRelayBusy(ka) || ka.isAfterWrapDue
}

function standDown($: $, ka: Keepalive) {
  $.ui.log(
    isRelayBusy(ka)
      ? "attend: a relay wrap is pending, so the boundary's compaction stands down; the relay compacts and resumes"
      : "attend: the compaction after the wrap is due, so the boundary's compaction stands down",
  )
}

/** The boundary's compaction through the relay's path, with attend's
 *  instructions and resume. It runs only where nothing changed since its
 *  turn ended: an operator prompt meanwhile cancels it and records the same
 *  wrap as continue, and a relay wrap that became pending takes it over. It
 *  runs whatever the relay setting says. After a compact the resume goes
 *  in where attend gave one, relay, read again, still runs, and tasks
 *  remain or anything is in flight. With no resume, or where the
 *  compaction or the resume failed, attend records the same wrap as a
 *  stop, which arms the exit, with the operator away; in the operator's
 *  turn the session waits for their next prompt, armed with nothing, and a
 *  compaction that failed records the wrap as continue. A doubt submits no
 *  resume: its exit is armed and its handoff sent already. The caller
 *  holds the keepalive chain.
 *
 *  References:
 *  - ADR-418 §12: the compact row: the mod compacts with the handoff, then
 *    resumes when tasks remain or stops when none do.
 *  - ADR-418 §13 (amended 2026-12-03): a compaction runs whatever the
 *    relay setting says; a resume follows only with relay on, the operator
 *    away, tasks open and room under `max_relays`; otherwise the session
 *    compacts and waits for the operator. */
async function compactBoundary($: $, mod: Mod, b: BoundaryCompaction) {
  const ka = mod.ka
  if (ka.operatorEpoch !== b.operatorThen) {
    await cancelBoundary($, b, 'the operator prompted')
    return
  }
  if (isCompactionOwned(ka)) {
    standDown($, ka)
    return
  }
  const stop = async () => {
    if (b.stopArgv === null) return
    const r = await run($, b.stopArgv)
    const rec = r.exitCode === 0 ? parseRecorded(r.stdout) : undefined
    if (r.exitCode === 0 && (rec?.isArmed ?? true) && (rec?.isActedOn ?? true)) await armJudged($, mod)
  }
  const fail = async () => {
    if (b.stopArgv !== null) await stop()
    else if (b.move === 'compact') await run($, b.continueArgv)
  }
  const isRelay = isRelayOn(mod, await readConfig($, mod.cwd))
  if (b.resume !== null && !isRelay) $.ui.log("attend: relay no longer runs in this session, so no resume follows the boundary's compaction")
  await relayCompact($, mod, {
    instructions: b.instructions,
    resume: async () => (isRelay && b.resume !== null && (hasTasks(await taskList($)) || isBusy(await inFlightNow($, mod))) ? b.resume : null),
    relayCount: b.relayCount,
    maxRelays: b.maxRelays,
    trigger: 'boundary',
    defer: why => {
      ka.boundary = b
      $.ui.log(`attend: the boundary's compaction waits for the turn that started: ${why}; it runs once that turn ends`)
    },
    onFail: fail,
    onNoResume: stop,
  })
}

/** A boundary compaction that had not run is cancelled, `why`: an
 *  operator prompt came first, or the policy's wrap ended and its route
 *  decides what follows. attend records the same wrap again as continue,
 *  so its ledger and the status card claim no compaction. */
async function cancelBoundary($: $, b: BoundaryCompaction, why: string) {
  $.ui.log(`attend: ${why}, so the boundary's compaction does not run; the handoff stands as a checkpoint`)
  await run($, b.continueArgv)
}

/** What is in flight now: the agents from `$.agent.list()`, and the shells
 *  and watchers through a fresh brief, less those the mod heard finish. */
async function inFlightNow($: $, mod: Mod): Promise<InFlight> {
  const agents = await inFlightAgents($)
  const r = await run($, BRIEF_ARGV, BRIEF_TIMEOUT_MS, briefInput({ agents, ended: mod.ended }))
  return inFlightOf(r.exitCode === 0 ? parseBrief(r.stdout) : undefined, agents)
}

/** This session's handoff path, as `ways handoff path` names it for the
 *  directory the session started in, asked at each read so the mod and the
 *  wrap skill name the file at the same moment; otherwise why ways named
 *  none.
 *
 *  References:
 *  - ADR-519 item 1 (amended 2026-12-15): one handoff per session; ways
 *    owns its path. */
async function sessionHandoff($: $, mod: Mod): Promise<{ path: string } | { failure: string }> {
  let session: string
  try {
    session = await $.session.id()
  } catch (err) {
    return { failure: `the session id could not be read: ${oneLine(String(err))}` }
  }
  const r = await run($, handoffPathArgv(session, mod.cwd), HANDOFF_PATH_TIMEOUT_MS)
  const path = r.exitCode === 0 ? parseHandoffPath(r.stdout) : undefined
  return path === undefined ? { failure: handoffPathFailure(r) } : { path }
}

/** This session's handoff, with its text, when its first line carries the
 *  wrap's id; otherwise the refusal. A missing handoff, or one whose first
 *  line lacks the wrap id, asks whether the session was wrapped first; a
 *  path ways could not name says why, and asks for no new wrap.
 *
 *  References:
 *  - ADR-418 §13 (amended 2026-12-03): a refusal for a missing handoff, or
 *    one whose first line lacks the wrap id, asks whether the session was
 *    wrapped first.
 *  - ADR-519 item 1: the handoff is the session's own. */
async function readHandoff($: $, mod: Mod, wrapId: string): Promise<{ path: string; text: string } | { refusal: string }> {
  const found = await sessionHandoff($, mod)
  if ('failure' in found) return { refusal: handoffPathRefusal(found.failure) }
  const path = found.path
  let text: string
  try {
    text = await $.fs.read(path)
  } catch {
    return { refusal: wrapFirst(`${path} is missing`) }
  }
  return handoffCarries(text, wrapId) ? { path, text } : { refusal: wrapFirst(`The first line of ${path} does not carry wrap=${wrapId}`) }
}

/** The agent loops in flight, one line each; undefined where the list
 *  cannot be read, so the brief's Stop record answers. */
async function inFlightAgents($: $): Promise<string[] | undefined> {
  try {
    return agentLines(await $.agent.list())
  } catch {
    return undefined
  }
}

/** The session's task list through the TaskList tool; undefined where it
 *  cannot be read, and the brief reports it unknown. */
async function taskList($: $) {
  try {
    const r = await $.tool.call({ tool: 'TaskList' } as never)
    return taskLines((r as { result?: unknown }).result)
  } catch {
    return undefined
  }
}

/** The judge's verdict: ways answers on a key engine; on claude-code it
 *  prints the job, which goes through `$.model.complete` with no tools and
 *  no history, and ways parses the answer. Anything else is a fallback
 *  doubt (`isFallback`).
 *
 *  References:
 *  - ADR-418 §10: the judge decides and never works; the mod keeps only
 *    the verdict line. */
async function judgeBoundary($: $, handoff: string, conditions: string): Promise<{ judged: Judged; isFallback: boolean }> {
  const session = await $.session.id()
  const out = parseJudgeOut(await run($, judgeArgv(session, handoff), JUDGE_TIMEOUT_MS, conditions))
  if (out.kind === 'verdict') return { judged: out.judged, isFallback: false }
  if (out.kind === 'fallback') return { judged: doubtOf(out.reason), isFallback: true }
  let answer: string
  try {
    answer = answerOf(await $.model.complete(requestOf(out.job)))
  } catch {
    // The engine refused to send the call (a blocked model, a bad cap).
    answer = JSON.stringify({ reason: 'error' })
  }
  const parsed = parseJudgeOut(await run($, parseArgv(session), PARSE_TIMEOUT_MS, answer))
  if (parsed.kind === 'verdict') return { judged: parsed.judged, isFallback: false }
  return { judged: doubtOf(parsed.kind === 'fallback' ? parsed.reason : 'the parse printed a job'), isFallback: true }
}

export const register: Register = on => {
  const mod: Mod = {
    config: { ...DEFAULT_CONFIG },
    canPoll: false,
    isInteractive: false,
    cwd: '.',
    running: new Set(),
    isPolling: false,
    isTicking: false,
    ticker: undefined,
    lastPollMs: 0,
    lastPeersMs: 0,
    lastKeepwarmMs: 0,
    lastBeatMs: 0,
    isBeatPlain: false,
    lastActivityMs: 0,
    ids: new Map(),
    active: false,
    pending: [],
    isPendingCold: false,
    submitTries: 0,
    joined: new Set(),
    isStarted: false,
    isRelistening: false,
    move: undefined,
    gaveUp: undefined,
    isMoveListened: false,
    startWatch: undefined,
    lapseEvents: undefined,
    contextTokens: undefined,
    heldNote: undefined,
    host: undefined,
    lastHost: undefined,
    hostFor: undefined,
    isListeningOff: false,
    isListenOwed: false,
    hostRespawns: [],
    isHostStopped: false,
    isHostWaiting: false,
    spawnHost: undefined,
    isCueWaiting: false,
    ka: {
      applies: false,
      gate: 'unknown',
      gateAtMs: -Infinity,
      skills: null,
      isLegacyAttend: false,
      isDated: undefined,
      timer: undefined,
      chain: Promise.resolve(),
      epoch: 0,
      heldPromptMs: undefined,
      retries: 0,
      wrap: undefined,
      nativeAt: undefined,
      fillDue: undefined,
      isDraining: false,
      isRelayPending: false,
      isRelayRunning: false,
      relayReply: undefined,
      operatorEpoch: 0,
      turnOperatorEpoch: 0,
      operatorPromptAtMs: undefined,
      relay: false,
      exit: undefined,
      isExitRead: false,
      owedResetMs: undefined,
      askAtMs: 0,
      askWaitMs: 0,
      isHoldSaid: false,
      generation: 0,
      boundary: undefined,
      isAfterWrapDue: false,
    },
    contextWindow: undefined,
    nextTurn: { isOperator: false },
    turnStart: { isOperator: false },
    ended: [],
  }

  on('session.start', async ($, e, next) => {
    mod.cwd = e.cwd
    mod.config = await readConfig($, e.cwd)
    // attend.install or attend.enabled false: the mod is unavailable,
    // nothing is listed.
    if (!mod.config.install) return next(e)
    mod.canPoll = e.isInteractive || mod.config.headlessPoll
    mod.isInteractive = e.isInteractive
    // A reload in the middle of a /clear or a /resume takes the move up, and
    // asks attend for nothing until it settles.
    const { move } = await readStatus($)
    if (move) adoptMove(mod, move)
    // Dormant or not.
    await settleLedger($, mod)
    mod.ka.applies = keepaliveApplies(mod.config, e.isInteractive, mod.ka.exit !== undefined)
    mod.ka.relay = mod.config.relay
    // The first check reads where the transcript stands (a resumed session
    // may be warm) and records the gate for the status card.
    if (mod.ka.applies) await armKeepalive($, mod, (await $.clock.now()) + POLICY_START_MS)
    await registerListen($)
    // The boundary tool, whatever the relay setting: relay decides only
    // whether a resume follows a compaction. A -p run or an SDK session
    // runs no policy check, so no exit could be carried out there.
    //
    // References:
    // - ADR-418 §12: the tool the agent calls.
    if (e.isInteractive) await $.tool.register(BOUNDARY_TOOL)
    // The count of turns and minutes since the last compaction may run
    // from here, the session's start. The first main-loop turn decides,
    // once a resumed transcript has surely loaded (turn.start); a reload
    // keeps the count it had.
    const startedAt = await $.clock.now()
    await updateStatus($, s => (s.sinceCompaction === null && s.startedAtMs === null ? { ...s, startedAtMs: startedAt } : s))
    mod.isStarted = true
    // The move's watch runs on this hook's `$`: session.end's bound aborts
    // the waits of its own.
    mod.startWatch = () => watchMove($, mod)
    // The lapse after a /clear likewise, not awaited: session.end's bound
    // aborts an in-flight call of its own and the lapse would be lost.
    mod.lapseEvents = () => void lapseEvents($)
    // The host's spawn, likewise: a tool call's `$` ends with its hook.
    // A host whose module unloaded has no one left to tell how it ended.
    mod.spawnHost = want => void runHost($, mod, want).catch(() => undefined)
    // A reload finds the mode in $.state; a new process (`claude --resume`)
    // finds the session id in the record of sessions that listened, or the
    // project's config starts it, as it does every session there.
    const id = await $.session.id()
    const kept = await readStatus($)
    // A reload keeps the stop exit the row shows: the policy check carries
    // it on until the operator's prompt.
    const keptExit = kept.keepalive?.state
    if ((keptExit === 'armed' || keptExit === 'finished') && setExit(mod, keptExit)) {
      await armKeepalive($, mod, (await $.clock.now()) + POLICY_START_MS)
    }
    if (mod.move) watchMove($, mod)
    const wasActive = isActive(kept) || (await readListened($)).includes(id)
    if (wasActive || startsActive(mod)) {
      // Listed by turn one; listening and the first drain follow the hook.
      // Active from here, so a /clear before activate runs keeps it. A
      // reload keeps a held-back note the cold start will not report again.
      mod.active = true
      mod.heldNote = kept.heldNote ?? undefined
      await registerActiveTools($)
      $.clock.after(0, () => void activate($, mod, id))
    } else {
      // Dormant: attend's drain delivers nothing to this session either.
      $.clock.after(0, () => void run($, LISTEN_OFF_ARGV))
    }
    return next(e)
  })

  // A /clear or an in-session /resume ends the conversation and the process
  // goes on under another session id, with no session.start, and Claude
  // Code empties this plugin's $.state. session.end with reason `clear` or
  // `resume` is the engine's word for it. The id that goes on shows later,
  // so this hook records the move as plain data and makes no call on its own
  // `$`, whose waits session.end's short bound aborts: mod.startWatch()
  // schedules the watch (watchMove), and mod.lapseEvents() the lapse of the
  // queued notices, on session.start's `$`. The mod
  // hooks no classic.* event: where an organization manages Claude Code, its
  // policy plugin sends those past the plugins a person installs. An exit, a
  // logout or a -p run's end changes nothing here; at process start
  // session.start alone reads the record.
  on('session.end', ($, e, next) => {
    // A /clear is a boundary too: notices queued for the ended session lapse
    // before the new one reads them. Its peer messages still follow.
    if (e.reason === 'clear') mod.lapseEvents?.()
    if (mod.isStarted && mod.startWatch && (e.reason === 'clear' || e.reason === 'resume')) {
      mod.isMoveListened = false
      recordMove(mod, e.sessionId, e.reason, mod.active)
      endLedger(mod, e.reason === 'clear')
      mod.startWatch()
    }
    return next(e)
  })

  // A compaction drops the earlier preamble from the model's view, so the
  // next delivery shows it in full. session.compact passes over the plugins
  // a person installs where an organization manages Claude Code, so the mod
  // reads a compaction from what reaches it there: the person's /compact
  // once it has run and left the fill unreported, its own compaction after a
  // wrap (markCompacted), and the context fill falling below half between
  // two measurements, as an automatic compaction usually leaves it.
  on('command.run', { command: 'compact' }, async ($, e, next) => {
    const done = await next(e)
    if (await isFillCleared($)) await markCompacted($)
    return done
  })

  on('session.measure', async ($, e, next) => {
    const before = mod.contextTokens
    mod.contextTokens = e.context.tokens
    mod.contextWindow = e.context.window > 0 ? e.context.window : mod.contextWindow
    if (isContextReset(before, e.context.tokens)) await markCompacted($)
    // Relay's fill path: a turn's end past the drain point asks attend,
    // once no turn runs, which judges the drain and the hard line. The
    // native threshold may lower the drain point, so the mod asks wherever
    // attend could find it past. A turn's end under the drain point while
    // the session drains asks attend once, which ends the drain: the
    // context was compacted or cleared.
    //
    // References:
    // - ADR-418 item 14: a fill at the drain point drains, and one at the
    //   hard line wraps.
    const { tokens, window } = e.context
    const ka = mod.ka
    if (ka.applies && ka.relay && tokens !== undefined && window > 0) {
      const isPast = tokens >= drainAtTokens(mod.config, window, 'on', ka.nativeAt)
      if (isPast || ka.isDraining) {
        ka.fillDue = { tokens, window }
        if (!isPast) ka.isDraining = false
        if (mod.running.size === 0) await armKeepalive($, mod, (await $.clock.now()) + RELAY_CHECK_MS)
      }
    }
    return next(e)
  })

  // A /goal typed while the mod is loaded: attend records whether one is
  // active, and stops the relay once one that was active has ended. It is
  // recorded in either mode, since relay may be turned on later in the
  // session. `/goal clear` clears it; `/goal` alone shows it.
  //
  // References:
  // - ADR-417 item 6: the end of a goal ends the relay.
  on('command.run', { command: 'goal' }, async ($, e, next) => {
    const done = await next(e)
    const args = (e.args ?? '').trim()
    if (mod.ka.applies && args !== '') {
      void serialize(mod.ka, () => run($, goalArgv(!/^(clear|off|stop|none|reset)$/i.test(args))))
    }
    return done
  })

  // A `/wrap` the operator types starts an operator's turn: the wrap's
  // call to the boundary tool is judged with the operator in the turn, so
  // no resume follows its compaction and no exit is armed.
  //
  // References:
  // - ADR-418 §13 (amended 2026-12-03): a typed `/wrap` calls the tool to
  //   compact, and is judged.
  on('command.run', { command: 'wrap' }, async ($, e, next) => {
    if (OPERATOR_ORIGINS.has(e.origin?.kind ?? '')) mod.nextTurn = { isOperator: true }
    return next(e)
  })

  on('tool.call', { tool: 'mcp__attend__attend_boundary' }, async ($, e) => boundary($, mod, e))

  // A boundary recorded by hand (`attend keepwarm judged --move stop`, or a
  // `--verdict stop` with no `--move`) may arm an exit, which attend carries
  // out at its ticks; a stop or a doubt arms, and a continue or a compact
  // does not. The policy check runs from here, in a session whose settings
  // run none too, and the turn's end sets its timer; a check that finds no
  // exit ends it.
  //
  // References:
  // - ADR-418 item 14, item 2(c): after a `stop` the idle path runs the
  //   armed exit.
  on('tool.call', { tool: 'Bash' }, async ($, e, next) => {
    const done = await next(e)
    const command = (e as { command?: unknown }).command
    // Where no main-loop turn runs, a subagent's call say, no turn's end
    // sets the timer: armJudged sets it.
    if (mod.isStarted && typeof command === 'string' && isJudgedArming(command)) await armJudged($, mod)
    return done
  })

  // The operator's next prompt while a message waits on a lapsed cache, or
  // while the cold start's held-back note waits: what is pending enters
  // beside it, read in the same turn, rather than as a turn the operator
  // never asked for.
  on('prompt.submit', async ($, e, next) => {
    // Any prompt (a schedule, a peer, a task notice) moves the epoch, so a
    // check in flight queues nothing behind its turn; only the operator's
    // starts the count again.
    mod.ka.epoch += 1
    // A task notice that reports background work ended, with when it came:
    // the boundary's brief takes the work out of the last Stop's record
    // when the notice came after that Stop.
    //
    // References:
    // - ADR-418 §10: the shells and watchers in flight come from the last
    //   Stop's record.
    if (e.origin.kind === 'task-notification') {
      const ids = finishedTaskIds(e.text)
      if (ids.length > 0) mod.ended = withEnded(mod.ended, ids, await $.clock.now())
    }
    if (!OPERATOR_ORIGINS.has(e.origin.kind)) return next(e)
    mod.nextTurn.isOperator = true
    // Whether or not the policy applies: a compaction already running
    // submits no resume after it, and one waiting on the chain stands down.
    mod.ka.operatorEpoch += 1
    mod.ka.operatorPromptAtMs = await $.clock.now()
    // The operator came first: a boundary compaction still waiting does
    // not run, and attend records the wrap as continue. Never awaited: the
    // prompt must not wait on the chain a check holds.
    //
    // References:
    // - ADR-418 §13 (amended 2026-12-03): an operator prompt that comes
    //   before the compaction cancels it.
    const b = mod.ka.boundary
    if (b) {
      mod.ka.boundary = undefined
      void serialize(mod.ka, () => cancelBoundary($, b, 'the operator prompted'))
    }
    await keepaliveOperator($, mod)
    const isHeldCold = (await readStatus($)).cacheLapsed || mod.isPendingCold
    if (mod.heldNote === undefined && !isHeldCold) return next(e)
    if (isHeldCold) await updateStatus($, s => ({ ...s, cacheLapsed: false }))
    if (!(await isOn($, mod))) return next(e)
    return enterWithPending($, mod, e, next, isHeldCold)
  })

  // The main loop's turns only: a subagent's or a background agent's run
  // is a turn of its own loop and can outlast the operator's attention by
  // half an hour, while the main loop idles and a message should wake it.
  on('turn.start', async ($, e, next) => {
    if (e.agentId !== undefined) return next(e)
    mod.running.add(e.turnId)
    mod.turnStart = mod.nextTurn
    mod.nextTurn = { isOperator: false }
    mod.ka.turnOperatorEpoch = mod.ka.operatorEpoch
    // Nothing is due while a main-loop turn runs, and a check in flight
    // submits nothing. The turn the wrap's own text started is the wrap's.
    mod.ka.epoch += 1
    mod.ka.timer?.cancel()
    mod.ka.timer = undefined
    const w = mod.ka.wrap
    if (w && w.turnId === undefined) {
      if (isWrapTurn(e.text ?? '', w.text)) w.turnId = e.turnId
      else w.sawTurn = true
    }
    mod.lastActivityMs = await $.clock.now()
    // A turn under the id that goes on, before the watch has read it; a
    // turn while the id still reads as one that ended leaves the watch on.
    if (mod.move || mod.gaveUp) await settleIfMoved($, mod)
    // The count since the last compaction runs listening or not, where it
    // is known. The first turn after session.start decides it: from the
    // session's start in a new conversation, unknown over a resumed
    // transcript until the mod sees a compaction. Keepwarm's ping turns
    // count too: the mod does not mark them.
    //
    // References:
    // - ADR-418 §13 (amended 2026-12-03): the judge reads the turns and
    //   minutes since the last compaction.
    const isListening = await isOn($, mod)
    const kept = await readStatus($)
    const startedAt = kept.sinceCompaction === null ? kept.startedAtMs : null
    const decided = startedAt === null ? undefined : (await hasEarlierReply($)) ? null : { turns: 0, atMs: startedAt, isCompaction: false }
    await updateStatus($, s => {
      const since = decided !== undefined && s.sinceCompaction === null ? decided : s.sinceCompaction
      return {
        ...s,
        sinceCompaction: since && { ...since, turns: since.turns + 1 },
        ...(decided !== undefined ? { startedAtMs: null } : {}),
        ...(isListening ? { turnsSinceFull: s.turnsSinceFull + 1 } : {}),
      }
    })
    return next(e)
  })

  // The wrap's own answer: its turn's first step that ended it. A peer
  // message the Stop hook drains, or a notification, continues the turn
  // with more steps, and their answer is not the wrap.
  on('turn.step', async function* ($, e, next) {
    const r = yield* next(e)
    const w = mod.ka.wrap
    if (e.agentId === undefined && w && w.turnId === e.turnId && w.reply === undefined && r.stopReason === 'end_turn') w.reply = r.answer
    return r
  })

  on('turn.complete', async ($, e, next) => {
    // Read first: a prompt can come while the rest of the chain runs.
    const endedAtMs = await $.clock.now()
    const done = await next(e)
    if (e.agentId !== undefined) return done
    mod.running.delete(e.turnId)
    mod.lastActivityMs = await $.clock.now()
    void settleLedger($, mod)
    await keepaliveTurnEnded($, mod, e, endedAtMs)
    scheduleBoundary($, mod)
    // Whatever the Stop hook left (or all of it, where no Stop hook runs).
    if (mod.canPoll) $.clock.after(250, () => void tick($, mod, true))
    return done
  })

  on('tool.call', { tool: 'mcp__attend__attend_listen' }, async $ => {
    // attend's last answer, which the poll keeps, says whether listening
    // went off since; the reply says what this call changed.
    const s = await readStatus($)
    const was = !isActive(s) ? 'dormant' : mod.isListeningOff || s.listening === false ? 'off' : 'listening'
    await registerActiveTools($)
    return listenResult(await activate($, mod, await $.session.id(), true), was, mod.canPoll)
  })

  on('tool.call', { tool: 'mcp__attend__attend_send' }, async ($, e) => {
    if (!(await isOn($, mod))) return DORMANT_REFUSAL
    const a = input<{ message: unknown; channel: unknown; to: unknown }>(e)
    const message = typeof a.message === 'string' ? a.message : ''
    if (message.trim() === '') return { result: 'message is empty; nothing sent', isError: true }
    const channel = typeof a.channel === 'string' && a.channel.trim() !== '' ? a.channel : undefined
    const to = typeof a.to === 'string' && a.to.trim() !== '' ? a.to : undefined
    mod.lastActivityMs = await $.clock.now()
    return toolResult(await run($, sendArgv(message, channel, to)), 'attend message send')
  })

  on('tool.call', { tool: 'mcp__attend__attend_reply' }, async ($, e) => {
    if (!(await isOn($, mod))) return DORMANT_REFUSAL
    const a = input<{ message: unknown; re: unknown }>(e)
    const message = typeof a.message === 'string' ? a.message : ''
    if (message.trim() === '') return { result: 'message is empty; nothing sent', isError: true }
    // A handle this module delivered maps here; any other (one the Stop-hook
    // drain printed) goes to attend as written, which resolves it.
    const raw = typeof a.re === 'string' ? a.re.trim().replace(/^~/, '') : ''
    const re = raw === '' ? undefined : mod.ids.get(raw) ?? raw
    mod.lastActivityMs = await $.clock.now()
    return toolResult(await run($, replyArgv(message, re)), 'attend message reply')
  })

  on('tool.call', { tool: 'mcp__attend__attend_join' }, async ($, e) => {
    if (!(await isOn($, mod))) return DORMANT_REFUSAL
    const a = input<{ channel: unknown }>(e)
    const channel = typeof a.channel === 'string' ? a.channel.trim() : ''
    if (channel === '') return { result: 'channel is empty; nothing joined', isError: true }
    mod.lastActivityMs = await $.clock.now()
    const r = await run($, joinArgv(channel))
    if (r.exitCode === 0) {
      const label = `#${channel.replace(/^[#@]/, '')}`
      mod.joined.add(label)
      await updateStatus($, s => ({ ...s, channels: [...new Set([...s.channels, label])] }))
    }
    return toolResult(r, 'attend channel join')
  })

  on('tool.call', { tool: 'mcp__attend__attend_peers' }, async $ => {
    if (!(await isOn($, mod))) return DORMANT_REFUSAL
    const r = await run($, PEERS_ARGV)
    if (r.exitCode === 0) await updateStatus($, s => ({ ...s, peers: parsePeerCount(r.stdout) }))
    return toolResult(r, 'attend peer list')
  })

  // One row while active, in the shape of the operator's statusline: peers,
  // unread (or waiting, while the cache is cold), channels, and the keepalive
  // policy's segment while it runs. Name and project are the statusline's.
  // Dormant draws the keepalive segment alone while it shows, else nothing.
  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    if (e.props.hasSurvey) return next(e)
    const text = rowText(await readStatus($), await $.clock.now())
    if (text === undefined) return next(e)
    const { Box, Text } = $.ui.resolve(e)
    return (
      <Box flexDirection="row">
        <Text color={SUBTLE}>{'\uE0B6'}</Text>
        <Text color={FG} backgroundColor={SUBTLE}>
          {' '}
          {text}{' '}
        </Text>
        <Text color={SUBTLE}>{'\uE0B4'}</Text>
      </Box>
    )
  })

  // The human's row for a delivery this plugin submitted: one dim line per
  // message. ctrl+o (isExpanded) and rows of any other origin keep the
  // engine's drawing. The model still reads the full framed text.
  on('ui.render', { component: 'UserMessage' }, ($, e, next) => {
    const { origin, isExpanded, text } = e.props
    if (isExpanded || origin.kind !== 'plugin' || origin.name !== PLUGIN) return next(e)
    const lines = peerLines(text)
    if (!lines) return next(e)
    const { Box, Text } = $.ui.resolve(e)
    return (
      <Box flexDirection="column">
        {lines.map((l, i) => (
          <Text key={String(i)} dimColor wrap="truncate-end">
            {l}
          </Text>
        ))}
      </Box>
    )
  })
}
