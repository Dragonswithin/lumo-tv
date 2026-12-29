// SPDX-License-Identifier: GPL-2.0-or-later
// No browser, media device, production app or network is used.
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

function fixture() {
    const calls = [], failures = [], pending = [];
    const intervals = new Set(), timeouts = new Set();
    const player = new EventTarget(), source = new EventTarget();
    source.readyState = 'open';
    player.currentTime = 0;
    player.duration = 12;
    player.pause = () => calls.push('pause');
    player.play = () => {
        calls.push('play');
        return new Promise((resolve, reject) => pending.push(reject));
    };
    const set = (...ranges) => {
        player.buffered = {
            length: ranges.length,
            start: i => ranges[i][0],
            end: i => ranges[i][1],
        };
    };
    const context = vm.createContext({
        setInterval(fn, n) { assert.equal(n, 100); intervals.add(fn); return fn; },
        clearInterval(fn) { intervals.delete(fn); },
        setTimeout(fn, n) { assert.equal(n, 8000); timeouts.add(fn); return fn; },
        clearTimeout(fn) { timeouts.delete(fn); },
    });
    vm.runInContext(fs.readFileSync(path.join(__dirname, 'buffer.js'), 'utf8'), context);
    const guard = context.monitorBuffer(player, source, n => calls.push(n), n => failures.push(n));
    return {
        calls, player, source, intervals, timeouts, pending, set, guard, failures,
        tick() { for (const fn of [...intervals]) fn(); },
        done() { assert.equal(intervals.size + timeouts.size, 0); },
    };
}

async function run() {
    const f = fixture();
    f.set([0, 3]);
    f.guard.inspect();
    assert.deepEqual(f.calls, []);
    f.guard.toggle();
    f.player.currentTime = 2;
    f.tick();
    assert.deepEqual(f.calls, ['play']);
    f.player.currentTime = 2.1;
    f.set([0, 3], [4, 12]);
    f.tick();
    f.tick();
    assert.deepEqual(f.calls, ['play', 27, 'pause']);
    f.set([0, 3.75]);
    f.guard.inspect();
    assert.equal(f.timeouts.size, 1);
    f.set([0, 4]);
    f.guard.inspect();
    f.tick();
    assert.deepEqual(f.calls, ['play', 27, 'pause', 28, 'play']);
    assert.equal(f.timeouts.size, 0);
    f.pending[0](Error());
    await Promise.resolve();
    assert.deepEqual(f.failures, []);
    f.player.currentTime = 3.5;
    f.tick();
    f.guard.toggle();
    assert.equal(f.calls.at(-1), 29);
    f.set([0, 12]);
    f.guard.inspect();
    assert.equal(f.calls.at(-1), 29);
    f.done();
    f.guard.toggle();
    assert.equal(f.calls.at(-1), 'play');
    f.source.readyState = 'ended';
    f.player.currentTime = 11.83;
    f.tick();
    assert.equal(f.calls.at(-1), 'play');
    f.player.dispatchEvent(new Event('ended'));
    f.done();

    const again = fixture();
    again.set([0, 0.5]);
    again.guard.toggle();
    const [stale] = again.timeouts;
    again.set([0, 2]);
    again.tick();
    again.player.currentTime = 1.5;
    again.tick();
    assert.equal(again.timeouts.size, 1);
    stale(); // Delivery already queued when the first hold ended.
    assert.deepEqual(again.failures, []);
    again.set([0, 4]);
    again.tick();
    assert.deepEqual(again.calls, [27, 'pause', 28, 'play', 27, 'pause', 28, 'play']);
    again.guard.close();
    again.done();

    const late = fixture();
    late.set();
    late.guard.toggle();
    assert.deepEqual(late.calls, [27, 'pause']);
    [...late.timeouts][0]();
    late.set([0, 4]);
    late.guard.inspect();
    late.guard.toggle();
    assert.deepEqual(late.calls, [27, 'pause']);
    assert.deepEqual(late.failures, [39]);
    late.done();

    const tail = fixture();
    tail.set([0, 11.7]);
    tail.player.currentTime = 11.5;
    tail.guard.toggle();
    tail.source.readyState = 'ended';
    tail.source.dispatchEvent(new Event('sourceended'));
    assert.equal(tail.calls.at(-1), 'pause');
    tail.set([0, 12]);
    tail.tick();
    assert.equal(tail.calls.at(-1), 'play');
    tail.guard.close();
    tail.done();

    const rejected = fixture();
    rejected.set([0, 4]);
    rejected.guard.toggle();
    rejected.pending[0](Error());
    await Promise.resolve();
    assert.deepEqual(rejected.failures, [31]);
    rejected.done();

    for (const event of ['error', 'sourceclose', 'ended']) {
        const a = fixture();
        a.set([0, 0.5]);
        a.guard.toggle();
        (event === 'sourceclose' ? a.source : a.player).dispatchEvent(new Event(event));
        a.set([0, 10]);
        a.tick();
        a.guard.inspect();
        assert.deepEqual(a.calls, [27, 'pause']);
        a.done();
    }
    console.log('Checked empty, split, short, refilled and final ranges, user pause, timeout and teardown.');
}
run().catch(error => { console.error(error); process.exitCode = 1; });
