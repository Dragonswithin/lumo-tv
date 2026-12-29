// SPDX-License-Identifier: GPL-2.0-or-later
// Isolated world in the pinned offline Litefin fixture only. Distinguish
// hiding controls from leaving the player without sending any page text.
(() => {
    'use strict';
    if (location.host !== 'app-litefin') return;
    const channel = window.webkit.messageHandlers.testEvent;
    const send = n => channel.postMessage(n);
    const media = ['loadedmetadata', 'loadeddata', 'canplay', 'play', 'playing',
        'pause', 'seeking', 'seeked', 'ended', 'waiting', null, 'error', 'abort'];
    media.forEach((type, i) => {
        if (!type) return;
        document.addEventListener(type, event => {
            if (!event.isTrusted || !(event.target instanceof HTMLVideoElement)) return;
            // The final pause may immediately precede a clean ended event.
            if (type === 'pause' && event.target.ended) return;
            send(i + 1);
            if (type === 'error') {
                const code = event.target.error?.code;
                send(Number.isInteger(code) && code >= 1 && code <= 4 ? 20 + code : 20);
            }
        }, true);
    });
    let state = 32;
    // Time a trusted Left delivered to the open player. No key text or
    // target information crosses the bridge. The listener is passive.
    document.addEventListener('keydown', event => {
        if (state !== 32 && event.isTrusted && !event.repeat && event.key === 'ArrowLeft')
            send(45);
    }, true);
    const active = el => el?.classList.contains('player-active');
    function report() {
        const visible = active(document.documentElement) || active(document.body);
        const next = !visible ? 32 : document.querySelector('.player-page.osd-active') ? 31 : 30;
        if (state !== next) {
            state = next;
            send(next);
        }
    }
    document.addEventListener('fullscreenchange', event => {
        if (event.isTrusted && state !== 32 && !document.fullscreenElement) send(33);
    });
    new MutationObserver(report).observe(document, {
        subtree: true, childList: true, attributes: true, attributeFilter: ['class']
    });
    report();
})();
