// SPDX-License-Identifier: GPL-2.0-or-later
// The script that a service's page for this TV loads before it starts, served by `answers.rs` in
// place of the maker's. It is Lumo's own, written from the names of the calls that pages use. It has
// the few that a streaming app needs, and each says only what is true: what Lumo does not know or
// does not have stays away. A page that asks for another name gets `undefined`, and the name alone
// goes to the TV's log.
(function () {
  'use strict';
  var TV = __TV__;
  var STORE = 'lumo-store.';

  function answer(value) {
    return function (done) {
      if (typeof done === 'function') done(value);
    };
  }
  // A page's own values, kept by the browser for that service alone.
  function read(key) {
    try { return JSON.parse(localStorage.getItem(STORE + key)); } catch (e) { return null; }
  }

  var calls = {
    get isLibraryLoaded() { return loaded; },
    init: function () {},
    deviceModel: TV.model,
    getModelYear: answer(TV.year),
    getFirmwareVersion: answer(TV.firmware),
    // The serial number is empty: no service has needed it yet.
    getDeviceId: answer(''),
    // What the browser plays through Lumo today.
    getDeviceHDRCapabilities: answer(['SDR']),
    language: function (done) { answer(navigator.language.slice(0, 2))(done); },
    // Lumo has neither captions of its own for apps nor a voice that reads the screen.
    setClosedCaptionHandler: answer(false),
    setTTSStatusListener: answer(false),
    setStoreProperty: function (key, value, done) {
      try { localStorage.setItem(STORE + key, JSON.stringify(value)); } catch (e) {}
      answer(true)(done);
    },
    getStoreProperty: function (key, done) { answer(read(key))(done); },
    setVisibilityChangeListener: function (heard) {
      document.addEventListener('visibilitychange', function () {
        answer(!document.hidden)(heard);
      });
    },
    exitApplication: function () { window.close(); }
  };

  var loaded = false;
  var told = {};
  window.VIZIO = new Proxy(calls, {
    get: function (target, name) {
      if (typeof name === 'string' && !(name in target) && !told[name]) {
        told[name] = true;
        new Image().src = 'http://127.0.0.1:12345/missing/' + encodeURIComponent(name);
      }
      return target[name];
    }
  });
  setTimeout(function () {
    loaded = true;
    document.dispatchEvent(new CustomEvent('VIZIO_LIBRARY_DID_LOAD'));
  }, 0);
}());
