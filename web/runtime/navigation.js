// SPDX-License-Identifier: GPL-2.0-or-later
// Only a boolean leaves this isolated world. A route or a photo
// identifier can be private. The remote's Exit always belongs to Lumo.
(() => {
    'use strict';
    const channel = window.webkit.messageHandlers.lumoBack;
    const litefin = location.host === 'app-litefin';
    const visible = id => {
        const el = document.getElementById(id);
        return el && !el.hidden && !el.classList.contains('hidden');
    };
    function photos() {
        if (visible('viewer')) return 'photo';
        const rail = document.getElementById('rail');
        if (!visible('browse') || !rail || rail.classList.contains('open')) return '';
        // The arrow identifies a collection nested inside a section.
        // A title without the arrow leads back to the rail. Do not read
        // album names, image URLs or translated labels to tell them apart.
        if (document.getElementById('crumb')?.firstElementChild) return 'collection';
        if (document.getElementById('title')?.hasChildNodes() ||
            visible('search') || visible('settings') || visible('map') || visible('slides'))
            return 'section';
        return '';
    }
    // Litefin appends a dialog over its parent. Only its identity
    // stays here. Do not read labels, descriptions or item IDs.
    function dialog(selectors) {
        const stack = document.querySelectorAll(selectors);
        return stack[stack.length - 1];
    }
    function movie() {
        // Litefin keeps closed menus in the document. The settings
        // list and its choices reuse the same overlay. A stable action
        // in the parent distinguishes it without reading a single label.
        const open = dialog('.player-page .modal-overlay.visible, .chapters-modal-overlay.visible, ' +
                            '.queue-modal-overlay.visible, .description-modal-overlay.visible');
        if (open) return open;
        const menu = document.querySelector('.track-menu-overlay.visible');
        if (menu) {
            // Primary and secondary subtitles use identical markup.
            // The mode button survives focus changes and is replaced
            // on changing lists. Its identity stays inside this world.
            const mode = menu.querySelector('.track-mode-switch');
            if (mode) return mode;
            return menu.querySelector('[data-id="playbackSpeed"]') ? 'settings' : 'choices';
        }
        return document.querySelector('.player-page.osd-active') ? 'controls' : location.hash;
    }
    let last;
    function report() {
        let state = '';
        if (litefin) {
            // The published router uses fragments, including pushState
            // changes which don't fire a hashchange event.
            const hash = location.hash;
            // Back hides the controls first. Once they disappear, a
            // second Back must still be able to return to the title.
            if (/^#\/player(?:[/?]|$)/.test(hash))
                state = movie();
            else if (/^#\/details(?:[/?]|$)/.test(hash))
                state = dialog('.modal-overlay.visible, .queue-modal-overlay.visible') || hash;
            else if (/^#\/(?:library|search|settings|favorites|person|discover|genres|livetv)(?:[/?]|$)/.test(hash))
                state = hash;
            else if (document.querySelector('.login-page [data-section="quick-connect"]:not(.hidden)'))
                state = 'connect';
        } else if (location.host === 'bundle') {
            state = photos();
        }
        // A transition between two inner screens earns another Back
        // even though both reports are true. An unrelated DOM update
        // on the same screen must not defeat the TV's escape press.
        if (last !== state) {
            channel.postMessage(Boolean(state));
            last = state;
        }
    }
    addEventListener('hashchange', report);
    addEventListener('popstate', report);
    // No constant timer or layout measurements on a still page.
    new MutationObserver(report).observe(document.documentElement, {
        subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'hidden']
    });
    report();
})();
