// SPDX-License-Identifier: GPL-2.0-or-later
// Only a boolean may leave this isolated observer. A stable screen
// gets one chance to use Back, even as thumbnails continue to arrive.
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const observer = new vm.Script(fs.readFileSync(__dirname + '/navigation.js', 'utf8'));

function watch(host) {
    const location = {host, hash:''};
    const messages = [], events = {};
    const nodes = new Map();
    function node(id, flags = []) {
        const n = {
            classList: new Set(flags), hasChildNodes: () => Boolean(n.title),
            get textContent() { throw Error('No labels leave the app'); }
        };
        n.classList.contains = flag => n.classList.has(flag);
        nodes.set(id, n);
        return n;
    }
    const rail = node('rail');
    const browse = node('browse');
    const viewer = node('viewer', ['hidden']);
    const title = node('title');
    const crumb = node('crumb');
    const search = node('search', ['hidden']);
    const world = {
        location, document:{
            getElementById: id => nodes.get(id),
            querySelector: name => nodes.get(name) ?? null,
            querySelectorAll(selectors) {
                const match = selectors.split(', ');
                return [...nodes].filter(([key, element]) => match.includes(key) ||
                    match.some(s => s.startsWith('.') && s.slice(1).split('.').every(part => element.classList.has(part))))
                    .map(([, element]) => element);
            }
        },
        addEventListener(name, fn) { events[name] = fn; },
        MutationObserver: class {
            constructor(report) { events.change = report; }
            observe() {}
        },
        window:{webkit:{messageHandlers:{lumoBack:{postMessage(value) {
            assert.equal(typeof value, 'boolean');
            messages.push(value);
        }}}}}
    };
    observer.runInNewContext(world);
    function expect(...expected) {
        events.change();
        events.change();
        assert.deepEqual(messages.splice(0), expected);
    }
    expect(false);
    const controls = on => {
        const selector = '.player-page.osd-active';
        if (on) node(selector);
        else nodes.delete(selector);
    };
    return {location, controls, rail, browse, viewer, title, crumb, search, events, expect, node, nodes};
}

{
    const {rail, browse, viewer, title, crumb, search, expect} = watch('bundle');
    rail.classList.add('open');
    expect();
    title.title = true;
    rail.classList.delete('open');
    expect(true);
    crumb.firstElementChild = {};
    expect(true);
    viewer.classList.delete('hidden');
    expect(true);
    // Next photo and thumbnail arrival stay in this viewer.
    expect();
    viewer.classList.add('hidden');
    expect(true);
    crumb.firstElementChild = null;
    expect(true);
    rail.classList.add('open');
    expect(false);
    title.title = false;
    rail.classList.delete('open');
    expect();
    search.classList.delete('hidden');
    expect(true);
    browse.classList.add('hidden');
    expect(false);
}

{
    const {location, controls, events, expect} = watch('app-litefin');
    for (const hash of ['#/library/current', '#/details/item', '#/player/current', '#/details/item']) {
        location.hash = hash;
        events.hashchange();
        expect(true);
        if (hash.startsWith('#/player/')) {
            controls(true);
            expect(true);
            // Advancing the clock or changing focus grants nothing.
            expect();
            controls(false);
            expect(true);
            expect();
        }
    }
    location.hash = '#/home';
    events.popstate();
    expect(false);
}

{
    const {location, controls, expect, node, nodes} = watch('app-litefin');
    location.hash = '#/details/item';
    const tracks = node('details-track-menu', ['modal-overlay']);
    expect(true);
    tracks.classList.add('visible');
    expect(true);
    expect();
    tracks.classList.delete('visible');
    expect(true);
    const more = node('details-more-menu', ['modal-overlay', 'visible']);
    expect(true);
    const description = node('details-description-modal', ['modal-overlay', 'visible']);
    expect(true);
    more.classList.add('focused');
    expect();
    description.classList.delete('visible');
    expect(true);
    more.classList.delete('visible');
    expect(true);
    const queue = node('trailerQueueModalOverlay', ['queue-modal-overlay', 'visible']);
    expect(true);
    queue.classList.delete('visible');
    expect(true);
    location.hash = '#/player/current';
    controls(true);
    expect(true);
    for (const name of ['chapters', 'queue', 'description']) {
        const dialog = node(name, [name + '-modal-overlay']);
        expect();
        dialog.classList.add('visible');
        expect(true);
        controls(false);
        dialog.classList.add('focused');
        expect();
        controls(true);
        expect();
        dialog.classList.delete('visible');
        expect(true);
        expect();
    }
    const selector = '.track-menu-overlay.visible';
    const menu = node(selector);
    let settings = false;
    let mode = {};
    menu.querySelector = name => name === '.track-mode-switch' ? mode :
        settings && name === '[data-id="playbackSpeed"]';
    expect(true);
    // The same overlay and options remain on both subtitle lists.
    // Only the mode button is new when switching lists and going back.
    mode = {};
    expect(true);
    expect();
    mode = {};
    expect(true);
    // Moving focus in a picker or the controls hiding behind it must
    // not rearm Back. Only closing it exposes the underlying level.
    controls(false);
    expect();
    controls(true);
    expect();
    nodes.delete(selector);
    expect(true);
    nodes.set(selector, menu);
    mode = null;
    settings = true;
    expect(true);
    settings = false;
    expect(true);
    settings = true;
    expect(true);
    nodes.delete(selector);
    const info = '.player-page .modal-overlay.visible';
    node(info);
    expect(true);
    nodes.delete(info);
    expect(true);
    expect();
}

console.log('Back follows movie dialogs, tracks, controls, details, photos and sections. A stalled screen gets no new grant.');
