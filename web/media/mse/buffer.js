// SPDX-License-Identifier: GPL-2.0-or-later
// One non-live MediaSource, owned by this test page. Only a new remote
// selection requests playback. Never turn a user's pause into a refill.
function monitorBuffer(player, source, report, fail) {
    'use strict';
    // Reserve one fragment for decoder lookahead and scheduling. Wait
    // for most of two fragments on refill to avoid rapid pause/play.
    const low = 1, high = 1.8;
    let playing = false, held = false, closed = false;
    let timer = null, timeout = null, version = 0;

    function cancel() {
        clearInterval(timer);
        clearTimeout(timeout);
        timer = timeout = null;
        playing = held = false;
        ++version;
    }
    function close() {
        cancel();
        closed = true;
    }
    function play() {
        const requested = ++version;
        player.play().catch(() => {
            if (!closed && playing && !held && requested === version) {
                close();
                fail(31);
            }
        });
    }
    function ahead() {
        const now = player.currentTime;
        const ranges = player.buffered;
        // A later range across a gap cannot feed the current position.
        for (let i = 0; i < ranges.length; ++i) {
            if (ranges.start(i) <= now && now < ranges.end(i))
                return ranges.end(i) - now;
        }
        return 0;
    }
    function inspect() {
        if (!playing || closed || player.seeking || player.ended || player.error ||
            source.readyState === 'closed') return;
        const left = ahead();
        const complete = source.readyState === 'ended' && left > 0 &&
            player.currentTime + left >= player.duration - 0.001;
        if (held) {
            if (left >= high || complete) {
                held = false;
                clearTimeout(timeout);
                timeout = null;
                report(28);
                play();
            }
        } else if (left < low && !complete && source.readyState === 'open') {
            held = true;
            const request = ++version;
            report(27);
            player.pause();
            // Allow four ordinary two-second refills, then relinquish
            // the visit. A late response cannot re-open it.
            timeout = setTimeout(() => {
                if (!held || closed || request !== version) return;
                close();
                fail(39);
            }, 8000);
        }
    }
    function toggle() {
        if (closed || player.ended || player.error) return;
        if (playing) {
            const waiting = held;
            cancel();
            player.pause();
            if (waiting) report(29);
        } else {
            playing = true;
            // timeupdate can stop during starvation. Keep a small
            // independent poll while this page owns a request.
            timer = setInterval(inspect, 100);
            inspect();
            if (!held) play();
        }
    }
    player.addEventListener('ended', close);
    player.addEventListener('error', close);
    source.addEventListener('sourceclose', close);
    source.addEventListener('sourceended', inspect);
    return {inspect, toggle, close};
}
