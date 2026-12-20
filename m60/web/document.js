// SPDX-License-Identifier: GPL-2.0-or-later
// An intentionally small local document profile. One realm per launch.
// Pages never receive a native object, server URL, token or filesystem path.
(() => {
    "use strict";
    const nodes = [];
    const rules = [];
    let focus = null, pending = null, opened = false;
    const interactive = () => nodes.filter(n => !n.hidden && /^(button|input|video)$/.test(n.tag));
    const byId = id => nodes.find(n => n.id === id);
    function request(action) {
        if (pending) throw Error("one action per event");
        pending = action;
    }
    function element(tag) {
        if (!/^(h1|p|input|video|button)$/.test(tag)) throw Error("element");
        return {
            tag, id: "", textContent: "", value: "", placeholder: "", hidden: false, dataset: {},
            focus() { if (interactive().includes(this)) focus = this; },
            click() {
                if (this.tag === "video" && this.src === "first-light") request({type:"preview"});
                else if (this.onclick) this.onclick();
            }
        };
    }
    const document = {
        createElement: element,
        getElementById: byId,
        get activeElement() { return focus; },
        body: {
            appendChild(node) {
                if (nodes.length >= 16 || !/^[a-z][a-z0-9-]{0,30}$/.test(node.id) || byId(node.id))
                    throw Error("id");
                nodes.push(node);
                return node;
            }
        }
    };

    function parse(html, css) {
        // The launch message already contains the resolved, in-package
        // stylesheet and script. There is no URL or remote resource loader.
        const main = /<main>([\s\S]*?)<\/main>/.exec(html);
        if (!main) throw Error("missing main");
        let body = main[1].trim();
        while (body) {
            const match = /^<(input|button|video|h1|p)\b([^>]*)>/.exec(body);
            if (!match) throw Error("element");
            const n = element(match[1]);
            body = body.slice(match[0].length);
            let attrs = match[2].trim();
            while (attrs) {
                const a = /^(id|placeholder|type|src|controls)(?:="([^"]*)")?(\s|$)/.exec(attrs);
                if (!a) throw Error("attribute");
                n[a[1]] = a[2] ?? true;
                attrs = attrs.slice(a[0].length).trim();
            }
            if (n.tag !== "input") {
                const end = "</" + n.tag + ">";
                const pos = body.indexOf(end);
                if (pos < 0 || body.slice(0, pos).includes("<")) throw Error("end tag");
                n.textContent = body.slice(0, pos).trim().replace(/\s+/g, " ").replaceAll("&amp;", "&");
                body = body.slice(pos + end.length);
            }
            document.body.appendChild(n);
            body = body.trim();
        }
        css = css.trim();
        while (css) {
            const rule = /^(h1|p|button|video|input|#[a-z0-9-]+)(:focus)?\s*\{([^}]*)\}/.exec(css);
            if (!rule) throw Error("selector");
            const style = {};
            for (const part of rule[3].split(";")) {
                if (!part.trim()) continue;
                const field = /^\s*(color|background-color)\s*:\s*#([A-Fa-f0-9]{6})\s*$/.exec(part);
                if (!field) throw Error("declaration");
                style[field[1]] = parseInt(field[2], 16);
            }
            rules.push({selector:rule[1], active:!!rule[2], style});
            css = css.slice(rule[0].length).trim();
        }
    }

    function computed(n) {
        const style = {};
        for (const r of rules)
            if ((!r.active || focus === n) && (r.selector === n.tag || r.selector === "#" + n.id))
                Object.assign(style, r.style);
        return style;
    }
    function open(m) {
        opened = true;
        parse(m.html, m.css);
        let saved = m.storage;
        const api = m.library ? Object.freeze({
            version:m.version,
            connect:() => request({type:"connect"}),
            play:(item, quality) => request({type:"play", item, quality}),
            quality:value => request({type:"quality", value}),
            signOut:() => request({type:"signout"})
        }) : typeof saved === "string" ? Object.freeze({
            version:m.version,
            storage:Object.freeze({
                load:() => saved,
                save:value => {
                    if (typeof value !== "string" || value.length > 512) throw Error("storage limit");
                    request({type:"save", value});
                    saved = value;
                }
            })
        }) : undefined;
        Function("document", "lumo", '"use strict";\n' + m.script)(document, api);
    }
    function navigate(key) {
        const event = {key, defaultPrevented:false, preventDefault() { this.defaultPrevented = true; }};
        if (focus?.onkeydown) focus.onkeydown(event);
        if (event.defaultPrevented) return;
        if (key === "Enter") { focus?.click(); return; }
        const items = interactive();
        const delta = (key === "ArrowUp" || key === "ArrowLeft") ? -1 : 1;
        focus = items[Math.max(0, Math.min(items.length - 1, items.indexOf(focus) + delta))];
    }
    return function dispatch(m) {
        pending = null;
        if (!opened && m.type === "open") open(m);
        else if (m.type === "library" && document.onlibrary) document.onlibrary(m);
        else if (m.type === "key") navigate(m.key);
        else if (m.type === "text") {
            // Ignore a stale submission after a queued arrow moved focus.
            if (focus?.tag === "input") {
                focus.value = m.value;
                if (focus.oninput) focus.oninput();
            }
        } else if (m.type === "return") {
            if (document.onreturn) document.onreturn();
        } else throw Error("event");
        const items = interactive();
        if (!items.includes(focus)) focus = items[0];
        if (document.onfocus) document.onfocus();
        const title = nodes.find(n => n.tag === "h1");
        const summary = nodes.find(n => n.tag === "p");
        return JSON.stringify({
            title:title.textContent, hint:summary.textContent,
            accent:computed(title).color, focus:items.indexOf(focus),
            rows:items.map(n => ({
                kind:n.tag, label:n.tag === "input" ? n.value || n.placeholder : n.textContent,
                style:computed(n), detail:n.dataset.detail, progress:n.dataset.progress,
                quality:n.dataset.quality, item:n.dataset.item
            })), action:pending
        });
    };
})()
