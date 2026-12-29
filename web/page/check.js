// SPDX-License-Identifier: GPL-2.0-or-later
// Still patterns. No flashing, automatic changes, settings or persistent state.
"use strict";
const cards = [...document.querySelectorAll("button")];
const full = document.querySelector("aside");
const patterns = [...full.querySelectorAll("div")];
const notes = [
    "Look for the outer frame on all four sides. The dashed line marks the safe area.",
    "Look for a difference between neighboring shades, especially at both ends.",
    "From left to right you should see white, yellow, cyan, green, magenta, red, blue and black."
];
let selected = 0;

// Narrow steps at the ends make clipping easy to spot. These are web colors,
// independent of each input's video levels.
function strips(name, colors) {
    for (const panel of document.querySelectorAll(name)) {
        for (const color of colors) {
            const strip = document.createElement("i");
            strip.style.backgroundColor = color;
            strip.style.width = (100 / colors.length) + "%";
            panel.appendChild(strip);
        }
    }
}
strips(".tones", [0, 6, 12, 20, 32, 56, 88, 112, 144, 168, 200, 224, 235, 243, 249, 255]
    .map(v => "rgb(" + [v, v, v].join(",") + ")"));
strips(".color", ["#fff", "#ff0", "#0ff", "#0f0", "#f0f", "#f00", "#00f", "#000"]);

function draw() {
    cards.forEach((card, index) => {
        card.setAttribute("aria-current", String(index === selected));
        patterns[index].hidden = index !== selected;
    });
    document.getElementById("hint").textContent = notes[selected];
    cards[selected].focus({preventScroll: true});
}
document.addEventListener("keydown", event => {
    if (event.key === "Enter") full.hidden = !full.hidden;
    else if (event.key === "ArrowRight" || event.key === "ArrowDown")
        selected = (selected + 1) % cards.length;
    else if (event.key === "ArrowLeft" || event.key === "ArrowUp")
        selected = (selected + cards.length - 1) % cards.length;
    else return;
    event.preventDefault();
    draw();
});
draw();
