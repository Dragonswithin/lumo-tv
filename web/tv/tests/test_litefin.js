// SPDX-License-Identifier: GPL-2.0-or-later
// Run with node. Check what litefin.js does with keys while a film plays, and
// that its settings never replace one that a person has chosen. The page, its
// storage and the events are stand-ins, Litefin itself is not needed.
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync(__dirname + '/../litefin.js', 'utf8');

function page(hash, chosen = {}) {
    const listeners = [], saved = new Map(Object.entries(chosen));
    class KeyboardEvent {
        constructor(type, options) {
            const plain = {type, key: '', isTrusted: false, stopped: false, prevented: false};
            Object.assign(this, plain, options);
        }
        preventDefault() { this.prevented = true; }
        stopImmediatePropagation() { this.stopped = true; }
    }
    const window = {
        addEventListener(type, fn, capture) {
            assert.equal(capture, true);
            if (type === 'keydown') listeners.push(fn);
        }
    };
    const body = {
        dispatched: [], selector: 'body',
        matches(selector) { return this.selector === 'text' && selector.includes('input:not('); },
        dispatchEvent(event) {
            this.dispatched.push(event);
            for (const fn of listeners) fn(Object.assign(event, {target: this}));
        }
    };
    vm.runInNewContext(source, {
        window, KeyboardEvent, location: {hash},
        localStorage: {
            getItem: key => saved.has(key) ? saved.get(key) : null,
            setItem: (key, value) => saved.set(key, value)
        },
        document: {addEventListener() {}, querySelector: () => null, activeElement: body}
    });
    const press = (key, keyCode, options = {}) => {
        const pressed = {key, keyCode, isTrusted: true, repeat: false, target: body};
        const event = new KeyboardEvent('keydown', {...pressed, ...options});
        body.dispatched = [];
        for (const fn of listeners) if (!event.stopped) fn(event);
        return {event, copies: body.dispatched};
    };
    return {press, body, saved};
}

// In the player the name is gone, and the number and the repetition stay.
for (const [key, number] of [['ArrowUp', 38], ['ArrowDown', 40]]) {
    for (const repeat of [false, true]) {
        const {event, copies} = page('#/player/1').press(key, number, {repeat});
        assert.ok(event.stopped && event.prevented);
        assert.equal(copies.length, 1);
        const [copy] = copies;
        assert.deepEqual([copy.type, copy.key, copy.keyCode, copy.repeat],
            ['keydown', '', number, repeat]);
        assert.ok(copy.bubbles && copy.cancelable && !copy.stopped);
    }
}
// Nothing else changes: other keys, other pages, text fields and events that a script made.
const left = (hash, key, number, options, selector) => {
    const shown = page(hash);
    if (selector) shown.body.selector = selector;
    const {event, copies} = shown.press(key, number, options);
    assert.ok(!event.stopped && !event.prevented && copies.length === 0, `${hash} ${key}`);
};
left('#/player/1', 'ArrowLeft', 37);
left('#/player/1', 'Enter', 13);
left('#/home', 'ArrowDown', 40);
left('', 'ArrowUp', 38);
left('#/player/1', 'ArrowDown', 40, {isTrusted: false});
left('#/player/1', 'ArrowDown', 40, {}, 'text');
// A setting is only a start. What a person has chosen stays.
const setting = 'player:forceFmp4HlsContainer';
assert.equal(page('').saved.get(setting), 'true');
assert.equal(page('', {[setting]: 'false'}).saved.get(setting), 'false');
console.log('The arrows reach the controls of a film, and chosen settings stay.');
