// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
// Run: node tools/indicator_test.mjs   (Node 22.18 or later, which reads TypeScript as it is)
import assert from 'node:assert/strict'
import { afterUpdate, fitJob, ownJob, watchedAfter } from '../mod/spine-indicator/hooks/logic.ts'

// R1-08: the job shown is this session's, not the newest of all.
const jobs = [{ session: 'B', done: 1, total: 8, percent: 12 }, { session: 'A', done: 2, total: 3, percent: 66 }]
assert.equal(ownJob(jobs, 'A').total, 3)
assert.equal(ownJob(jobs.slice().reverse(), 'A').total, 3)
assert.equal(ownJob(jobs, 'C'), null)

// R1-09: forty long names in a wide script still fit the monitor's request limit.
const steps = Array.from({ length: 40 }, (_, i) => [String(i).padStart(2, '0') + '界'.repeat(58), 'p'])
const wide = fitJob('A', 'ExampleA', steps)
assert.ok(wide.length <= 8000, String(wide.length))
assert.equal(JSON.parse(decodeURIComponent(wide)).steps.length, 40, 'the step count is kept')
assert.ok(fitJob('A', 'x', [['a', 'c']]).length < 200)

// A picture letter on the limit is kept whole or left out, never cut in half.
const picture = JSON.parse(decodeURIComponent(fitJob('A', 'x'.repeat(59) + '😀😀', [['y'.repeat(59) + '😀😀', 'p']])))
assert.equal(picture.t, 'x'.repeat(59) + '😀')
assert.equal(picture.steps[0][0], 'y'.repeat(59) + '😀')

// A resumed session does not know its list yet: an update of a task in it must not send an empty one.
assert.equal(afterUpdate([], { taskId: '3', status: 'completed' }), null)
assert.deepEqual(afterUpdate([['3', 'a', 'p'], ['4', 'b', 'p']], { taskId: 3, status: 'completed' }), [['3', 'a', 'c'], ['4', 'b', 'p']])
assert.deepEqual(afterUpdate([['3', 'a', 'p']], { taskId: '3', status: 'deleted' }), [])

// R1-10: a denied build is not "watching".
const watched = 'python check.py run -- pytest'
assert.equal(watchedAfter(watched, true, null), null)
assert.equal(watchedAfter(watched, false, null), true)
assert.equal(watchedAfter('pytest -q', false, true), false)
assert.equal(watchedAfter('ls', false, true), true)
assert.equal(watchedAfter('npm test', false, true), false)
assert.equal(watchedAfter('dotnet test', false, true), false)


// Claude Code refuses to load a hooks file that hands `$` to a function declared inside another one (2.1.358 said
// so three times and the status line never appeared).  `$` may go only to a function declared at the top of the
// file or imported.
import { readFileSync } from 'node:fs'
const source = readFileSync(new URL('../mod/spine-indicator/hooks/register.tsx', import.meta.url), 'utf8')
const allowed = new Set()
for (const found of source.matchAll(/^import \{([^}]*)\} from /gm)) for (const name of found[1].split(',')) allowed.add(name.trim())
for (const found of source.matchAll(/^(?:export )?(?:async )?function (\w+)/gm)) allowed.add(found[1])
const handed = [...source.matchAll(/([\w.]+)\(\$\s*[,)]/g)].map(found => found[1]).filter(name => name !== 'async')
assert.ok(handed.includes('send'), 'the check still finds the calls it is for')
for (const name of handed) assert.ok(allowed.has(name), `$ is handed to ${name}, which is not declared at the top of register.tsx`)
console.log('indicator loads: ok')
