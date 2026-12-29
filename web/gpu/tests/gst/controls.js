// SPDX-License-Identifier: GPL-2.0-or-later
// Only the controls fixtures add this script to the silent test page.
// A flushing seek recovers the quarter-second of audio discarded on
// pause. A normal play() would resume with a hole in the old segment.
(() => {
    'use strict';
    let started = false;
    addEventListener('keydown', event => {
        if (!event.isTrusted || !available) return;
        if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
            event.preventDefault();
            event.stopImmediatePropagation();
            player.currentTime = event.key === 'ArrowLeft' ? 3 : 8;
            return;
        }
        if (event.key !== 'Enter') return;
        if (!started) {
            started = true;
            return;
        }
        if (!player.paused || player.ended) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        const frame = Math.floor(player.currentTime * 24);
        if (frame % 24 > 1 && frame % 24 < 17) {
            report(37);
            return;
        }
        report(20000 + frame);
        player.addEventListener('seeked', () => player.play().catch(() => report(31)), {once: true});
        player.currentTime = frame / 24;
    }, true);
})();
