// SPDX-License-Identifier: GPL-2.0-or-later
// Only the signed package receives the Jellyfin functions and title list.
const title = document.getElementById("title");
const tip = document.getElementById("tip");
const films = [];
let signOut, filter, quality;
function append(tag, id) {
    const el = document.createElement(tag);
    el.id = id;
    return document.body.appendChild(el);
}
function clock(ms) {
    const seconds = Math.floor(ms / 1000);
    const pad = n => String(n).padStart(2, "0");
    return (seconds >= 3600 ? Math.floor(seconds / 3600) + ":" : "") +
        pad(Math.floor(seconds / 60) % 60) + ":" + pad(seconds % 60);
}
function update() {
    const current = document.activeElement;
    title.textContent = current?.dataset.progress ? "Continue watching" : "Short films";
    tip.textContent = current && current === signOut ? "End this Jellyfin session and return Home." :
        current?.dataset.hdr ? "Virtual HDR10 output. The desktop preview is SDR." :
        current?.dataset.conversion ? "Jellyfin will convert 4K HDR10 to 720p SDR." :
        current?.dataset.quality ? "Left or Right to change quality" : "Choose a film to play.";
}
function button(i) {
    const b = append("button", "film-" + i);
    b.dataset.item = i;
    b.onclick = () => lumo.play(i, b.dataset.quality || 0);
    b.onkeydown = e => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        if (b.dataset.quality) {
            quality = e.key === "ArrowLeft" ? 720 : 1080;
            for (const item of films) if (item.dataset.quality) item.dataset.quality = quality;
            lumo.quality(quality);
        }
    };
    return b;
}
document.onfocus = update;
document.onlibrary = data => {
    quality = data.quality;
    data.films.forEach((film, i) => {
        const b = films[i] ??= button(i);
        b.dataset.available = true;
        b.textContent = film.title;
        b.dataset.progress = Math.floor(10000 * film.position / film.duration);
        b.dataset.detail = film.position ? "Resume at " + clock(film.position) :
            (film.duration === 8000 ? "8 seconds" : clock(film.duration)) + "  /  SDR";
        b.dataset.conversion = film.conversion;
        b.dataset.hdr = film.hdr;
        if (film.hdr && !film.position) b.dataset.detail = "4K HDR10";
        if (film.conversion && !film.position) b.dataset.detail = "720p SDR";
        b.dataset.quality = film.selectable ? quality : 0;
        b.hidden = false;
    });
    for (const b of films.slice(data.films.length)) {
        b.dataset.available = false;
        b.hidden = true;
    }
    if (!signOut) {
        signOut = append("button", "exit");
        signOut.textContent = "Sign out of Jellyfin";
        signOut.onclick = () => lumo.signOut();
    }
    if (document.addSearch && !filter) filter = document.addSearch();
    if (filter) filter.oninput();
    if (data.restore) {
        const selected = films[data.selected];
        // Play On can select a film outside the current search results.
        if (filter && selected?.dataset.available && selected.hidden) {
            filter.value = "";
            filter.oninput();
        }
        selected?.focus();
    }
    update();
};
lumo.connect();
