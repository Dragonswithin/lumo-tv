// SPDX-License-Identifier: GPL-2.0-or-later
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const script = new vm.Script(fs.readFileSync(__dirname + '/keyboard.js', 'utf8'));

class Field {
    type = 'text';
    value = '';
    maxLength = 64;
    isConnected = true;
    events = [];
    getClientRects() { return [1]; }
    dispatchEvent(event) { this.events.push(event.type); }
}

async function check(props, expected, change, answer = 'new') {
    const field = Object.assign(new Field(), props);
    const document = {activeElement:field};
    const sent = [];
    const keyboard = {async postMessage(message) {
        sent.push(message);
        if (change) change(field, document);
        return answer;
    }};
    const world = {HTMLInputElement:Field, HTMLTextAreaElement:Field, Event, document,
        window:{webkit:{messageHandlers:{keyboard}}}};
    script.runInNewContext(world);
    assert.equal(await world.edit(4294967295), Number(Boolean(expected)));
    assert.deepEqual(sent, expected ? ['4294967295,' + expected] : []);
    const applied = expected && !change && typeof answer === 'string' &&
        (field.maxLength < 0 || answer.length <= field.maxLength);
    assert.equal(field.value, applied ? answer : '');
    assert.deepEqual(field.events, applied ? ['input', 'change'] : []);
    if (document.activeElement !== field) assert.equal(document.activeElement.value, '');
}

async function run() {
    for (const [props, kind] of [[{}, 1], [{type:'password'}, 2], [{name:'api_key'}, 2]]) {
        await check(props, kind);
        await check(props, kind, (e, doc) => { doc.activeElement = new Field(); });
        await check(props, kind, e => { e.isConnected = false; });
        await check(props, kind, e => { e.type = 'url'; });
        await check(props, kind, undefined, null);
    }
    await check({maxLength:2}, 1);
    await check({type:'textarea', maxLength:-1}, 1);
    await check({disabled:true}, 0);
    await check({type:'checkbox'}, 0);
}
run().catch(error => { console.error(error); process.exitCode = 1; });
