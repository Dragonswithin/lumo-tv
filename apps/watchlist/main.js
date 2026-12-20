// SPDX-License-Identifier: GPL-2.0-or-later
// A small offline app using only the document API and its own saved string.
const field = document.getElementById("add");
const tip = document.getElementById("tip");
const header = document.getElementById("title");
const slots = ["one", "two", "three", "four"].map(id => document.getElementById(id));
const titles = JSON.parse(lumo.storage.load() || "[]");
let removing = -1, message = "";

function draw() {
    const active = document.activeElement;
    if (removing !== -1 && active !== slots[removing]) removing = -1;
    header.textContent = "Watchlist   " + titles.length + " / 4";
    slots.forEach((row, i) => {
        row.hidden = i >= titles.length;
        if (!row.hidden) row.textContent =
            (i === removing ? "Remove? " : titles[i].seen ? "Seen    " : "Next    ") + titles[i].name;
    });
    if (active === field) {
        tip.textContent = message || (titles.length === slots.length
            ? "List full. Choose a title and press Left to remove it."
            : "Type a title on your phone, then press OK to save it.");
    } else {
        message = "";
        tip.textContent = removing !== -1 ? "OK removes this title. Right keeps it." :
            "OK changes watched status. Left offers to remove a title.";
    }
}

function save() {
    lumo.storage.save(JSON.stringify(titles));
}

field.oninput = () => { message = ""; };
field.onclick = () => {
    const name = field.value.trim();
    if (!name || titles.length === slots.length) return;
    if (titles.some(t => t.name.toLowerCase() === name.toLowerCase())) {
        message = "That title is already on your list.";
        return;
    }
    titles.push({name, seen:false});
    save();
    field.value = "";
    draw();
    slots[titles.length - 1].focus();
};

slots.forEach((row, i) => {
    row.onkeydown = e => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
        e.preventDefault();
        removing = e.key === "ArrowLeft" ? i : -1;
    };
    row.onclick = () => {
        if (removing === i) {
            removing = -1;
            titles.splice(i, 1);
            if (titles.length === 0) field.focus();
            else slots[Math.min(i, titles.length - 1)].focus();
        } else {
            titles[i].seen = !titles[i].seen;
        }
        save();
    };
});
document.onfocus = draw;
field.focus();
draw();
