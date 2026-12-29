// SPDX-License-Identifier: GPL-2.0-or-later
// Run with node. An optional argument names the pre-batch covers.js for
// comparison. Count JS callbacks and read/write order, not browser timings.
'use strict';
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync(__dirname + '/../covers.js', 'utf8');

function gallery(script = source) {
    const events = {}, frames = [], decoding = [];
    const work = {callbacks: 0, readsAfterWrite: 0, draws: 0};
    let changed = false;
    function read(value) {
        if (changed) work.readsAfterWrite++;
        changed = false;
        return value;
    }
    class Image {
        constructor(options) {
            Object.assign(this, {
                complete: true, isConnected: true, eligible: true, hidden: false,
                naturalWidth: 640, naturalHeight: 480, w: 160, h: 240,
                position: '50% 50%', fit: 'cover', currentSrc: 'first'
            }, options);
            this.classList = {
                add: name => { assert.equal(name, 'lumo-sized'); this.hidden = changed = true; },
                remove: () => { this.hidden = false; changed = true; }
            };
        }
        // Settles in flush(), as the decoder thread does before a frame.
        decode() {
            return {then: (ready, failed) => {
                decoding.push(() => {
                    if (this.broken) failed(Error('broken'));
                    else { this.decoded = true; ready(); }
                });
            }};
        }
        get clientWidth() { return read(this.w); }
        get clientHeight() { return read(this.h); }
        matches(selector) {
            return this.eligible && selector.includes(this.photo ? '#grid .tile.photo' : '.media-card');
        }
        after(tile) {
            assert.equal(this.tile, undefined);
            assert.equal(tile.className, 'lumo-cover');
            tile.previousElementSibling = this;
            this.tile = tile;
            tile.remove = () => { delete this.tile; changed = true; };
            changed = true;
        }
    }
    vm.runInNewContext(script, {
        HTMLImageElement: Image,
        document: {
            documentElement: {},
            addEventListener(type, fn, capture) { assert.equal(capture, true); events[type] = fn; },
            createElement(tag) {
                assert.equal(tag, 'canvas');
                return {
                    setAttribute(name, value) { assert.equal(name + value, 'aria-hiddentrue'); },
                    getContext(type, options) {
                        assert.equal(type, '2d');
                        assert.equal(options.alpha, false);
                        const tile = this;
                        return {
                            fillRect(...args) {
                                assert.equal(this.fillStyle, '#172d39');
                                assert.deepEqual(args, [0, 0, tile.width, tile.height]);
                            },
                            drawImage(img, ...args) {
                                if (img.fail) throw Error('unavailable');
                                if (script === source) assert.ok(img.decoded);
                                work.draws++;
                                tile.geometry = args;
                            }
                        };
                    }
                };
            }
        },
        getComputedStyle(img) {
            return {
                get objectPosition() { return read(img.position); },
                get objectFit() { return read(img.fit); }
            };
        },
        requestAnimationFrame(fn) { frames.push(fn); },
        addEventListener(type, fn) { events[type] = fn; },
        MutationObserver: class {
            constructor(fn) { events.mutate = fn; }
            observe(_, options) { assert.equal(options.attributeFilter.join(','), 'src,srcset'); }
        }
    });
    const load = target => { events.load({target}); return target; };
    const add = options => load(new Image(options));
    function flush() {
        for (const settle of decoding.splice(0)) settle();
        work.callbacks += frames.length;
        for (const fn of frames.splice(0)) fn();
    }
    return {events, work, add, load, flush};
}

function burst(script) {
    const g = gallery(script);
    const images = Array.from({length: 18}, (_, i) =>
        g.add({fit: ['cover', 'contain', 'fill'][i % 3], photo: i % 2}));
    assert.equal(g.work.draws, 0);
    g.flush();
    const geometry = images.map(img => {
        assert.ok(img.hidden);
        return img.tile.geometry;
    });
    assert.deepEqual(geometry.slice(0, 3), [[-80, 0, 320, 240], [0, 60, 160, 120], [0, 0, 160, 240]]);
    return {geometry, ...g.work};
}
const {geometry, ...batch} = burst(source);
assert.deepEqual(batch, {callbacks: 1, readsAfterWrite: 0, draws: 18});
if (process.argv[2]) {
    const before = fs.readFileSync(process.argv[2], 'utf8');
    assert.equal(createHash('sha256').update(before).digest('hex'),
        '8376071f0f3c4ba53941a308bf006e2ba1766c99e03a793e8ebccbdbd682da47');
    const {geometry: previous, ...control} = burst(before);
    assert.deepEqual(previous, geometry);
    assert.deepEqual(control, {callbacks: 18, readsAfterWrite: 17, draws: 18});
    console.log('control', control);
}
console.log('batch', batch);

{
    // The second batch encounters a full cache. An unrelated image
    // needs no measurements, but a cached one can still be replaced.
    const g = gallery();
    const images = Array.from({length: 40}, () => g.add());
    g.flush();
    assert.deepEqual(g.work, {callbacks: 2, readsAfterWrite: 0, draws: 32});
    const previous = images[1].tile;
    g.load(images[1]);
    g.flush();
    assert.ok(!previous.width && images[1].tile.width === 160);
    assert.equal(g.work.draws, 33);
}

{
    const g = gallery();
    const stale = g.add(), loading = g.add(), recycled = g.add();
    stale.isConnected = loading.complete = recycled.eligible = false;
    const ignored = [stale, loading, recycled, g.add({naturalHeight: 7}), g.add({w: 7}),
        g.add({fit: 'none'}), g.add({position: 'left'}), g.add({fail: true})];
    const ok = g.add();
    g.load(ok);
    g.flush();
    assert.ok(ignored.every(img => !img.hidden && !img.tile));
    assert.equal(g.work.draws, 1);
    const old = ok.tile;
    g.events.mutate([{type: 'attributes', target: ok}]);
    assert.ok(!ok.hidden && !ok.tile && !old.width && !old.height);
    g.load(ok);
    ok.w = 200;
    g.flush();
    assert.equal(ok.tile.width, 200);
    ok.tile.previousElementSibling = null;
    g.events.mutate([{type: 'childList', removedNodes: [ok]}]);
    assert.ok(!ok.hidden && !ok.tile);
}
for (const [count, w, h] of [[32, 8, 8], [6, 1024, 512]]) {
    const g = gallery();
    const oversize = g.add({w: 1024, h: 513});
    const images = Array.from({length: count}, () => g.add({w, h}));
    const extra = g.add({w, h});
    g.flush();
    assert.ok(!oversize.hidden && images.every(img => img.hidden) && !extra.hidden);
    images[0].isConnected = false;
    g.events.mutate([{type: 'childList', removedNodes: [images[0]]}]);
    g.load(extra);
    g.flush();
    assert.ok(!images[0].hidden && extra.hidden);
    g.events.resize();
    assert.ok([...images, extra].every(img => !img.hidden && !img.tile));
}

{
    // A card can get another picture while the first is being decoded, and
    // a damaged one never becomes ready. Both keep the publisher's image.
    const g = gallery();
    const recycled = g.add(), broken = g.add({broken: true}), good = g.add();
    recycled.currentSrc = 'second';
    g.flush();
    assert.ok(!recycled.hidden && !recycled.tile && !broken.hidden && !broken.tile);
    assert.ok(good.hidden && g.work.draws === 1);
    g.load(recycled);
    g.flush();
    assert.ok(recycled.hidden && g.work.draws === 2);
}
