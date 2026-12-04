// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

// /judge-bench <job.json>: the claude-code arms of judge-bench (#1420).
//
// The job, written by `judge-bench run`, holds rebuilt judge requests and
// the arms to send them through. Each request goes through each arm in
// turn, through this session's own client with `$.model.complete`, one call
// at a time with a gap. Each call is one JSONL line in the job's `out` file,
// written when the job ends; `judge-bench report` parses the replies.
//
// Run headless: claude -p --plugin-dir tools/judge-bench/mod "/judge-bench <job.json>"
import type { ModelCompleteRequest, ModelEffort, Register } from 'claude-code'

type Arm = 'A' | 'B-low' | 'B-med' | 'B-low-nd'

type Job = {
  out: string
  chunk: number
  gap_ms: number
  timeout_ms: number
  thinking_max_tokens: number
  /** What the `nd` arms append to the prompt (judge-bench's `nd_suffix`). */
  nd_suffix: string
  arms: Arm[]
  requests: { id: string; lane: string; n: number; system: string; prompt: string; max_tokens: number }[]
}

/**
 * Each arm's model and effort; `thinking` arms get the job's larger cap, and
 * `nd` arms the job's `nd_suffix` after the prompt.
 */
const ARMS: Record<Arm, { model: string; effort?: ModelEffort; thinking: boolean; nd?: boolean }> = {
  A: { model: 'claude-haiku-4-5', thinking: false },
  'B-low': { model: 'claude-haiku-5-5', effort: 'low', thinking: true },
  'B-med': { model: 'claude-haiku-5-5', thinking: true },
  'B-low-nd': { model: 'claude-haiku-5-5', effort: 'low', thinking: true, nd: true },
}

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    await $.command.register({
      name: 'judge-bench',
      description: 'Run the judge-bench job file through the claude-code arms',
      argumentHint: '<job.json>',
    })
    return next(e)
  })

  on('command.run', { command: 'judge-bench' }, async ($, e, next) => {
    const path = e.args.trim()
    if (path === '') return { text: 'Usage: /judge-bench <job.json>' }
    const job = JSON.parse(await $.fs.read(path)) as Job
    const lines: string[] = []
    const seq: Record<string, number> = {}
    run: for (const r of job.requests) {
      for (const arm of job.arms) {
        if (next.signal.aborted) break run
        const spec = ARMS[arm]
        const ask: ModelCompleteRequest = {
          model: spec.model,
          system: r.system,
          prompt: spec.nd ? r.prompt + job.nd_suffix : r.prompt,
          maxTokens: spec.thinking ? job.thinking_max_tokens : r.max_tokens,
          timeoutMs: job.timeout_ms,
          ...(spec.effort ? { effort: spec.effort } : {}),
        }
        const begun = Date.now()
        const res = await $.model.complete(ask, { signal: next.signal })
        const ms = Date.now() - begun
        const u = res.usage
        const line: Record<string, unknown> = {
          arm, id: r.id, lane: r.lane, n: r.n, chunk: job.chunk, seq: seq[arm] ?? 0, ms,
          input_tokens: u.input_tokens, output_tokens: u.output_tokens,
          cache_read: u.cache_read_input_tokens, cache_write: u.cache_creation_input_tokens,
          max_tokens: ask.maxTokens,
        }
        seq[arm] = (seq[arm] ?? 0) + 1
        if (res.isAnswered) {
          line.answer = res.text
          line.answer_kind = 'text'
        } else {
          line.error = res.reason
          if (res.reason === 'api-error') {
            line.status = res.status
            line.error_type = res.error
          }
        }
        lines.push(JSON.stringify(line))
        $.ui.status(`judge-bench chunk ${job.chunk}: ${lines.length}/${job.requests.length * job.arms.length}`)
        // The gap waits on a child process: a hook's own time budget counts
        // `$.clock.sleep` but not a `$` call in flight, and a run of sleeps
        // used it up after a dozen requests.
        await $.process.run(['sleep', String(job.gap_ms / 1000)])
      }
    }
    $.ui.status(undefined)
    // Only a whole chunk is written where `judge-bench run` looks for it.
    const whole = lines.length === job.requests.length * job.arms.length
    const written = whole ? job.out : `${job.out}.partial`
    await $.fs.write(written, lines.join('\n') + '\n')
    return { text: `judge-bench chunk ${job.chunk}: ${lines.length} calls written to ${written}` }
  }).catch(($, e, next) => {
    $.ui.status(undefined)
    return { text: `judge-bench failed (${next.error.kind}): ${next.error.message ?? 'no message'}` }
  })
}
