// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
// The indicator's decisions, apart from the host that runs it, so they can be tried on their own (tools/indicator_test.mjs).

export type Job = { session?: string; done: number; total: number; percent: number; current?: string | null; left?: number | null }

/** This session's own job.  Another session's job is never shown here, whatever order the monitor lists them in. */
export const ownJob = (jobs: Job[] | undefined, session: string): Job | null => (jobs ?? []).find(j => j.session === session) ?? null

/** The to-do list as a request the monitor will accept: its whole request line is capped, and a multi-byte name costs up to nine bytes a letter. */
export const fitJob = (session: string, title: string, steps: [string, string][], budget = 8000): string => {
  const build = (width: number) =>
    encodeURIComponent(JSON.stringify({ s: session, t: title.slice(0, 60), steps: steps.slice(-40).map(([name, state]) => [name.slice(0, width), state]) }))
  for (const width of [60, 30, 15, 8, 0]) {
    const body = build(width)
    if (body.length <= budget) return body
  }
  return build(0)
}

/** The commands the indicator treats as a build or test. */
export const BUILD_COMMAND =
  /\b(cargo (build|test|clippy)|(npm|pnpm|yarn) (test|run)|pytest|dotnet (build|test)|go (build|test)|gradle|msbuild|cmake --build|make\b|build\w*\.(ps1|sh|bat|cmd))/i

/** A command that was asked for counts as watched only once the host let it run. */
export const watchedAfter = (command: string, denied: boolean, before: boolean | null): boolean | null => {
  if (denied || !BUILD_COMMAND.test(command)) return before
  return /check\.py["']?\s+(run|affected)\b/.test(command)
}
