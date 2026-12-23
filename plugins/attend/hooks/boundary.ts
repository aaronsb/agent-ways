// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

// The boundary tool's pure pieces: its spec, the mod's refusals, the brief's
// input, the judge's output and verdict, the disagreement rule, the move the
// mod carries out, and the tool's result. No `$` here, so the tests exercise
// them directly; register.tsx makes the calls.
//
// References:
// - ADR-418 §10: the judge decides and never works; the mod keeps only the
//   verdict; the working agent's call stays out of the brief; when the two
//   calls disagree, the more reversible move wins; the refusals come first.
// - ADR-418 §11: in relay mode doubt stops, and the handoff goes to the
//   operator over attend.
// - ADR-418 §12: the stop, compact and continue rows of the tool's table.
// - ADR-418 §13: every stop writes a handoff, the handoff is the exit flag,
//   and self-relays count toward `max_relays`. Amended 2026-12-03:
//   self-compaction is judged in any turn, a typed `/wrap` included; a
//   compact call carries a focus; a compaction runs whatever the relay
//   setting says, and a resume follows it only with relay on, the operator
//   away, tasks open and room under `max_relays`.
// - ADR-418 §14 item 2(b): the agent's own wrap calls the boundary tool.

import { ATTEND, WAYS, oneLine, parseRoute, textArg } from './lib.ts'
import type { WrapRoute } from './lib.ts'

/** The agent's own call, as the wrap skill's boundary mode passes it. */
export type Call = 'stop' | 'compact' | 'continue'
/** The judge's verdict. */
export type Verdict = Call | 'doubt'
export type Sufficiency = 'sufficient' | 'holds-detail'

/** The verdict fields the mod keeps from the judge, and nothing else. */
export type Judged = { verdict: Verdict; handoff: Sufficiency; reason: string; turnsLeft: number; nextStep: string }

/** `ways handoff path` for Claude Code session `session` that started in
 *  `project`. ways owns the path, in its state folder, keyed by attend's
 *  key of the project the session started in and by the member id, a
 *  Claude Code session's own id. The mod asks at each read, so it and the
 *  wrap skill name the file at the same moment, and passes the file to
 *  every attend verb that reads the handoff, so they all name one file.
 *
 *  References:
 *  - ADR-519 item 1 (amended 2026-12-15): one handoff per session in the
 *    state folder, keyed by attend's project key; nothing else computes
 *    the path. */
export function handoffPathArgv(session: string, project: string): string[] {
  return [WAYS, 'handoff', 'path', '--session', session, '--harness', 'claude-code', '--project', project]
}

/** The path `ways handoff path` printed: its one line, a markdown file;
 *  undefined for anything else. */
export function parseHandoffPath(stdout: string): string | undefined {
  const line = stdout.trim()
  return line !== '' && !line.includes('\n') && line.endsWith('.md') ? line : undefined
}

/** The refusal when ways names no handoff path: `why`, the exit status and
 *  stderr of the lookup. A session that wrapped has a handoff; the lookup
 *  failed, so the refusal does not send the agent to wrap again. */
export function handoffPathRefusal(why: string): string {
  return `attend_boundary could not learn this session's handoff path: ${why}`
}

/** What a failed `ways handoff path` run says: its exit status and stderr,
 *  or that it printed no path. */
export function handoffPathFailure(r: { exitCode: number; stdout: string; stderr: string }): string {
  const err = oneLine(r.stderr.trim())
  if (r.exitCode !== 0) return err === '' ? `ways exited ${r.exitCode}` : `ways exited ${r.exitCode}: ${err}`
  return `ways printed no path${r.stdout.trim() === '' ? '' : `: ${oneLine(r.stdout.trim())}`}`
}
export const BRIEF_ARGV = [ATTEND, 'keepwarm', 'brief'] as const

/** The tool. Its description holds for either relay setting, since the
 *  setting is read at each check and can change after it registers; the
 *  result names the mode the call ran under. */
export const BOUNDARY_TOOL = {
  name: 'attend_boundary',
  description:
    'Call this at the end of a wrap, after the handoff is written: `/wrap boundary` when a piece of work has landed, and a wrap whose next move is a compaction, in any turn, one the operator started included. A judge, a separate model call that reads only the handoff, the focus and the conditions the mod measures, decides whether the session stops, compacts or continues; the mod refuses some calls first (a stop while agents, shells or watchers are in flight; continue while the session drains). A compact call passes focus, the compact message of the wrap\'s closing `/compact` line. A compaction keeps the focus and the handoff, runs once the turn ends, and an operator prompt that comes first cancels it. A resume follows it only with mods.attend.continuity.relay on, the operator away, tasks open and room under max_relays; otherwise the session waits for the operator. A doubt arms the exit and sends the handoff to the operator over attend, and compacts only with relay on and the operator away. The result names the outcome and what to do next; act on it, not on your own call.',
  inputSchema: {
    type: 'object',
    properties: {
      wrap_id: { type: 'string', description: "The wrap id on the handoff's first line (wrap=<id>)." },
      own_call: {
        type: 'string',
        enum: ['stop', 'compact', 'continue'],
        description: 'Your own call: stop, compact or continue, as the wrap skill defines them. The mod records it beside the judge\'s verdict; it does not reach the judge.',
      },
      focus: {
        type: 'string',
        description: 'The compact message: what the `/compact <focus>` line closing the wrap would say. Required when own_call is compact. The judge reads it, and the compaction keeps it ahead of the handoff.',
      },
    },
    required: ['wrap_id', 'own_call'],
  },
  isDeferred: false,
} as const

/** A wrap id: 8 to 64 letters, digits and `-`, as attend checks it. */
export function isWrapId(s: string): boolean {
  return /^[0-9A-Za-z-]{8,64}$/.test(s)
}

/** What every refusal that finds no wrap behind the call opens with, and
 *  says to do.
 *
 *  References:
 *  - ADR-418 §13 (amended 2026-12-03): a refusal for a missing focus or a
 *    missing handoff asks whether the session was wrapped first. */
export const WRAP_FIRST = 'Did you wrap the session first?'
const WRAP_STEPS = `Run the wrap skill: it writes the session's handoff, at the path ways handoff path prints, with wrap=<id> on its first line. Then call attend_boundary with that wrap_id, and with own_call compact pass focus, the compact message of the wrap's closing /compact line. Nothing was judged and nothing is armed.`

/** A refusal that finds no wrap behind the call: `why`, then the steps. */
export function wrapFirst(why: string): string {
  return `${WRAP_FIRST} ${why}. ${WRAP_STEPS}`
}

/** The most a focus may hold, in characters, counted as code points as
 *  attend counts them: the one line of a wrap's closing `/compact`. attend
 *  keeps as much of it ahead of the handoff (`ways_core::handoff::FOCUS_CAP`),
 *  and the focus goes to attend as one argument. */
export const FOCUS_CAP = 2_000

/** The tool's input, or why it cannot be used. A compact carries a focus
 *  that holds more than whitespace, and no focus passes [`FOCUS_CAP`]. */
export function boundaryInput(e: unknown): { wrapId: string; own: Call; focus?: string } | { error: string } {
  const a = (e ?? {}) as { wrap_id?: unknown; own_call?: unknown; focus?: unknown }
  const wrapId = typeof a.wrap_id === 'string' ? a.wrap_id.trim() : ''
  if (!isWrapId(wrapId)) return { error: wrapFirst(`wrap_id ${JSON.stringify(wrapId)} is no wrap id`) }
  const own = typeof a.own_call === 'string' ? a.own_call.trim() : ''
  if (own !== 'stop' && own !== 'compact' && own !== 'continue') return { error: `own_call ${JSON.stringify(own)} is not stop, compact or continue` }
  const focus = typeof a.focus === 'string' ? a.focus.trim() : ''
  if (own === 'compact' && focus === '') return { error: wrapFirst('A compact call carries focus, and this one has none') }
  const chars = [...focus].length
  if (chars > FOCUS_CAP) return { error: `focus is ${chars} characters, past the ${FOCUS_CAP.toLocaleString('en-US')} a compaction keeps: pass the one line of the wrap's closing /compact` }
  return focus === '' ? { wrapId, own } : { wrapId, own, focus }
}

/** Whether the handoff's first line carries `wrap=<id>`, as one word. */
export function handoffCarries(text: string, wrapId: string): boolean {
  const first = text.split('\n', 1)[0] ?? ''
  return first.split(/\s+/).includes(`wrap=${wrapId}`)
}

// ── what is in flight, and the refusals ─────────────────────────────────

/** What is still running, one line each: the agents from `$.agent.list()`,
 *  the shells and watchers from the last Stop's record through the brief,
 *  less the ones the mod heard end after that Stop. */
export type InFlight = { agents: string[]; shells: string[]; watchers: string[] }

/** What the refusals and the move read. `operatorTurn`: an operator's
 *  prompt started the turn the call runs in, or waits to start the next.
 *  `isModWrap`: the turn is the wrap the mod itself asked for. */
export type Facts = { inFlight: InFlight; draining: boolean; operatorTurn: boolean; isModWrap: boolean }

export type Refusal = { call: Verdict; why: string; todo: string }

/** The in-flight agent loops, one line each: started, running a turn, or
 *  waiting on work of their own, as agentsInFlight counts them. */
export function agentLines(list: readonly { status: string; description?: string; type?: string; name?: string }[]): string[] {
  return list
    .filter(a => a.status === 'pending' || a.status === 'running' || a.status === 'waiting')
    .map(a => oneLine(`${a.name ?? a.type ?? 'agent'}: ${a.description ?? ''} (${a.status})`))
}

/** The task list as `TaskList` returns it, split as the brief takes it. */
export function taskLines(result: unknown): { open: string[]; inProgress: string[] } | undefined {
  const tasks = (result as { tasks?: unknown } | undefined)?.tasks
  if (!Array.isArray(tasks)) return undefined
  const line = (t: { id?: unknown; subject?: unknown }) => oneLine(`#${String(t.id ?? '?')} ${String(t.subject ?? '')}`)
  const of = (status: string) => tasks.filter(t => (t as { status?: unknown }).status === status).map(t => line(t as never))
  return { open: of('pending'), inProgress: of('in_progress') }
}

/** The task notification's frame. A `<task-notification>` block opens
 *  with a header, one tag per line: `<task-id>`, the id the Stop hook's
 *  `background_tasks` gives the task, and for a task that ended its
 *  `<status>`. The body follows from the first `<summary>`, `<result>`,
 *  `<event>` or `<usage>`, and holds the task's own words, which may quote
 *  either tag. A monitor's event carries no status of its own: the monitor
 *  runs on. */
const FRAME = /<(\/?)task-notification>/g
const BODY = /<(summary|result|event|usage|\/?task-notification)>/
const ENDED = new Set(['completed', 'failed', 'killed', 'stopped'])

/** The value of `tag` on a line of its own in `header`. */
function headerTag(header: string, tag: string): string | undefined {
  return new RegExp(`^<${tag}>([^<\\n]*)</${tag}>\\s*$`, 'm').exec(header)?.[1]?.trim() || undefined
}

/** The ids of the background tasks a task notification reports ended, read
 *  from each outermost notification's header. A notification quoted inside
 *  another's body is not read. */
export function finishedTaskIds(text: string): string[] {
  const ids: string[] = []
  let depth = 0
  for (const m of text.matchAll(FRAME)) {
    if (m[1] === '/') {
      depth = Math.max(0, depth - 1)
      continue
    }
    if (depth++ > 0) continue
    const rest = text.slice(m.index + m[0].length)
    const at = rest.search(BODY)
    const header = at === -1 ? rest : rest.slice(0, at)
    const id = headerTag(header, 'task-id')
    const status = headerTag(header, 'status')
    if (id !== undefined && status !== undefined && ENDED.has(status)) ids.push(id)
  }
  return ids
}

/** A background task a task notification reported ended, and when the mod
 *  heard it, in epoch milliseconds. */
export type Ended = { id: string; atMs: number }

/** How many ends the mod keeps. */
const ENDED_KEPT = 200

/** `seen` with each of `ids` heard at `atMs`, one entry per id, newest
 *  last, the newest `max` kept. Claude Code keeps a task's id when it
 *  resumes an agent, so an id can end more than once: its latest end
 *  replaces the one before, and the brief counts an end only when it came
 *  after the Stop whose record it corrects. */
export function withEnded(seen: readonly Ended[], ids: readonly string[], atMs: number, max = ENDED_KEPT): Ended[] {
  const all = [...seen.filter(e => !ids.includes(e.id)), ...ids.map(id => ({ id, atMs }))]
  return all.slice(Math.max(0, all.length - max))
}

/** What the mod passes `attend keepwarm brief` on stdin: what only it sees.
 *  `ended`: the background tasks a task notification reported ended, with
 *  when the mod heard each. The brief takes those heard after the last
 *  Stop out of that Stop's record, since a boundary runs inside a turn,
 *  before the turn's own Stop. `operatorInTurn`: an operator's prompt
 *  started the turn or waits to start the next. `turnsSinceCompaction`
 *  and `compactedAtMs`: the main-loop turns since the last compaction the
 *  mod saw, and when it saw it, or the session's start.
 *  `compactedThisSession`: whether those run from a compaction, false
 *  when they run from the session's start or a /clear. All three are left
 *  out while the mod has seen neither, as after a resume, so the brief
 *  reports them unknown. `focus`: the compact message the agent gave. The
 *  working agent's own call is never in it.
 *
 *  References:
 *  - ADR-418 §10: the conditions row of the brief table.
 *  - ADR-418 §13 (amended 2026-12-03): the judge reads the focus, whether
 *    the operator is in the turn, and the turns and minutes since the last
 *    compaction. */
export function briefInput(o: {
  agents?: string[]
  tasks?: { open: string[]; inProgress: string[] }
  window?: number
  operatorPromptAtMs?: number
  ended?: readonly Ended[]
  operatorInTurn?: boolean
  compactedThisSession?: boolean
  turnsSinceCompaction?: number
  compactedAtMs?: number
  focus?: string
}): string {
  const doc: Record<string, unknown> = {}
  if (o.agents) doc.agents_in_flight = o.agents
  if (o.ended && o.ended.length > 0) doc.background_finished = o.ended.map(e => ({ id: e.id, at_ms: Math.floor(e.atMs) }))
  if (o.tasks) {
    doc.tasks_open = o.tasks.open
    doc.tasks_in_progress = o.tasks.inProgress
  }
  if (o.window !== undefined && o.window > 0) doc.window = o.window
  if (o.operatorPromptAtMs !== undefined) doc.operator_prompt_at = Math.floor(o.operatorPromptAtMs / 1000)
  if (o.operatorInTurn !== undefined) doc.operator_in_turn = o.operatorInTurn
  if (o.compactedThisSession !== undefined) doc.compacted_this_session = o.compactedThisSession
  if (o.turnsSinceCompaction !== undefined) doc.turns_since_compaction = o.turnsSinceCompaction
  if (o.compactedAtMs !== undefined) doc.compacted_at = Math.floor(o.compactedAtMs / 1000)
  if (o.focus !== undefined) doc.focus = o.focus
  return JSON.stringify(doc)
}

/** The brief's conditions as an object, or undefined where it printed none. */
export function parseBrief(stdout: string): Record<string, unknown> | undefined {
  try {
    const v = JSON.parse(stdout) as unknown
    return typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : undefined
  } catch {
    return undefined
  }
}

/** Whether the session drains at this boundary: attend's last decision
 *  said so (`isDraining`), and the fill the brief read now is not under
 *  the drain point (`drainAt`, in tokens). A fill under it means the
 *  context was compacted or cleared since that decision, which ends the
 *  drain; the mod's flag hears of that only at a turn's end. A brief with
 *  no fill, or no drain point, leaves the decision's word.
 *
 *  References:
 *  - ADR-418 item 2, item 14: the drain from `relay_at_pct` refuses
 *    `continue`; a compaction, a resume or a fill under the drain point
 *    ends it (ADR-417 item 2(a), as amended).
 *  - ADR-418 item 13: the refusal and the continue-to-compact rewrite
 *    read this one value.
 *  - ADR-417 item 4: the relay's compaction and resume, after which the
 *    resumed turn may reach the boundary before any turn's end. */
export function drainsNow(isDraining: boolean, brief: Record<string, unknown> | undefined, drainAt: number | undefined): boolean {
  const fill = brief?.fill_tokens
  return isDraining && !(typeof fill === 'number' && drainAt !== undefined && fill < drainAt)
}

/** What is in flight: the mod's agents where it could read them, else the
 *  brief's, and the brief's shells and watchers. A list the brief reports
 *  unknown counts as none. */
export function inFlightOf(brief: Record<string, unknown> | undefined, agents: string[] | undefined): InFlight {
  const lines = (k: string) => {
    const v = brief?.[k]
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []
  }
  return { agents: agents ?? lines('agents_in_flight'), shells: lines('shells_in_flight'), watchers: lines('watchers_in_flight') }
}

function count(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`
}

function inFlightCount(f: InFlight): number {
  return f.agents.length + f.shells.length + f.watchers.length
}

/** `2 agents and 1 shell`, or undefined when nothing is in flight. */
export function inFlightText(f: InFlight): string | undefined {
  const parts = [
    f.agents.length > 0 ? count(f.agents.length, 'agent', 'agents') : '',
    f.shells.length > 0 ? count(f.shells.length, 'shell', 'shells') : '',
    f.watchers.length > 0 ? count(f.watchers.length, 'watcher', 'watchers') : '',
  ].filter(p => p !== '')
  if (parts.length === 0) return undefined
  return parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`
}

const COLLECT = 'Finish the work in flight and collect its reports, then run /wrap boundary again at the next boundary.'

/** The mod's refusal of `call`, or undefined. Things in flight refuse a
 *  stop (and a doubt, which stops), since exiting would end them; they do
 *  not refuse a compaction, which leaves them running. During the drain
 *  continue is refused. In the turn of a wrap the mod asked for, a
 *  compaction is refused: what follows that wrap is the mod's, by the route
 *  the policy gave it (a compaction after it, keepalives, or a lapse), and
 *  one turn's end compacts once. Otherwise the judge decides a compaction,
 *  in any turn. The same rules hold for the agent's call, before the
 *  judge, and for the move the mod would carry out after it.
 *
 *  References:
 *  - ADR-418 §10: the mod's refusals come first.
 *  - ADR-418 §13 (amended 2026-12-03): self-compaction is judged in any
 *    turn, one the operator started included.
 *  - ADR-414 item 6: what follows the policy's wrap is its route. */
export function refusalOf(call: Verdict, f: Facts): Refusal | undefined {
  const busy = inFlightText(f.inFlight)
  if ((call === 'stop' || call === 'doubt') && busy !== undefined) {
    return { call, why: `${busy} ${inFlightCount(f.inFlight) === 1 ? 'is' : 'are'} in flight, and a stop would end them`, todo: COLLECT }
  }
  if (call === 'continue' && f.draining) {
    return { call, why: 'the session drains, and from the drain point continue is off the table', todo: 'Finish the work in flight, then call attend_boundary again with own_call compact or stop.' }
  }
  if (call === 'compact' && f.isModWrap) {
    return { call, why: 'this turn is the wrap the attend mod asked for, and the mod carries out what follows that wrap', todo: 'End the wrap as its prompt says; the mod carries out what follows it.' }
  }
  return undefined
}

// ── the judge ────────────────────────────────────────────────────────────

/** `ways judge continuance` for the handoff, the brief on stdin. `--host`:
 *  on the claude-code engine the mod sends the job itself. */
export function judgeArgv(session: string, handoff: string): string[] {
  return [WAYS, 'judge', 'continuance', '--session', session, '--handoff', handoff, '--host']
}

/** The `$.model.complete` answer to a job, read on stdin. */
export function parseArgv(session: string): string[] {
  return [WAYS, 'judge', 'continuance', '--session', session, '--parse', '--host']
}

/** The job `ways judge continuance` prints on claude-code. */
export type Job = { model: string; system: string; prompt: string; max_tokens: number; timeout_ms: number }

export type JudgeOut = { kind: 'verdict'; judged: Judged } | { kind: 'job'; job: Job } | { kind: 'fallback'; reason: string }

function isJob(v: unknown): v is Job {
  if (typeof v !== 'object' || v === null) return false
  const j = v as Record<string, unknown>
  return typeof j.model === 'string' && typeof j.system === 'string' && typeof j.prompt === 'string' && typeof j.max_tokens === 'number' && typeof j.timeout_ms === 'number'
}

const VERDICTS: readonly Verdict[] = ['stop', 'compact', 'continue', 'doubt']
const MAX_LINE = 400

/** The five verdict fields of `v`, or undefined where any is missing or not
 *  in its form. Other keys are dropped. */
export function verdictOf(v: unknown): Judged | undefined {
  if (typeof v !== 'object' || v === null) return undefined
  const o = v as Record<string, unknown>
  const line = (k: string) => {
    const s = o[k]
    if (typeof s !== 'string') return undefined
    const t = oneLine(s)
    return t === '' ? undefined : t.slice(0, MAX_LINE)
  }
  const verdict = o.verdict
  const handoff = o.handoff
  const turns = o.turns_left
  const reason = line('reason')
  const nextStep = line('next_step')
  if (typeof verdict !== 'string' || !VERDICTS.includes(verdict as Verdict)) return undefined
  if (handoff !== 'sufficient' && handoff !== 'holds-detail') return undefined
  if (typeof turns !== 'number' || !Number.isInteger(turns) || turns < 0) return undefined
  if (reason === undefined || nextStep === undefined) return undefined
  return { verdict: verdict as Verdict, handoff, reason, turnsLeft: turns, nextStep }
}

/** What `ways judge continuance` printed: a verdict, a job, or a fallback.
 *  Output that is none of them is a fallback naming why. */
export function parseJudgeOut(r: { exitCode: number; stdout: string; stderr: string }): JudgeOut {
  if (r.exitCode !== 0) return { kind: 'fallback', reason: `ways judge continuance exited ${r.exitCode}: ${oneLine(r.stderr || r.stdout).slice(0, MAX_LINE)}` }
  let v: unknown
  try {
    v = JSON.parse(r.stdout.trim())
  } catch {
    return { kind: 'fallback', reason: 'ways judge continuance printed no JSON' }
  }
  const o = (typeof v === 'object' && v !== null ? v : {}) as Record<string, unknown>
  if (typeof o.fallback === 'string') return { kind: 'fallback', reason: oneLine(o.fallback).slice(0, MAX_LINE) }
  if ('job' in o) return isJob(o.job) ? { kind: 'job', job: o.job } : { kind: 'fallback', reason: 'ways judge continuance printed a job the mod cannot send' }
  const judged = verdictOf(o)
  return judged ? { kind: 'verdict', judged } : { kind: 'fallback', reason: 'ways judge continuance printed no verdict' }
}

/** The job as `$.model.complete` takes it: no tools and no history. */
export function requestOf(job: Job) {
  return { model: job.model, system: job.system, prompt: job.prompt, maxTokens: job.max_tokens, timeoutMs: job.timeout_ms }
}

/** The verdict object alone from a model's reply: the reply itself where it
 *  is one JSON object, else the last JSON object in it that carries a
 *  `verdict`. Prose around the object is dropped; a reply with no such
 *  object is passed on whole, and the parse finds no verdict in it.
 *
 *  References:
 *  - ADR-418 §10: the mod keeps only the verdict line and discards
 *    anything else. */
export function verdictText(reply: string): string {
  const t = reply.trim()
  if (isVerdictObject(t)) return t
  let found: string | undefined
  for (let i = t.indexOf('{'); i !== -1; i = t.indexOf('{', i + 1)) {
    const end = objectEnd(t, i)
    if (end === -1) continue
    const s = t.slice(i, end + 1)
    if (isVerdictObject(s)) found = s
  }
  return found ?? t
}

function isVerdictObject(s: string): boolean {
  try {
    const v = JSON.parse(s) as unknown
    return typeof v === 'object' && v !== null && !Array.isArray(v) && 'verdict' in v
  } catch {
    return false
  }
}

/** The index of the `}` that closes the object opening at `start`, strings
 *  skipped; -1 where it does not close. */
function objectEnd(s: string, start: number): number {
  let depth = 0
  let inString = false
  for (let i = start; i < s.length; i++) {
    const c = s[i]
    if (inString) {
      if (c === '\\') i++
      else if (c === '"') inString = false
    } else if (c === '"') inString = true
    else if (c === '{') depth++
    else if (c === '}' && --depth === 0) return i
  }
  return -1
}

/** The answer `--parse` reads, from `$.model.complete`'s result: the
 *  verdict object alone where the model answered. */
export function answerOf(r: { isAnswered: boolean; text?: string; usage?: unknown; reason?: string }): string {
  return JSON.stringify(r.isAnswered ? { text: verdictText(r.text ?? ''), usage: r.usage } : { reason: r.reason ?? 'no text', usage: r.usage })
}

/** No judge, a fallback, or an unparsable reply: doubt. The handoff is
 *  taken to hold detail, the side that keeps the session warm longer.
 *
 *  References:
 *  - ADR-418 §10: doubt when the judge cannot tell. */
export function doubtOf(reason: string): Judged {
  return { verdict: 'doubt', handoff: 'holds-detail', reason: oneLine(`no verdict from the judge: ${reason}`).slice(0, MAX_LINE), turnsLeft: 0, nextStep: 'the operator reads the handoff' }
}

// ── the move ─────────────────────────────────────────────────────────────

/** What the mod carries out. `compact`: it compacts with the focus and the
 *  handoff once the tool's turn ends, then resumes, arms the exit, or
 *  waits for the operator. `doubt`: the exit is armed, the handoff goes to
 *  the operator, and the mod compacts with it and submits no resume. */
export type Move = 'stop' | 'compact' | 'continue' | 'doubt'

/** Whether a fallback doubt compacts as the judge's own doubt does with
 *  relay on. A fallback doubt is one no verdict produced: the brief could
 *  not be gathered, the judge failed or timed out, or its reply did not
 *  parse. It does not compact: the mod arms the exit and sends the handoff,
 *  relay on or off, since no judge has read the handoff. attend records it
 *  as `--move doubt`, and the mod ignores the compaction instructions
 *  attend returns for it.
 *
 *  References:
 *  - ADR-418 §10: doubt when the judge cannot tell.
 *  - ADR-418 §11: in relay mode doubt stops, and the handoff goes to the
 *    operator over attend. */
export const FALLBACK_DOUBT_COMPACTS = false

/** The relay count the brief reports: resumes since the operator's last
 *  prompt, of `max_relays`. */
export type Relays = { n: number; max: number }

/** The plan: `move`, what the session does, where a doubt that may not
 *  compact (relay off, or the operator's turn) is a stop; `record`, the
 *  move attend records (`--move`), which arms the exit on stop and doubt;
 *  `isHandoffSent`, the handoff goes to the operator over attend; the
 *  lines that say why the move differs from the judge's verdict; what the
 *  agent does next; and the refusal, where the move the verdict led to was
 *  refused. */
export type Plan = { move: Move; record: Move; isHandoffSent: boolean; notes: string[]; todo: string; refused?: Refusal; isFixHandoff: boolean }

const TODO_STOP = 'End the turn and start nothing new. An operator prompt disarms the exit.'
const TODO_CONTINUE = 'Go back to work at DO NEXT. The handoff stands as the checkpoint for an exit that cannot run a wrap.'
const TODO_COMPACT = 'End the turn now and start nothing new: the mod compacts once it ends.'
const TODO_COMPACT_OPERATOR = 'Finish your answer to the operator and end the turn; start nothing new. The mod compacts once the turn ends, unless the operator prompts first.'

/** The relay count from the brief's `relays`, or undefined where it
 *  reports none (`unknown`). */
export function relaysOf(brief: Record<string, unknown> | undefined): Relays | undefined {
  const r = brief?.relays as { n?: unknown; max?: unknown } | undefined
  if (typeof r !== 'object' || r === null) return undefined
  const { n, max } = r
  return typeof n === 'number' && Number.isInteger(n) && typeof max === 'number' && Number.isInteger(max) ? { n, max } : undefined
}

/** The move from the judge's verdict `v` and the agent's `own` call.
 *
 *  - Own continue against a judge's stop or compact: the more reversible
 *    move wins, so the agent fixes the handoff and continues; nothing is
 *    armed. Own stop against compact: an armed stop beats a compaction.
 *  - During the drain a continue verdict goes on as a compaction.
 *  - A compact stands whatever the relay setting, the relay count or the
 *    operator: attend decides whether a resume follows it.
 *  - A doubt compacts only with relay on, the operator away, and a verdict
 *    from the judge; otherwise it stops without compacting. A fallback
 *    doubt (`isFallback`: no verdict came back) never compacts
 *    ([`FALLBACK_DOUBT_COMPACTS`]).
 *  - The refusals then hold for the move: a stop or a doubt with things in
 *    flight arms nothing, and the agent collects their reports.
 *
 *  References:
 *  - ADR-418 §10: when the two calls disagree, the more reversible move
 *    wins.
 *  - ADR-418 §11: in relay mode doubt stops, and the handoff goes to the
 *    operator over attend.
 *  - ADR-418 §12: the stop, compact and continue rows.
 *  - ADR-418 §13 (amended 2026-12-03): a compaction runs whatever the relay
 *    setting says, in any turn; a doubt keeps its rows. */
export function settle(own: Call, v: Verdict, f: Facts, relay: boolean, isFallback = false): Plan {
  if (own === 'continue' && (v === 'stop' || v === 'compact')) {
    return {
      move: 'continue',
      record: 'continue',
      isHandoffSent: false,
      notes: [`The judge said ${v} and your call was continue: the more reversible move wins, so nothing is armed. The handoff is missing what you see.`],
      todo: 'Add what is missing to the handoff, then go back to work at DO NEXT.',
      isFixHandoff: true,
    }
  }
  const notes: string[] = []
  let move: Move = v
  if (own === 'stop' && move === 'compact') {
    move = 'stop'
    notes.push('The judge said compact and your call was stop: an armed stop beats a compaction.')
  }
  if (move === 'continue' && f.draining) {
    move = 'compact'
    notes.push('The session drains, so the continue verdict goes on as a compaction.')
  }
  // A doubt stops either way, and compacts only with relay on, the
  // operator away, and a verdict from the judge.
  let record: Move = move
  const isFallbackStop = isFallback && !FALLBACK_DOUBT_COMPACTS
  if (move === 'doubt' && (!relay || f.operatorTurn || isFallbackStop)) {
    notes.push(
      !relay
        ? 'Relay is off in this session: doubt stops without compacting, and the handoff goes to the operator over attend.'
        : f.operatorTurn
          ? 'The operator prompted this turn: doubt stops without compacting, and the handoff goes to the operator over attend.'
          : 'The judge gave no verdict, so this doubt stops without compacting, and the handoff goes to the operator over attend.',
    )
    move = 'stop'
    record = 'doubt'
  }
  const refused = refusalOf(record, f)
  if (refused) return { move: 'continue', record: 'continue', isHandoffSent: false, notes, todo: refused.todo, refused, isFixHandoff: false }
  const todo = move === 'compact' ? (f.operatorTurn ? TODO_COMPACT_OPERATOR : TODO_COMPACT) : move === 'continue' ? TODO_CONTINUE : TODO_STOP
  return { move, record, isHandoffSent: record === 'doubt', notes, todo, isFixHandoff: false }
}

/** `attend keepwarm judged --json` for the boundary: the judge's verdict,
 *  its sufficiency answer, the agent's call, the move the mod asks for,
 *  which arms the exit on stop and doubt, and the judge's reason.
 *  `--operator-turn`: an operator's prompt started the turn or waits to
 *  start the next, so no resume follows a compact and a doubt does not
 *  compact. `--focus`: the compaction's instructions open with it. A
 *  second record of the same wrap replaces the first, as after a
 *  compaction that left no tasks.
 *
 *  References:
 *  - ADR-418 §14 item 4: the ledger records the judge's verdict, its
 *    sufficiency answer and the working agent's own call.
 *  - ADR-418 §13 (amended 2026-12-03): the compaction's instructions are
 *    the focus, then attend's from the handoff. */
export function judgedArgv(wrapId: string, move: Move, j: Judged, own: Call, isOperatorTurn = false, focus?: string, handoffFile?: string): string[] {
  const file = handoffFile === undefined ? [] : ['--handoff-file', handoffFile]
  const argv = [ATTEND, 'keepwarm', 'judged', '--json', '--wrap', wrapId, ...file, '--verdict', j.verdict, '--handoff', j.handoff, '--own', own, '--move', move, textArg('--reason', j.reason)]
  if (isOperatorTurn) argv.push('--operator-turn')
  if (focus !== undefined) argv.push(`--focus=${focus}`)
  return argv
}

/** `attend keepwarm brief`, reading the handoff at `handoff` and measuring
 *  git in `dir`, the directory the session started in.
 *
 *  References:
 *  - ADR-418 §10 (amended 2026-12-10): git is measured in the directory
 *    the session started in. */
export function briefArgv(handoff?: string, dir?: string): string[] {
  return [...BRIEF_ARGV, ...(handoff === undefined ? [] : ['--handoff', handoff]), ...(dir === undefined ? [] : ['--dir', dir])]
}

/** What `judged --json` printed. attend decides whether a compaction may
 *  run, and whether a resume follows it. While a relay wrap is pending the
 *  relay owns the turn end's compaction: attend records a compact as stop,
 *  which arms, or in the operator's turn as continue, and `compactRefused`
 *  says why. A compact that runs with no resume after it says why in
 *  `noResume`: relay off, the relay stopped, `max_relays` reached, the
 *  operator in the turn. `move`: the move attend recorded. `isArmed`:
 *  attend armed the exit. `isActedOn`: a keepwarm tick will act on it,
 *  false while keepwarm is off. `route`: for a doubt, where its handoff
 *  goes (`wrap_to`, else the operator) with its `handoff:` line; null
 *  where attend gave none or it does not parse. `instructions`: attend's
 *  compaction instructions, the focus first, set for a compact and for a
 *  doubt with relay on outside the operator's turn. `resume`: attend's
 *  resume text, with the relay's stop escape, set for a compact a resume
 *  may follow. Undefined where the output is no record. */
export type Recorded = {
  move: Move
  isArmed: boolean
  isActedOn: boolean
  compactRefused: string | null
  noResume: string | null
  route: WrapRoute | null
  instructions: string | null
  resume: string | null
}

const MOVES: readonly Move[] = ['stop', 'compact', 'continue', 'doubt']

export function parseRecorded(stdout: string): Recorded | undefined {
  let v: unknown
  try {
    v = JSON.parse(stdout.trim())
  } catch {
    return undefined
  }
  if (typeof v !== 'object' || v === null) return undefined
  const o = v as Record<string, unknown>
  if (o.recorded !== true || typeof o.armed !== 'boolean' || typeof o.acted_on !== 'boolean') return undefined
  if (typeof o.move !== 'string' || !MOVES.includes(o.move as Move)) return undefined
  const text = (k: string) => {
    const t = o[k]
    return typeof t === 'string' && t.trim() !== '' ? t : null
  }
  return {
    move: o.move as Move,
    isArmed: o.armed,
    isActedOn: o.acted_on,
    compactRefused: text('compact_refused'),
    noResume: text('no_resume'),
    route: parseRoute(o.wrap),
    instructions: text('instructions'),
    resume: text('resume'),
  }
}

/** The plan as attend recorded it. The recorded move wins: where attend
 *  recorded stop or continue for the mod's compact, the mod carries it out
 *  and says why. A compact needs attend's instructions, and a doubt's
 *  compaction its instructions; without them the mod compacts nothing. A
 *  compact then stops, or in the operator's turn continues, and `again`
 *  names the move the mod records the same wrap with, since attend
 *  recorded a compaction; a doubt has armed already.
 *
 *  References:
 *  - ADR-418 §12: the compact row.
 *  - ADR-418 §13 (amended 2026-12-03): the exit is not armed in the
 *    operator's turn. */
export function followRecord(plan: Plan, rec: Recorded | undefined, isOperatorTurn: boolean): { plan: Plan; again?: 'stop' | 'continue' } {
  const stop = (note: string): Plan => ({ ...plan, move: 'stop', notes: [...plan.notes, note], todo: TODO_STOP })
  const goOn = (note: string): Plan => ({ ...plan, move: 'continue', record: 'continue', notes: [...plan.notes, note], todo: TODO_CONTINUE })
  if (plan.move === 'compact') {
    if (rec?.move === 'stop' || rec?.move === 'continue') {
      const note = `attend recorded ${rec.move}, not compact: ${oneLine(rec.compactRefused ?? 'it gave no reason')}.`
      return { plan: rec.move === 'stop' ? { ...stop(note), record: 'stop' } : goOn(note) }
    }
    if (!rec || rec.instructions === null) {
      return isOperatorTurn
        ? { plan: goOn('attend returned no compaction instructions, so nothing compacts, and the handoff stands as a checkpoint.'), again: 'continue' }
        : { plan: { ...stop('attend returned no compaction instructions, so the compact verdict is carried out as stop.'), record: 'stop' }, again: 'stop' }
    }
  }
  if (plan.move === 'doubt' && (!rec || rec.instructions === null)) {
    return { plan: stop('attend returned no compaction instructions, so the doubt stops without compacting, and the handoff goes to the operator over attend.') }
  }
  return { plan }
}

// ── the compaction ───────────────────────────────────────────────────────

/** Whether open or in-progress tasks remain. A list that cannot be read
 *  counts as some, since the judge's compact said work remains. */
export function hasTasks(t: { open: string[]; inProgress: string[] } | undefined): boolean {
  return t === undefined || t.open.length + t.inProgress.length > 0
}

/** Whether any agent, shell or watcher is in flight: work remains, so a
 *  compaction is followed by the resume, not by a stop. */
export function isBusy(f: InFlight): boolean {
  return inFlightText(f) !== undefined
}

// ── the result ───────────────────────────────────────────────────────────

function modeLine(relay: boolean): string {
  return relay
    ? 'Mode: relay on (a resume follows a compaction while the operator is away and tasks remain).'
    : 'Mode: relay off (a compaction waits for the operator, and a doubt does not compact).'
}

/** A call the mod refused before any judge call: nothing judged, nothing
 *  recorded or armed. */
export function refusedResult(r: Refusal, relay: boolean) {
  return {
    result: [`Refused: your call ${r.call}, because ${r.why}. Nothing was judged and nothing is armed.`, modeLine(relay), r.todo].join('\n'),
    isError: true as const,
  }
}

/** Where the doubt's handoff went: sent to `to`, written to the wrap file
 *  after attend refused the send, not sent (`why`), or no route from
 *  attend. */
export type HandoffSent = { kind: 'sent'; to: string } | { kind: 'saved'; to: string; file: string } | { kind: 'unsent'; why: string } | { kind: 'no-route' }

function sentLine(s: HandoffSent): string {
  if (s.kind === 'sent') return `The handoff went to ${s.to} over attend.`
  if (s.kind === 'saved') return `attend refused the send to ${s.to}, so the handoff went to ${s.file}.`
  if (s.kind === 'unsent') return `The handoff was not sent (${s.why}); it stays in the session's handoff file.`
  return "attend gave no route for the handoff, so nothing was sent; it stays in the session's handoff file."
}

const EXIT_ARMED = 'The exit is armed: idle ticks keep the cache warm while something is pending or the handoff holds detail, up to the price of what replaces the session, and otherwise let it lapse and mark the session finished.'
const EXIT_IDLE = 'attend recorded the exit, but it does nothing while keepwarm is off (mods.attend.keepwarm), since no keepwarm tick runs to carry it out.'

/** What follows a compaction: the resume, as relay `n + 1` of `max`; or
 *  none, and why (attend's `noResume`), where the session waits for the
 *  operator, who is in the turn or for whom the mod arms the exit. */
export type AfterCompact = { resume: true; relays?: Relays } | { resume: false; why: string; isOperatorTurn: boolean }

function compactOutcome(a: AfterCompact, hasFocus: boolean): string {
  const what = hasFocus ? 'your focus and the handoff' : 'the handoff'
  const after = a.resume
    ? `${a.relays ? ` as relay ${a.relays.n + 1} of ${a.relays.max}` : ''}, then submits the resume while tasks remain, or arms the exit when none do`
    : a.isOperatorTurn
      ? ', and no resume follows, since the operator is in this turn: the session waits for their next prompt'
      : `, and no resume follows, since ${a.why}: the mod then arms the exit, and the session waits for the operator`
  return `Outcome: compact. Nothing is armed. Once this turn ends, the mod compacts with ${what}${after}. A turn that starts first defers the compaction, and an operator prompt cancels it.`
}

/** The tool's result: the verdict fields, the move and why, what happens
 *  next, where the handoff went, and the next step. Nothing else of the
 *  judge's text. `isArmed` is attend's word on the exit, and `isActedOn`
 *  whether a keepwarm tick will carry it out; `after`, what follows a
 *  compaction; `hasFocus`, the compaction keeps the agent's focus. */
export function boundaryResult(o: { judged: Judged; plan: Plan; relay: boolean; recorded: { exitCode: number; stdout: string; stderr: string }; isArmed: boolean; isActedOn?: boolean; after?: AfterCompact; hasFocus?: boolean; sent?: HandoffSent }) {
  const { judged: j, plan, relay, recorded } = o
  const fields = [
    `Verdict: ${j.verdict}; handoff ${j.handoff}; turns left ${j.turnsLeft}.`,
    `Reason: ${j.reason}`,
    `Next step: ${j.nextStep}`,
  ]
  if (recorded.exitCode !== 0) {
    const why = oneLine(recorded.stderr || recorded.stdout) || `exit ${recorded.exitCode}`
    return {
      result: [...fields, modeLine(relay), `attend did not record the boundary (${why}), so nothing is armed.`, 'Write the handoff with this wrap id on its first line, then call attend_boundary again; or go back to work at DO NEXT.'].join('\n'),
      isError: true as const,
    }
  }
  const exit = o.isActedOn === false ? EXIT_IDLE : o.isArmed ? EXIT_ARMED : 'attend armed no exit.'
  const outcome = plan.refused
    ? `Outcome: nothing is armed, because ${plan.refused.why}.`
    : plan.move === 'stop'
      ? `Outcome: stop. ${exit}`
      : plan.move === 'doubt'
        ? `Outcome: doubt. ${exit} Once this turn ends, the mod compacts with the handoff and submits no resume.`
        : plan.move === 'compact'
          ? compactOutcome(o.after ?? { resume: true }, o.hasFocus === true)
          : 'Outcome: continue. Nothing is armed.'
  const sent = o.sent ? [sentLine(o.sent)] : []
  return { result: [...fields, modeLine(relay), ...plan.notes, outcome, ...sent, plan.todo].join('\n') }
}
