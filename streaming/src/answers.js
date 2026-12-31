// SPDX-License-Identifier: GPL-2.0-or-later
// The script that a service's page for this TV loads before it starts, served by `answers.rs` in
// place of the maker's. It is Lumo's own. The names of the calls and the shape of each answer are
// those that the pages use. It says only what is true: what Lumo does not have is a no or empty.
//
// Empty on purpose, because it would tell one TV from all others: the serial number and every other
// number of this device, the addresses and the name of its network, and the number for
// advertisements, with the wish not to be tracked. Four services get the one number that they need,
// and only for `getDeviceId`, see `line/src/streaming/device.rs`.
//
// A page that asks for another name gets `undefined`, and the name alone goes to the TV's log.
(function () {
  'use strict';
  var TV = __TV__;
  // The number of this TV, if this service may have it, and the hosts whose pages may. Any page can load
  // this script, also one in a frame, and no page can change its `location` without leaving. On all
  // others the number ends here, before anything that a page could have replaced.
  var DEVICE = (function (given) {
    if (given && location.protocol === 'https:') {
      for (var i = 0; i < given.hosts.length; i++) {
        if (given.hosts[i] === location.hostname) return given.number;
      }
    }
    return '';
  }(__DEVICE__));
  var STORE = 'lumo-store.';
  // The maker's script first asked the TV a few questions. Some pages begin to listen for its end
  // only once the script itself is there, so ours does not end at once either.
  var PATIENCE = 100;
  var READY = 'VIZIO_LIBRARY_DID_LOAD';

  function nothing() {}
  // Never before the call is over. The maker's script had to ask the TV first, and some pages call
  // before they have all that they need for the answer.
  function answer(value) {
    return function (done) {
      if (typeof done === 'function') setTimeout(done, 0, value);
    };
  }
  function promise(value) {
    return function () { return Promise.resolve(value); };
  }
  function online() { return Promise.resolve(navigator.onLine); }
  // West of Greenwich, `getTimezoneOffset` is more than 0.
  function fromGreenwich() {
    var minutes = -new Date().getTimezoneOffset();
    var two = function (number) { return ('0' + number).slice(-2); };
    var length = Math.abs(minutes);
    return (minutes < 0 ? '-' : '+') + two(Math.floor(length / 60)) + ':' + two(length % 60);
  }
  // A page's own values, kept by the browser for that service alone.
  function read(key) {
    try { return JSON.parse(localStorage.getItem(STORE + key)); } catch (e) { return null; }
  }
  function language(done) {
    var code = navigator.language.slice(0, 2);
    // No browser of the TV has to know the names of languages, and pages go by the code.
    answer({ code: code, name: code === 'en' ? 'English' : code })(done);
  }
  function connection(done) {
    answer(navigator.onLine)(done);
    ['online', 'offline'].forEach(function (change) {
      addEventListener(change, function () { answer(navigator.onLine)(done); });
    });
  }
  function timezone(done) {
    var hours = -new Date().getTimezoneOffset() / 60;
    answer('UTC (' + (hours > 0 ? '+' : '') + hours + ')')(done);
  }

  var system = {
    MODEL_NAME: TV.model,
    // 0 stands for 1280x720, 1 for 1920x1080 and 2 for 3840x2160.
    MODEL_RESOLUTION: 2,
    SERIAL_NUMBER: '',
    TVAD_ID: { IFA: '', IFA_TYPE: '', LMT: 1 },
    VERSION: TV.firmware
  };
  var device = {
    MODEL_NAME: TV.model,
    SYSTEM_INFO: system,
    CAPABILITIES: {},
    firmwareVersion: TV.firmware,
    modelName: TV.model,
    modelResolution: system.MODEL_RESOLUTION,
    serialNumber: ''
  };

  var calls = {
    get isLibraryLoaded() { return loaded; },
    isSmartCastDevice: true,
    init: nothing,

    deviceModel: TV.model,
    deviceInfo: device,
    _deviceInfoStore: device,
    getModelName: promise(TV.model),
    getDeviceInformation: promise(device),
    getSystemInformation: promise(system),
    getDeviceName: answer(TV.model),
    setDeviceNameHandler: answer(TV.model),
    getModelYear: answer(String(TV.year)),
    getFirmwareVersion: answer(TV.firmware),
    getDeviceId: answer(DEVICE),
    dsn: answer(''),
    esn: answer(''),
    getMACAddress: promise(''),
    getIPAddress: promise(''),
    getWifiSSID: promise(''),
    getNetworkInformation: promise({
      result: 'SUCCESS',
      value: [{ CNAME: 'ip_address', VALUE: '' }]
    }),
    connectionType: promise(TV.network),
    setAdvertiserIDListener: answer(system.TVAD_ID),
    connectionStatus: connection,
    setConnectionStatusHandler: connection,
    getConnectionStatus: online,
    isNetworkConfigured: online,

    // The screen has 3840x2160 pixels. What the browser plays through Lumo today has no HDR.
    getDevicePlaybackQualities: answer(['UHD', 'FHD', 'HD', 'SD']),
    getDeviceHDRCapabilities: answer(['SDR']),

    language: language,
    setDeviceLanguageHandler: language,
    getDeviceTimezone: timezone,
    getDeviceTimezoneGMTOffset: function () { return Promise.resolve(fromGreenwich()); },
    // The country of the language, as in en-US. Lumo does not ask where the TV is.
    getDeviceCountry: answer(navigator.language.slice(3)),

    // Lumo has neither captions of its own for apps nor a voice that reads the screen.
    _closedCaptionEnabled: false,
    setClosedCaptionHandler: answer(false),
    getClosedCaptionStyles: answer({}),
    setClosedCaptionStyleChangeHandler: answer({}),
    _ttsEnabled: false,
    setTTSStatusListener: answer(false),
    getClosedCaptionsStatus: promise(false),
    getDeviceManifest: promise({ tts_enabled: false }),
    Chromevox: { play: nothing, cancel: nothing },

    // The maker's account and its shop are not on this TV any more, so nothing is linked and
    // nothing is for sale. Some pages wait for these lists before they show anything.
    Account: {
      getLinkStatus: promise(false),
      isSVODEnabled: function () { return false; },
      registerPartner: promise({}),
      getPlans: promise({ data: [] }),
      getUserSubscriptions: promise({ data: [] }),
      getUserMetadata: promise({ data: {} })
    },

    setStoreProperty: function (key, value, done) {
      try { localStorage.setItem(STORE + key, JSON.stringify(value)); } catch (e) {}
      answer(true)(done);
    },
    getStoreProperty: function (key, done) { answer(read(key))(done); },
    getStorePropertyAsync: function (key) { return Promise.resolve(read(key)); },

    setVisibilityChangeListener: function (heard) {
      document.addEventListener('visibilitychange', function () {
        answer(!document.hidden)(heard);
      });
    },
    // The same, and the state of now at once.
    setVisibilityChangeHandler: function (heard) {
      answer(!document.hidden)(heard);
      calls.setVisibilityChangeListener(heard);
    },
    isBackgroundApp: function () { return document.hidden; },
    isCurrentApp: promise(true),

    // The remote has arrows. Of the maker's own extras, such as AirPlay, there is none.
    getIsDpadEnabled: promise(true),
    isAirPlayEnabled: promise(false),
    isCapabilityTrue: promise(false),
    isFeatureEnabled: function () { return false; },
    getSystemCapability: function (name, done) { answer(false)(done); },
    // Nobody has agreed to the maker's rules for what it may watch.
    getActivityDataPolicyAccepted: promise({ result: 'SUCCESS', value: false }),

    // A page says that it is ready or has failed. Lumo sees that in its first picture.
    setPartnerAppReady: promise(),
    setPartnerAppFailed: promise(),
    // None of these changes while an app is open, or the page is told nothing about it.
    setTimeZoneListener: nothing,
    setCapabilitiesChangeListener: nothing,
    setSystemMenuListener: nothing,
    setAppOverlayListener: nothing,
    setVolumeLevelListener: nothing,
    setVolumeMuteListener: nothing,
    stopAdvertiserIDListener: nothing,
    // Names from earlier years. The maker's last script had only an empty promise for them too.
    getIsSmartCastDevice: promise(),
    getSmartCastVersion: promise(),
    getAuthToken: promise(),
    getAppAuthToken: promise(),
    registerEvents: promise(),
    cid: promise(),

    // Lumo opens an app at its first page and never sends it to another one later.
    setContentChangeHandler: nothing,
    // A held key comes as many presses.
    enableHoldingGestures: nothing,
    exitApplication: function () { window.close(); }
  };

  var loaded = false;
  var told = {};
  window.VIZIO = new Proxy(calls, {
    get: function (target, name) {
      // `then` is what every browser asks of a value that a promise returns.
      if (typeof name === 'string' && !(name in target) && name !== 'then' && !told[name]) {
        told[name] = true;
        new Image().src = 'http://127.0.0.1:12345/missing/' + encodeURIComponent(name);
      }
      return target[name];
    }
  });
  // Pages look whether the volume is in here. Lumo tells them nothing about it.
  window.VIZIO_MODULES = {};
  // Others load much of their own first and listen a second later. The maker's script took longer than
  // that, so they would wait forever here. Whoever comes too late hears it alone: a second event
  // would start those again that heard the first one.
  var listen = document.addEventListener;
  document.addEventListener = function (name, heard) {
    listen.apply(document, arguments);
    if (loaded && name === READY && heard) {
      setTimeout(function () {
        var event = new CustomEvent(READY);
        if (typeof heard === 'function') heard.call(document, event);
        else heard.handleEvent(event);
      }, 0);
    }
  };
  setTimeout(function () {
    loaded = true;
    document.dispatchEvent(new CustomEvent(READY));
  }, PATIENCE);
}());
