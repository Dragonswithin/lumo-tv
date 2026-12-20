// SPDX-License-Identifier: GPL-2.0-or-later
// Installed with v2. The query stays in this document for this session.
document.addSearch = () => {
    const field = append("input", "search");
    field.placeholder = "Find a title";
    field.oninput = () => {
        const needle = field.value.trim().toLowerCase();
        for (const b of films) b.hidden = !b.dataset.available || !b.textContent.toLowerCase().includes(needle);
    };
    field.onclick = () => films.find(b => !b.hidden)?.focus();
    document.onfocus = () => {
        update();
        if (document.activeElement === field) {
            title.textContent = films.every(b => b.hidden) ? "No matching films" : "Find a title";
            tip.textContent = "Type on your phone. OK selects the first match.";
        }
    };
    return field;
};
