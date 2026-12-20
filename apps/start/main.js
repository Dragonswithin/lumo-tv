// SPDX-License-Identifier: GPL-2.0-or-later
const field = document.getElementById("name");
const title = document.getElementById("title");
const tip = document.getElementById("tip");
field.oninput = () => {
    title.textContent = field.value.trim() || "Movie night";
    tip.textContent = field.value ? "Ready to watch. Press Down, then OK." : "Send a name from your phone.";
};
field.onclick = () => document.getElementById("film").focus();
document.getElementById("reset").onclick = () => {
    field.value = "";
    field.oninput();
    field.focus();
};
field.focus();
