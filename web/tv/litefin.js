// SPDX-License-Identifier: GPL-2.0-or-later
// Litefin 2.12 ships its own network client, profile handling, navigation
// and player. Let the TV open a field directly, avoid animated layouts on
// the CPU renderer, ask the server for films in the form that costs the TV
// least, and reach the player's controls with the arrows. Never handle a
// password or submit on an edit.
(() => {
    'use strict';
    for (const [key, value] of Object.entries({
        'pref:loginPageLayout': 'classic',
        'pref:modernLoginPage': 'false',
        'litefin:layout': 'classic',
        'litefin:disableBlurhash': 'true',
        'litefin:disableCardScaling': 'true',
        'pref:disableSidebarAnimation': 'true',
        'pref:disableLibraryBlurhash': 'true',
        'pref:heroCarousel': 'false',
        'pref:scrollSmoothingDuration': 'instant',
        'pref:verticalScrollMode': 'native',
        'pref:horizontalScrollMode': 'native',
        'pref:rememberLastActiveUser': 'true',
        // The player mixes more than two channels down by itself, so such a film can come as it
        // is. If the server has to convert the sound anyway, two channels are enough.
        'player:allowedAudioChannels': '8',
        'player:transcodeMaxAudioChannels': '2',
        // A film with converted sound comes in pieces. The browser takes MP4 as it is. The other
        // kind, TS, has to be taken apart by a script first, which is too slow here.
        'player:enableFmp4HlsContainer': 'true',
        'player:forceFmp4HlsContainer': 'true',
        // Seconds to load ahead at least. A film in 4K needs up to 12 MB for each of them.
        'player:html5MaxBufferLength': '10'
    })) {
        if (localStorage.getItem(key) === null)
            localStorage.setItem(key, value);
    }

    // Hold the row still while its visible titles are reachable. The TV
    // otherwise repaints seven posters just to move to the next one.
    window.lumoRowOffset = (card, row, left, width, viewport, extent, center) => {
        if (!card.matches('.home-page .media-card') ||
            !card.hasAttribute('data-virtual-index') ||
            document.documentElement.dir === 'rtl' || width <= 0 || width >= viewport) return center;
        const visible = row.scrollLeft;
        const margin = Math.min(12, (viewport - width) / 3);
        if (left >= visible + margin && left + width <= visible + viewport - margin) return visible;
        if (left < visible + margin) return Math.max(0, left + width + margin - viewport);
        return Math.min(extent - viewport, Math.max(0, left - margin));
    };

    const fields = '#manual-username, #manual-password, #password-input, #server-url';
    const visible = element => element && !element.disabled && element.getClientRects().length;
    const manual = () => document.querySelector('.login-page .manual-section:not(.hidden)');
    const order = ['.quick-connect-btn', '#manual-username', '#manual-password',
        '.manual-signin-btn', '.back-btn', '.change-server-btn'];
    const options = form => order.map(selector => form.querySelector(selector)).filter(visible);
    const focus = element => element.focus({preventScroll: true});

    // The upstream login form initially waits for an extra click to
    // unlock its platform keyboard. Only adapt these four login fields.
    document.addEventListener('focusin', event => {
        const element = event.target;
        if (!element.matches(fields) || !element.closest('.login-page')) return;
        element.readOnly = false;
        const form = manual();
        if (element.id !== 'manual-username' || !form || form.dataset.tvReady) return;
        form.dataset.tvReady = '1';
        const quick = form.querySelector('.quick-connect-btn');
        if (visible(quick)) focus(quick);
    }, true);

    // Keep the arrow order identical to the TV layout. Litefin normally
    // waits for a platform keyboard to move on from a completed field.
    document.addEventListener('change', event => {
        const form = manual();
        if (!form || !form.contains(event.target)) return;
        const next = {'manual-username': '#manual-password',
            'manual-password': '.manual-signin-btn'}[event.target.id];
        if (next && visible(form.querySelector(next))) focus(form.querySelector(next));
    }, true);
    window.addEventListener('keydown', event => {
        // In a browser the player takes Up and Down by their names for a volume of its own. That
        // one stays low for all later films, and no key would lead to the seek bar or the buttons.
        // By their numbers alone they move between those, as on other TVs.
        if (event.isTrusted && ['ArrowUp', 'ArrowDown'].includes(event.key) &&
            location.hash.startsWith('#/player') &&
            !event.target.matches('input:not([type="range"]), textarea')) {
            event.preventDefault();
            event.stopImmediatePropagation();
            const {keyCode, repeat} = event;
            event.target.dispatchEvent(new KeyboardEvent('keydown',
                {bubbles: true, cancelable: true, keyCode, repeat}));
            return;
        }
        // Litefin remembers a separate keyboard focus. On this platform
        // pressing OK on Quick Connect otherwise clicks the username box.
        // Only a real press on the visible, focused button can activate it.
        if (event.key === 'Enter' && event.isTrusted && event.target === document.activeElement &&
            event.target.matches('.login-page .manual-section button, ' +
                '.login-page [data-section="quick-connect"] button') && visible(event.target)) {
            event.preventDefault();
            event.stopImmediatePropagation();
            if (!event.repeat) event.target.click();
            return;
        }
        const form = manual();
        if (!form || !form.contains(event.target)) return;
        const items = options(form);
        const index = items.indexOf(event.target);
        if (index === -1) return;
        const direction = {ArrowUp: -1, ArrowDown: 1, ArrowLeft: -1, ArrowRight: 1}[event.key];
        if (direction) {
            event.preventDefault();
            event.stopImmediatePropagation();
            focus(items[(index + direction + items.length) % items.length]);
        }
    }, true);
})();
