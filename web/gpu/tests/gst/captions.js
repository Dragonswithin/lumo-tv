// SPDX-License-Identifier: GPL-2.0-or-later
// Generated film-lab only. WebKit owns text timing, layout and painting.
// No substitute text nodes or drawing operations if the track is absent.
(() => {
    'use strict';
    const style = document.createElement('style');
    style.textContent = [
        'html, body { margin:0; background:transparent; overflow:hidden }',
        'h1, p { display:none }',
        '#state { display:block; position:fixed; top:42%; width:100%; text-align:center }',
        'video { position:fixed; inset:0; width:100%; height:100%; background:transparent }',
        'video::cue { color:#ffff00; background-color:rgba(0,0,0,.8); font-size:64px; font-weight:bold }',
        'video::cue(.night) { color:#00ffff }'
    ].join('\n');
    document.head.append(style);
    function subtitles() {
        try {
            const track = player.addTextTrack('subtitles', 'Sky', 'en');
            const day = new VTTCue(1, 3, 'First light');
            const night = new VTTCue(6.5, 9, '<c.night>Stars above</c>');
            track.addEventListener('cuechange', () => {
                const active = track.activeCues;
                if (!active || active.length > 1) return report(44);
                report(!active.length ? 43 : active[0] === day ? 41 : active[0] === night ? 42 : 44);
            });
            track.addCue(day);
            track.addCue(night);
            track.mode = 'showing';
            report(track.mode === 'showing' && track.cues?.length === 2 ? 40 : 44);
        } catch {
            report(44);
        }
    }
    if (player.readyState >= 1) subtitles();
    else player.addEventListener('loadedmetadata', subtitles, {once:true});

    // Fixed targets enter different active cues. The original OK, pause,
    // stop and normal end paths stay with the generated page.
    addEventListener('keydown', event => {
        if (!event.isTrusted || !available || !Number.isFinite(player.duration) ||
            !['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        player.currentTime = event.key === 'ArrowRight' ? 7 : 2;
    }, true);
})();
