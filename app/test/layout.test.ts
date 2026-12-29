import test from 'node:test'
import assert from 'node:assert/strict'
import { nearest, plan } from '../src/drag.ts'
import { curve, stretch } from '../src/genie.ts'
import { fit, pull, roomForOne } from '../src/layout.ts'

const want = { gap: 9, chats: 1, left: 270, right: 330, shut: false }

test('a wide window shows what the person chose', () => {
  assert.deepEqual(fit({ ...want, total: 1500 }), { left: 270, right: 330, shut: false })
  assert.deepEqual(fit({ ...want, total: 1500, shut: true }), { left: 270, right: 46, shut: true })
})

test('a narrower window first takes from the sides, then folds the right one, and the chat keeps its space', () => {
  let folded = false
  for (let total = 1500; total >= 580; total -= 7) {
    const f = fit({ ...want, total })
    assert.ok(f.left >= 190 && f.left <= 460)
    assert.ok(total - 18 - f.left - f.right >= 320, `${total}: ${JSON.stringify(f)}`)
    if (folded) assert.ok(f.shut)
    folded ||= f.shut
  }
  assert.ok(folded)
})

test('another chat needs room', () => {
  assert.ok(roomForOne(1240, 9, 2))
  assert.ok(!roomForOne(900, 9, 2))
  assert.ok(roomForOne(900, 9, 1))
})

test('a line between two chats changes only those two, and leaves both usable', () => {
  assert.deepEqual(pull([1, 1, 1], 0, 0.75, 1000), [1.5, 0.5, 1])
  assert.deepEqual(pull([1, 1, 1], 1, 0, 1000), [1, 0.46, 1.54])
  assert.deepEqual(pull([1, 1], 0, 1, 300).map(w => Math.round(w * 100)), [110, 90])
})

test('dragging plans every place', () => {
  const plans = plan(0, [0, 110, 320], [100, 200, 300])
  assert.deepEqual(plans[0]!.pane, [0, 110, 320])
  assert.deepEqual(plans[1]!.pane, [210, 0, 320])
  assert.deepEqual(plans[2]!.pane, [520, 0, 210])
  assert.deepEqual(plans[1]!.divider, [100, 0])
  assert.deepEqual([0, 100, 120, 400, 900].map(x => nearest(plans, 0, x)), [0, 0, 1, 2, 2])
})

test('the genie begins as the chat and ends inside the row', () => {
  const box = { left: 300, top: 50, right: 900, bottom: 750 }
  const row = { left: 10, top: 200, right: 270, bottom: 232 }
  const cuts = [0, 200, 400, 600]
  assert.deepEqual(curve(cuts, box, row, 0).map(e => [e.x, e.top, e.bottom]), [[300, 50, 750], [500, 50, 750], [700, 50, 750], [900, 50, 750]])
  for (const e of curve(cuts, box, row, 1)) assert.ok(e.x <= row.right && e.x >= row.left && e.top >= row.top && e.bottom <= row.bottom)
  for (let t = 0; t <= 1; t += 0.1) curve(cuts, box, row, t).forEach((e, i, all) => assert.ok(!i || e.x >= all[i - 1]!.x))
  assert.equal(stretch(100, 50, { x: 0, top: 0, bottom: 50 }, { x: 100, top: 0, bottom: 50 }), 'matrix3d(1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1)')
})
