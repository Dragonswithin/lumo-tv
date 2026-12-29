// SPDX-License-Identifier: GPL-2.0-or-later
// In a private top-frame world, observe a single remote navigation.
// Neither a URL, a focused title nor any form text leaves this script.
(() => {
    'use strict';
    const channel = window.webkit.messageHandlers.lumoMotion;
    const litefin = location.host === 'app-litefin';
    const photos = location.host === 'bundle';
    const check = location.host === 'app-screen';
    if (!litefin && !photos && !check) return;
    // Only the isolated viewer writes this one-use number. A reply
    // already on the way to the viewer cannot arm a newer navigation.
    let pending, armed;
    globalThis.lumoArm = id => {
        pending = undefined;
        armed = id;
        return true;
    };
    function fresh(scene = false) {
        return pending && performance.now() < (scene ? pending.sceneUntil : pending.until);
    }
    function report(values, scene = false) {
        if (!fresh(scene)) return;
        const id = pending.id;
        pending = undefined;
        channel.postMessage([id, ...values].join(','));
    }
    function port(el) {
        const box = el.getBoundingClientRect();
        const x = Math.round(box.left + el.clientLeft);
        const y = Math.round(box.top + el.clientTop);
        const left = Math.max(0, x), top = Math.max(0, y);
        const w = Math.min(innerWidth, x + el.clientWidth) - left;
        const h = Math.min(innerHeight, y + el.clientHeight) - top;
        return [left, top, w, h];
    }
    function moved() {
        if (!fresh()) return;
        for (const [el, left, top, area] of pending.ports) {
            if (!el.isConnected) continue;
            const dx = Math.round(el.scrollLeft - left), dy = Math.round(el.scrollTop - top);
            if (!dx && !dy) continue;
            // A diagonal, nested layout change or a page jump has no
            // reliable intermediate picture. Leave it to the normal draw.
            if ((dx && dy) || Math.abs(dx) > area[2] || Math.abs(dy) > area[3] ||
                port(el).some((n, i) => n !== area[i])) {
                pending = undefined;
                return;
            }
            report([...area, dx, dy]);
            return;
        }
    }
    function fade(scene = false) {
        report([0, 0, innerWidth, innerHeight, 0, 0], scene);
    }
    addEventListener('keydown', event => {
        if (!event.isTrusted) return;
        const id = armed;
        armed = 0;
        pending = undefined;
        if (!id || !['ArrowUp', 'ArrowRight', 'ArrowDown', 'ArrowLeft', 'Enter'].includes(event.key) ||
            event.target?.closest?.('input,textarea,[contenteditable=true]')) return;
        const ports = [];
        const now = performance.now();
        // A photo or details route can take seconds to load. A new
        // key always supersedes this request, even during a fetch.
        pending = {id, ports, until: now + 400, sceneUntil: now + 5000};
        if (check) {
            // Pattern changes can fade. Keep ordinary focus moves crisp.
            if (event.key === 'Enter' || document.querySelector('aside:not([hidden])')) fade();
            return;
        }
        // While viewing a photo, keep the key pending for the next image.
        if (photos && document.querySelector('#viewer:not(.hidden):not([hidden])')) {
            pending.photo = event.key === 'ArrowLeft' || event.key === 'ArrowRight';
            return;
        }
        const card = document.querySelector(photos ? '#grid .tile.focused' :
            '.media-card.focused,.media-card:focus,.media-card:focus-within');
        if (!card) return;
        if (photos && event.key === 'Enter') pending.photo = true;
        for (let el = card.parentElement; el && ports.length < 4; el = el.parentElement) {
            if (!el.matches(photos ? '#grid' : '.row-items,.page-content,.library-scroll-container'))
                continue;
            if (el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth) continue;
            const area = port(el);
            if (area[2] > 0 && area[3] > 0) ports.push([el, el.scrollLeft, el.scrollTop, area]);
        }
        if (ports.length) {
            requestAnimationFrame(moved);
            // Release any detached grid even if neither scrolling nor
            // another key arrives. Only the small scene flags live on.
            setTimeout(() => { ports.length = 0; }, 400);
        }
        if (litefin && event.key === 'Enter') pending.details = true;
    }, true);
    addEventListener('scroll', moved, true);
    if (photos) {
        // The viewer assigns its preloaded photo before painting. Waiting
        // for the second image load event can miss that paint entirely.
        new MutationObserver(changes => {
            if (!fresh(true) || !pending.photo) return;
            const image = document.querySelector(
                '#viewer:not(.hidden):not([hidden]) #viewer-img:not(.loading)');
            if (image && changes.some(change => change.target === image)) fade(true);
        }).observe(document, {attributes: true, subtree: true, attributeFilter: ['src']});
    }
    if (litefin) {
        // Router changes may use pushState. Do not sample a route at rest.
        new MutationObserver(() => {
            if (fresh(true) && pending.details && /^#\/details(?:[/?]|$)/.test(location.hash) &&
                document.querySelector('.details-page')) fade(true);
        }).observe(document, {childList: true, subtree: true});
    }
})();
