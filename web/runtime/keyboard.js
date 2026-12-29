// SPDX-License-Identifier: GPL-2.0-or-later
// In the isolated keyboard world, one OK may edit the field with focus.
// Only its request number and keyboard kind leave this world.
async function edit(request) {
    const e = document.activeElement;
    if (!(e instanceof HTMLInputElement || e instanceof HTMLTextAreaElement) ||
        e.disabled || e.readOnly || !e.getClientRects().length)
        return 0;
    const kind = e.type;
    if (!['text', 'email', 'tel', 'search', 'url', 'password', 'number', 'textarea'].includes(kind))
        return 0;
    const secret = kind === 'password' || /token|password|secret|api.?key|pin/i.test(
        [e.name, e.id, e.placeholder, e.autocomplete].join(' '));
    const value = await window.webkit.messageHandlers.keyboard.postMessage(request + (secret ? ',2' : ',1'));
    if (typeof value !== 'string' || !e.isConnected || e !== document.activeElement ||
        e.type !== kind || e.disabled || e.readOnly || !e.getClientRects().length ||
        (e.maxLength >= 0 && value.length > e.maxLength))
        return 1;
    e.value = value;
    e.dispatchEvent(new Event('input', {bubbles:true}));
    e.dispatchEvent(new Event('change', {bubbles:true}));
    return 1;
}
