// SPDX-License-Identifier: GPL-2.0-or-later
// Two successive documents in a disposable visit. Only the first gets
// a launch account. No test ever needs a real server or sign-in.
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const script = name => fs.readFileSync(path.join(__dirname, name), 'utf8');
const login = new vm.Script('(' + script('login.js') + ')');
const expiry = new vm.Script(script('../tv/immich-login.js'));
const site = 'https://example.invalid';
const device = 'a'.repeat(32);
const user = 'b'.repeat(32);
const token = 'disposable-value';

function storage() {
    const items = new Map();
    return {
        getItem: key => items.get(key) ?? null,
        setItem: (key, value) => items.set(key, String(value)),
        removeItem: key => items.delete(key),
        clear: () => items.clear()
    };
}

function visit(app) {
    const film = app === 'litefin';
    const session = film ? {token, user, device} : {token};
    const localStorage = storage(), sessionStorage = storage();
    const posts = [];
    let initial = true;
    function open({race = false, host = film ? 'app-litefin' : 'bundle'} = {}) {
        const events = {};
        const addEventListener = (event, callback) => { events[event] = callback; };
        const window = {
            addEventListener,
            webkit: {messageHandlers: {lumoLogin: {postMessage(value) {
                if (value === false) {
                    initial = false;
                } else {
                    assert.equal(typeof value, 'string');
                    posts.push(JSON.parse(value));
                }
            }}}}
        };
        const profile = initial || race ? {app, site, session} : {app, site};
        login.runInNewContext({
            location: {protocol: 'lumo-app:', host, pathname: '/index.html'},
            window, top: window, localStorage, sessionStorage, document: {addEventListener},
            setInterval(callback) { events.interval = callback; },
            queueMicrotask(callback) { callback(); }
        })(profile);
        return events;
    }
    function saved() {
        if (!film) return localStorage.getItem('immichlite.token');
        const accounts = JSON.parse(localStorage.getItem('litefin:serverSessions') || '{}');
        return accounts[site]?.[0].accessToken ?? null;
    }
    return {open, localStorage, sessionStorage, posts, saved, session, retired: () => !initial};
}

for (const app of ['litefin', 'immich-lite']) {
    const v = visit(app);
    assert.deepEqual(Object.keys(v.open({host: 'other'})), []);
    assert.equal(v.saved(), null);
    assert.equal(v.retired(), false);
    const first = v.open();
    assert(v.retired());
    assert.equal(v.saved(), token);
    first.pagehide();
    const reload = v.open();
    assert.equal(v.saved(), token);
    assert.deepEqual(v.posts.at(-1), v.session);
    v.localStorage.clear();
    reload['lumo-login-update']();
    assert.equal(v.posts.at(-1), null);
    // Even if a page reloads before the viewer handles the receipt.
    v.open({race: true});
    assert.equal(v.saved(), null);
    // Removing the marker cannot recover the retired launch script.
    v.sessionStorage.clear();
    const after = v.open();
    assert.equal(v.saved(), null);
    assert.equal(v.posts.at(-1), null);

    // A later document must still be able to save a new account.
    const next = 'replacement-value';
    if (app === 'litefin') {
        v.localStorage.setItem('litefin:activeUserId', user);
        v.localStorage.setItem('litefin:deviceId', device);
        v.localStorage.setItem('litefin:serverSessions', JSON.stringify({
            [site]: [{userId:user, accessToken:next, name:'discarded'}]
        }));
    } else {
        v.localStorage.setItem('immichlite.token', next);
    }
    after.interval();
    assert.deepEqual(v.posts.at(-1), {...v.session, token: next});
    v.localStorage.setItem(app === 'litefin' ? 'litefin:serverUrl' : 'immichlite.server',
                          'https://other.invalid');
    after.pagehide();
    assert.equal(v.posts.at(-1), null);
}

{
    const v = visit('immich-lite');
    const first = v.open();
    class Client {
        me(done) { this.reply = done; }
    }
    expiry.runInNewContext({Immich:{Client}, localStorage:v.localStorage});
    const client = Object.assign(new Client(), {token, server:site});
    let calls = 0;
    for (const status of [0, 403, 503]) {
        client.me(() => ++calls);
        client.reply({status});
        first.interval();
        assert.equal(v.saved(), token);
    }
    assert.equal(v.posts.length, 0);
    client.me(() => ++calls);
    v.localStorage.setItem('immichlite.token', 'newer-login');
    client.reply({status:401});
    assert.equal(v.saved(), 'newer-login');
    client.token = 'newer-login';
    client.me(() => ++calls);
    client.reply({status:401});
    first.pagehide();
    assert.equal(v.posts.at(-1), null);
    assert.equal(v.saved(), null);
    assert.equal(calls, 5);
}

console.log('Both Web logins passed reload, sign-out and replacement. Immich retained its login through an outage.');
