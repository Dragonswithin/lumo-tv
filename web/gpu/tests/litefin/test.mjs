// SPDX-License-Identifier: GPL-2.0-or-later
// Run via test.py only, after verifying all publisher assets. Exercise
// the actual profile and URL modules. No browser, playback or network.
import assert from 'node:assert/strict';
import {resolveObjectURL} from 'node:buffer';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import './observer.mjs';

const direct = process.argv.includes('--direct');
const cold = process.argv.includes('--cold');
const twoTitles = process.argv.includes('--two-titles');
const loopback = process.argv.includes('--loopback');
const infoMode = process.argv.includes('--playback-info');
const fixture = file => readFileSync(new URL('../../../media/loopback/' + file, import.meta.url), 'utf8');
const requested = [];
const clip = loopback ? null : readFileSync('clip.mp4');
const location = {href: 'lumo-app://app-litefin/index.html'};
const values = new Map();
const storage = {
    getItem: key => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, String(value))
};
const calls = [];
const waits = [];
const hooks = new Map();
let asset = clip;
const context = vm.createContext({
    location, localStorage: storage, URL, Response, Blob, DOMException,
    document: {createElement: () => ({})},
    navigator: {userAgent: 'WPE'},
    addEventListener: (event, callback) => hooks.set(event, callback),
    setTimeout: (done, ms) => { waits.push(ms); done(); },
    fetch: async (url, options) => {
        if (infoMode) {
            assert.equal(url, 'https://127.0.0.1:18443/Items/00000000000000000000000000000101/PlaybackInfo');
            const {body, signal, ...init} = options;
            assert.deepEqual(JSON.parse(JSON.stringify(init)), {
                method: 'POST', mode: 'cors', credentials: 'omit', redirect: 'error',
                referrerPolicy: 'no-referrer', headers: {'Content-Type': 'application/json'}
            });
            const ticks = JSON.parse(body).StartTimeTicks;
            assert.equal(body, JSON.stringify({...JSON.parse(fixture('profile.json')), StartTimeTicks: ticks}));
            requested.push(ticks);
            if (signal) {
                signal.throwIfAborted();
                return new Promise((_, reject) => {
                    signal.addEventListener('abort', () => reject(signal.reason), {once: true});
                });
            }
            return new Response(fixture('source.json'), {headers: {'Content-Type': 'application/json'}});
        }
        calls.push(url);
        assert.equal(url, new URL('/clip.mp4', location.href).href);
        assert.equal(options.credentials, 'omit');
        assert.equal(options.redirect, 'error');
        return new Response(asset);
    }
}, {codeGeneration: {strings: false, wasm: false}});
context.window = context;
context.self = context;
for (const name of ['offline.js', 'js/main-e96e9bea.js', 'js/player.js'])
    vm.runInContext(readFileSync(name, 'utf8'), context, {filename: name, timeout: 3000});

// Instantiate just Litefin's profile, profile utilities and MediaHelper.
// Provide inert logging, Web platform flags, default settings and storage.
// Leave every codec probe without an affirmative answer.
const entries = Object.assign({}, ...context.webpackChunklitefin_tizen.map(chunk => chunk[1]));
const cache = {
    204: {}, 2279: {}, 3192: {}, 8866: {G: {}},
    3559: {v: {create: () => ({info() {}, debug() {}, warn() {}})}},
    5395: {PlayerSettings: {get: () => undefined}},
    6411: {storage}, 6913: {w: {get: () => null}}, 8664: {U: {isWeb: true}}
};
function load(id) {
    if (!cache[id]) {
        assert.ok([5345, 1695, 5803].includes(id), String(id));
        const target = cache[id] = {};
        entries[id]({}, target, load);
    }
    return cache[id];
}
load.d = (target, getters) => {
    for (const [name, get] of Object.entries(getters))
        Object.defineProperty(target, name, {get});
};
load.r = () => {};

const profile = load(5345).NN({backend: 'html5', playbackMode: 'auto'});
const media = load(5803).X;
const site = storage.getItem('litefin:serverUrl');
assert.equal(site, 'lumo-app://app-litefin/offline');
const UserId = storage.getItem('litefin:activeUserId');
const get = path => context.fetch(site + path).then(r => r.json());
const movies = await get('/Items/Latest');
assert.equal(movies.length, 18);
const playable = movies.filter(movie => movie.MediaSources.length);
assert.deepEqual(playable.map(movie => movie.Name), twoTitles ? ['Sample 07', 'Sample 08'] : ['Sample 01']);
const film = await get('/Items/' + playable[0].Id);
assert.equal(film.Id, film.MediaSources[0].Id);
assert.equal(film.RunTimeTicks, 120000000);
assert.equal(film.MediaSources.length, 1);
const query = {UserId, DeviceProfile: profile, EnableDirectPlay: true, MediaSourceId: film.Id};
const endpoint = site + '/Items/' + film.Id + '/PlaybackInfo?UserId=' + UserId;
const post = (url, data) => context.fetch(url, {method: 'POST', body: JSON.stringify(data)});
assert.equal((await post(endpoint.replace(film.Id, movies[1].Id), query)).status, 404);
assert.equal((await post(endpoint.replace('app-litefin', 'other'), query)).status, 404);
assert.equal((await context.fetch(endpoint)).status, 404);
assert.throws(() => new context.WebSocket(site), {name: 'SecurityError'});
for (const invalid of [{EnableDirectPlay: false}, {MaxStreamingBitrate: 1000},
                       {MediaSourceId: movies[1].Id}, {DeviceProfile: {DirectPlayProfiles: []}}]) {
    const denied = await post(endpoint, {...query, ...invalid});
    assert.deepEqual((await denied.json()).MediaSources, []);
}
assert.equal(calls.length, 0);

// The detail prefetch and real play request share one immutable asset.
const [first, second] = await Promise.all([post(endpoint, query), post(endpoint, query)]);
assert.equal(first.status, 200);
const playback = await first.json();
assert.deepEqual(await second.json(), playback);
assert.deepEqual(waits, cold ? [2500] : []);
assert.equal(playback.MediaSources.length, 1);
const mediaSource = playback.MediaSources[0];
assert.equal(mediaSource.Size, clip?.length ?? 163987);
const options = {
    serverUrl: site, itemId: film.Id, mediaSource, startPositionTicks: 0,
    playSessionId: playback.PlaySessionId, backendType: 'html5', audioStreamIndex: 1
};
const result = media.buildStreamUrl(options);
assert.equal(result.playMethod, 'DirectPlay');
assert.equal(result.isHls, false);
assert.equal(result.url, mediaSource.Path);
for (const suffix of ['', '/Progress', '/Stopped'])
    assert.equal((await post(site + '/Sessions/Playing' + suffix, {ItemId: film.Id})).status, 204);
if (direct) {
    assert.equal(result.url, loopback ? 'https://127.0.0.1:18443/clip.mp4' : 'lumo-app://app-litefin/clip.mp4');
    for (const startPositionTicks of [40000000, 50000000, 115000000]) {
        const info = await (await post(endpoint, {...query, StartTimeTicks: startPositionTicks})).json();
        const resume = media.buildStreamUrl({...options, startPositionTicks, mediaSource: info.MediaSources[0]});
        assert.equal(resume.playMethod, 'DirectPlay');
        assert.equal(resume.isHls, false);
        assert.equal(resume.url, result.url);
    }
    if (infoMode) {
        assert.deepEqual(mediaSource, {...film.MediaSources[0], SupportsDirectPlay: true, Path: result.url});
        for (const StartTimeTicks of [-1, 1.5, '0', 120000001])
            assert.equal((await post(endpoint, {...query, StartTimeTicks})).status, 400);
        assert.deepEqual(requested, [0, 0, 40000000, 50000000, 115000000]);
        for (const before of [true, false]) {
            const abort = new AbortController();
            if (before) abort.abort();
            const pending = context.fetch(endpoint + '&local=ignored', {
                method: 'POST', credentials: 'include', headers: {'X-Local': 'ignore'},
                body: JSON.stringify({...query, Extra: 'ignore'}), signal: abort.signal
            });
            abort.abort();
            await assert.rejects(pending, {name: 'AbortError'});
        }
        const cancelled = new AbortController();
        cancelled.abort();
        await assert.rejects(context.fetch({
            url: endpoint, method: 'POST', signal: cancelled.signal, json: async () => query
        }), {name: 'AbortError'});
        assert.deepEqual(await (await post(endpoint, query)).json(), playback);
        assert.equal(requested.length, 9);
        console.log('Verified synthetic profile projection, seek times, cancellation and retry.');
    }
    if (twoTitles) {
        const other = await get('/Items/' + playable[1].Id);
        assert.deepEqual(other, playable[1]);
        assert.equal(other.Id, other.MediaSources[0].Id);
        assert.notEqual(other.Id, film.Id);
        const alt = endpoint.replace(film.Id, other.Id);
        const request = {...query, MediaSourceId: other.Id};
        for (const movie of movies.filter(movie => !movie.MediaSources.length))
            assert.equal((await post(endpoint.replace(film.Id, movie.Id), query)).status, 404);
        for (const [route, body] of [[alt, query], [endpoint, request]])
            assert.deepEqual((await (await post(route, body)).json()).MediaSources, []);
        // Detail prefetch and play use ?UserId. The publisher API can omit
        // the query string. Interleave both forms and revisit the first title.
        const [a, b, c] = await Promise.all([
            post(alt, request), post(alt.split('?')[0], {UserId, DeviceProfile: profile}),
            post(endpoint.split('?')[0], {...query, StartTimeTicks: 40000000})
        ]);
        const secondTitle = await a.json();
        assert.deepEqual(await b.json(), secondTitle);
        assert.deepEqual(await c.json(), playback);
        assert.notEqual(secondTitle.PlaySessionId, playback.PlaySessionId);
        assert.equal(mediaSource.Id, film.Id);
        assert.deepEqual(secondTitle.MediaSources, [{...mediaSource, Id: other.Id}]);
        const next = media.buildStreamUrl({...options, itemId: other.Id, mediaSource: secondTitle.MediaSources[0],
            playSessionId: secondTitle.PlaySessionId});
        assert.equal(next.playMethod, 'DirectPlay');
        assert.equal(next.url, result.url);
        assert.equal(next.isHls, false);
        for (const suffix of ['', '/Progress', '/Stopped'])
            assert.equal((await post(site + '/Sessions/Playing' + suffix, {ItemId: other.Id})).status, 204);
        assert.deepEqual(await get('/Items/Latest'), movies);
        console.log('Verified separate Sample 07 and 08 identities, matching prefetches and a shared local asset.');
    }
    // The browser's media loader handles this URI. The JSON shim cannot
    // fetch an MP4, including after the player reports its position.
    assert.equal((await context.fetch(result.url)).status, 404);
    assert.equal((await context.fetch(result.url, {headers: {Range: 'bytes=53828-'}})).status, 404);
    assert.equal((await post(result.url, query)).status, 404);
    assert.equal(calls.length, 0);
    assert.equal(hooks.has('pagehide'), false);
    console.log('Litefin selected the direct MP4 for play and resume without a clip prefetch.');
} else {
    assert.ok(result.url.startsWith('blob:'));
    const blob = resolveObjectURL(result.url);
    assert.equal(blob.type, 'video/mp4');
    assert.deepEqual(Buffer.from(await blob.arrayBuffer()), clip);
    assert.equal(calls.length, 1);
    hooks.get('pagehide')({persisted: false});
    await Promise.resolve();
    assert.equal(resolveObjectURL(result.url), undefined);
    asset = clip.subarray(1);
    assert.equal((await post(endpoint, query)).status, 503);
    console.log('Litefin selected Direct Play. Verified the local clip, unsupported requests and disposal.');
}
