// SPDX-License-Identifier: GPL-2.0-or-later
// WebKit runs this in an isolated world of the selected entry page.
// Only the active login belongs to the next visit. No cookies, saved
// forms, alternate servers, admin keys or browsing history cross over.
profile => {
    'use strict';
    const {app, site, session} = profile;
    const host = app === 'immich-lite' ? 'bundle' : 'app-litefin';
    if (location.protocol !== 'lumo-app:' || location.host !== host ||
        location.pathname !== '/index.html' || window !== top) return;
    const store = localStorage;
    const litefin = app === 'litefin';
    if (!litefin && app !== 'immich-lite') return;
    const channel = window.webkit.messageHandlers.lumoLogin;
    // Tell the native viewer to retire the one script containing an
    // account. A reload can race that message. Mark this tab before
    // writing any local storage so the launch grant is spent even then.
    let restore = false;
    if (Object.prototype.hasOwnProperty.call(profile, 'session')) {
        channel.postMessage(false);
        const marker = 'lumo.login.restored';
        try {
            restore = sessionStorage.getItem(marker) === null;
            sessionStorage.setItem(marker, '1');
        } catch {
            // No durable proof for this tab. Let the person sign in.
            restore = false;
        }
    }
    const serverKey = litefin ? 'litefin:serverUrl' : 'immichlite.server';
    const active = 'litefin:activeUserId';
    const device = 'litefin:deviceId';
    const sessions = 'litefin:serverSessions';
    const photoToken = 'immichlite.token';
    if (store.getItem(serverKey) === null) {
        store.setItem(serverKey, site);
        if (restore && session && litefin) {
            store.setItem(active, session.user);
            store.setItem(device, session.device);
            store.setItem(sessions, JSON.stringify({
                [site]: [{userId: session.user, accessToken: session.token}]
            }));
        } else if (restore && session) {
            store.setItem(photoToken, session.token);
            store.setItem('immichlite.authMode', 'login');
        }
    }
    function selected() {
        if (store.getItem(serverKey) !== site) return null;
        if (!litefin) {
            const token = store.getItem(photoToken);
            return token && !store.getItem('immichlite.apiKey') ? {token} : null;
        }
        const user = store.getItem(active);
        const currentDevice = store.getItem(device);
        if (!user || !currentDevice) return null;
        const profiles = JSON.parse(store.getItem(sessions) || '{}')[site];
        if (!Array.isArray(profiles)) return null;
        const current = profiles.find(p => p.userId === user);
        return current && current.accessToken ?
            {token: current.accessToken, user, device: currentDevice} : null;
    }

    // Match the controller's portable session fields before crossing
    // the WebKit boundary. A complete but unsavable choice displaces
    // the old account. It stays usable in this page's own storage.
    const identifier = /^(?:[a-f0-9]{32}|[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})$/i;
    function report() {
        const next = selected();
        if (!next || typeof next.token !== 'string' ||
            !/^[a-zA-Z0-9+/=._~-]{12,2048}$/.test(next.token)) return 'null';
        if (litefin && (!identifier.test(next.user) || !identifier.test(next.device))) return 'null';
        // All permitted fields are ASCII and together fit one 4096-byte datagram.
        return JSON.stringify(next);
    }

    // A later document has no launch session. Its first report must
    // include an empty selection if the previous page cleared it.
    let last = restore ? JSON.stringify(session) : undefined;
    function save() {
        try {
            const next = report();
            if (next !== last) {
                channel.postMessage(next);
                last = next;
            }
        } catch {
            // A partially written preference is not a completed login.
        }
    }
    // Each app writes several preferences in one task. Observe only after
    // that task. The periodic check covers async sign-in and token expiry.
    document.addEventListener('lumo-login-update', () => queueMicrotask(save));
    window.addEventListener('pagehide', save);
    if (!restore) save();
    setInterval(save, 500);
}
