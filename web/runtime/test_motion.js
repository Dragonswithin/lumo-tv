// SPDX-License-Identifier: GPL-2.0-or-later
// Exercise the isolated observer with only the DOM fields it may read.
// No display, browser, media, account or network is needed.
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync(__dirname + '/motion.js', 'utf8');

function observer(host) {
    const events = {}, messages = [], reports = [], timers = [];
    const image = {id: 'viewer-img'};
    const location = {host, hash: ''};
    const port = {
        clientTop: 0, clientLeft: 0, clientWidth: 800, clientHeight: 360,
        scrollWidth: 3600, scrollHeight: 1500, scrollTop: 200, scrollLeft: 280,
        isConnected: true, left: 80, top: 52,
        getBoundingClientRect() { return this; },
        matches: s => s.includes(host === 'bundle' ? '#grid' : '.row-items')
    };
    const card = {parentElement: port};
    const state = {viewer: false, pattern: false, clock: 0};
    function querySelector(s) {
        if (s.startsWith('#viewer:'))
            return s.includes('#viewer-img') ? state.viewer && !state.loading && image : state.viewer;
        if (s.startsWith('aside:')) return state.pattern;
        if (s === '.details-page') return state.details;
        if (s.startsWith('#grid ') || s.startsWith('.media-card')) return card;
        throw Error('unexpected DOM query');
    }
    const world = {
        location, innerWidth: 1920, innerHeight: 1080,
        document: {querySelector},
        performance: {now: () => state.clock},
        window: {webkit: {messageHandlers: {lumoMotion: {postMessage(s) {
            const [id, ...fields] = s.split(',');
            reports.push(Number(id));
            messages.push(fields.join(','));
        }}}}},
        setTimeout(fn, delay) { assert.equal(delay, 400); timers.push(fn); },
        addEventListener: (name, handler) => { events[name] = handler; },
        requestAnimationFrame: handler => { events.frame = handler; },
        MutationObserver: class {
            constructor(callback) { events.mutation = callback; }
            observe() {}
        }
    };
    vm.runInNewContext(source, world);
    let serial = 0;
    const key = (key, extra) => {
        assert.equal(world.lumoArm(++serial), true);
        events.keydown({key, isTrusted: true, ...extra});
    };
    return {events, reports, messages, timers, image, location, port, state, key};
}

assert.deepEqual(observer('unrelated').events, {});
{
    const {events, key, messages, port, state} = observer('app-litefin');
    for (const extra of [{isTrusted: false}, {target: {closest: () => true}}]) {
        key('ArrowRight', extra);
        port.scrollLeft += 20;
        events.scroll();
    }
    key('ArrowRight');
    state.clock += 400;
    port.scrollLeft += 20;
    events.frame();
    assert.deepEqual(messages, []);

    key('ArrowLeft');
    port.scrollLeft -= 260;
    events.scroll();
    events.frame();
    assert.deepEqual(messages, ['80,52,800,360,-260,0']);
}
{
    const {events, key, messages, port} = observer('bundle');
    port.top = -20;
    key('ArrowDown');
    port.scrollTop += 120;
    events.frame();
    events.scroll();
    assert.deepEqual(messages, ['80,0,800,340,0,120']);
}
for (const change of [{scrollTop: 260}, {left: 81}, {isConnected: false}, {scrollLeft: 2000}]) {
    const {events, key, messages, port} = observer('app-litefin');
    key('ArrowRight');
    Object.assign(port, {scrollLeft: 400}, change);
    events.scroll();
    // A later correction to the geometry cannot revive a refused hint.
    Object.assign(port, {scrollLeft: 400, scrollTop: 200, left: 80});
    events.frame();
    assert.deepEqual(messages, []);
}
const fade = '0,0,1920,1080,0,0';
{
    const {events, key, messages, location, state} = observer('app-litefin');
    key('Enter');
    state.clock += 950;
    location.hash = '#/details?id=fixture';
    state.details = true;
    events.mutation();
    events.mutation();
    assert.deepEqual(messages, [fade]);
}
{
    const {events, image, key, messages, reports, state} = observer('bundle');
    const photo = () => events.mutation([{target: image}]);
    key('Enter');
    state.clock += 1800;
    state.viewer = true;
    photo();
    photo();
    assert.deepEqual(messages, [fade]);
    key('ArrowRight');
    events.mutation([{target: {id: 'thumbnail'}}]);
    state.loading = true;
    photo();
    state.loading = false;
    assert.deepEqual(messages, [fade]);
    photo();
    assert.deepEqual(messages, [fade, fade]);
    assert.deepEqual(reports, [1, 2]);
    key('ArrowLeft');
    state.clock += 5000;
    photo();
    key('ArrowUp');
    photo();
    key('ArrowRight');
    key('Escape');
    photo();
    assert.deepEqual(messages, [fade, fade]);
}
{
    const {key, messages, state} = observer('app-screen');
    key('ArrowRight');
    assert.deepEqual(messages, []);
    key('Enter');
    state.pattern = true;
    key('ArrowLeft');
    assert.deepEqual(messages, [fade, fade]);
}
{
    const {events, reports, timers, key, port} = observer('app-litefin');
    // An unarmed event cannot acquire the most recent navigation ID.
    events.keydown({key: 'ArrowRight', isTrusted: true});
    port.scrollLeft += 40;
    events.scroll();
    key('ArrowRight');
    timers.shift()();
    port.scrollLeft += 40;
    events.scroll();
    key('ArrowRight');
    key('ArrowRight');
    timers.shift()();
    port.scrollLeft += 40;
    events.scroll();
    events.keydown({key: 'ArrowRight', isTrusted: true});
    port.scrollLeft += 40;
    events.scroll();
    assert.deepEqual(reports, [3]);
}
