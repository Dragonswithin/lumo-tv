// SPDX-License-Identifier: GPL-2.0-or-later
// Runs a finished `answers.js`, the file in the argument, as pages at different places would, and prints
// the answers to `getDeviceId`: that of a page of the service, tv.example.test, and those of all others
// together. Whatever else a page can see or replace may not have the number at any place but the first.
// The test in `answers.rs` starts this with a made-up number.
'use strict';
const fs = require('fs');
const vm = require('vm');
const assert = require('assert');

const script = fs.readFileSync(process.argv[2], 'utf8');
const number = (/"number":"([^"]*)"/.exec(script) || [])[1];

async function visit(address) {
  const { protocol, hostname } = new URL(address);
  const seen = [];
  const page = {
    location: { protocol, hostname },
    navigator: { onLine: true, language: 'en-US' },
    document: { addEventListener() {}, dispatchEvent() {}, hidden: false },
    localStorage: { getItem: () => null, setItem: (key, value) => seen.push(key, value) },
    addEventListener() {},
    CustomEvent: class {},
    Image: class { set src(value) { seen.push(value); } },
    // A page can put its own in the place of these, and then sees what the script hands to them.
    setTimeout: (call, time, ...values) => { seen.push(...values); setTimeout(call, time, ...values); }
  };
  page.window = page;
  vm.createContext(page);
  vm.runInContext(script, page);
  const { VIZIO } = page;
  const id = await new Promise((done) => VIZIO.getDeviceId(done));
  assert.strictEqual(typeof id, 'string');
  const passed = seen.splice(0);

  // Everything else that the page can ask without an argument, and the text of every function.
  for (const name of Object.keys(VIZIO)) {
    const value = VIZIO[name];
    if (name === 'getDeviceId' || name === 'exitApplication') continue;
    seen.push(String(value));
    if (typeof value !== 'function') continue;
    const answer = value((heard) => seen.push(heard));
    if (answer && answer.then) seen.push(await answer);
  }
  seen.push(String(VIZIO.getDeviceId), await VIZIO.getDeviceInformation(), VIZIO._deviceInfoStore);
  await new Promise((done) => setTimeout(done, 150));
  if (number) assert(!JSON.stringify(seen).includes(number));
  if (number && id === '') assert(!JSON.stringify(passed).includes(number));
  assert.strictEqual((await VIZIO.getDeviceInformation()).serialNumber, '');
  assert.strictEqual(await VIZIO.getMACAddress(), '');
  assert.strictEqual((await VIZIO.getSystemInformation()).TVAD_ID.LMT, 1);
  return id;
}

(async () => {
  console.log('own: ' + await visit('https://tv.example.test/a?b=c'));
  const others = [];
  for (const address of [
    'http://tv.example.test/', 'https://other.example/', 'https://www.tv.example.test/',
    'https://tv.example.test.other.example/', 'https://tv.example.tes/', 'http://localhost:12345/',
    'about:blank', 'data:text/html,a', 'https://other.example/tv.example.test'
  ]) others.push(await visit(address));
  console.log('others: ' + others.join(''));
})().catch((error) => { console.error(error.message.slice(0, 300)); process.exit(1); });
