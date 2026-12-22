// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
// Run: node tools/indicator_test.mjs   (Node 22.18 or later, which reads TypeScript as it is)
import assert from 'node:assert/strict'
import { fitJob, ownJob, watchedAfter } from '../mod/spine-indicator/hooks/logic.ts'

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

// R1-10: a denied build is not "watching".
const watched = 'python check.py run -- pytest'
assert.equal(watchedAfter(watched, true, null), null)
assert.equal(watchedAfter(watched, false, null), true)
assert.equal(watchedAfter('pytest -q', false, true), false)
assert.equal(watchedAfter('ls', false, true), true)
assert.equal(watchedAfter('npm test', false, true), false)
assert.equal(watchedAfter('dotnet test', false, true), false)
console.log('indicator: ok')
