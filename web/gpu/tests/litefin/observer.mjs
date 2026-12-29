// SPDX-License-Identifier: GPL-2.0-or-later
// Exercise the guest's isolated observer with no browser or page scripts.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';

const script = new vm.Script(readFileSync(new URL('../gst/player.js', import.meta.url), 'utf8'));
// A foreign page must return before even looking for a message channel.
for (const host of ['', 'app-other', 'app-litefin.invalid', 'app-litefin:8000'])
    script.runInNewContext({location: {host}}, {timeout: 1000});

const sent = [];
const expect = (...codes) => assert.deepEqual(sent.splice(0), codes);
const listeners = new Map();
let report, osd;
const document = {
    addEventListener(type, callback, capture) {
        if (type !== 'fullscreenchange') assert.equal(capture, true);
        assert(!listeners.has(type));
        listeners.set(type, callback);
    },
    querySelector(selector) {
        assert.equal(selector, '.player-page.osd-active');
        return osd ? {} : null;
    }
};
class MutationObserver {
    constructor(callback) { report = callback; }
    observe(target, options) {
        assert.equal(target, document);
        assert(options.childList && options.subtree && options.attributes);
        assert.deepEqual([...options.attributeFilter], ['class']);
    }
}
class HTMLVideoElement {}
const video = new HTMLVideoElement();
const dispatch = (type, target = video, isTrusted = true) =>
    listeners.get(type)?.({type, target, isTrusted});
const key = (key, isTrusted = true, repeat = false) =>
    listeners.get('keydown')({key, isTrusted, repeat});
const webkit = {messageHandlers: {testEvent: {postMessage: n => sent.push(n)}}};
script.runInNewContext({location: {host: 'app-litefin'}, document, MutationObserver,
    HTMLVideoElement, window: {webkit}}, {timeout: 1000});

// At document start there is no root. Details and unrelated mutations emit nothing.
const idle = {classList: {contains: () => false}};
const active = {classList: {contains: name => name === 'player-active'}};
document.documentElement = document.body = idle;
report();
dispatch('fullscreenchange', document);
dispatch('play', video, false);
key('ArrowLeft');
dispatch('error', {error: {code: 1}});
expect();

document.documentElement = active;
report();
document.body = active;
osd = true;
report();
report();
expect(30, 31);
key('ArrowLeft', false);
key('ArrowLeft', true, true);
key('ArrowRight');
key('private');
expect();
key('ArrowLeft');
expect(45);
document.fullscreenElement = video;
dispatch('fullscreenchange', document);
document.fullscreenElement = null;
dispatch('fullscreenchange', document, false);
expect();
dispatch('fullscreenchange', document);
// Dismissing controls leaves playback active, even if one class disappears.
osd = false;
report();
document.documentElement = idle;
report();
expect(33, 30);
document.body = idle;
report();
report();
expect(32);
key('ArrowLeft');
expect();

document.body = active;
osd = true;
report();
for (const type of ['loadedmetadata', 'loadeddata', 'canplay', 'play', 'playing',
                    'pause', 'seeking', 'seeked', 'waiting', 'timeupdate', 'ended'])
    dispatch(type);
expect(31, 1, 2, 3, 4, 5, 6, 7, 8, 10, 9);
video.ended = true;
dispatch('pause');
dispatch('ended');
dispatch('abort');
expect(9, 13);
for (const code of [1, 2, 3, 4, 0, -1, 5, 2.5, 'private', undefined]) {
    video.error = code === undefined ? null : {code, message: 'private'};
    dispatch('error');
    expect(12, [1, 2, 3, 4].includes(code) ? 20 + code : 20);
}
document.body = idle;
report();
expect(32);
console.log('Verified Litefin player reentry, controls, fullscreen and numeric media events.');
