// SPDX-License-Identifier: GPL-2.0-or-later
(() => {
    'use strict';
    const selector = '.home-page .media-card .card-image img, #grid .tile.photo img.thumb';
    // On this CPU, resampling a shelf of JPEGs while scrolling can take
    // a second. Size each loaded cover once and let WebKit copy it at 1:1.
    // Only the published row layout is eligible. Keep the original
    // images everywhere else, including detail pages and the full viewer.
    const covers = new Map();
    const limit = 32;
    const budget = 3 * 1024 * 1024; // At most 12 MiB of 32-bit poster pixels.
    let pixels = 0;
    const release = img => {
        const tile = covers.get(img);
        if (!tile) return;
        covers.delete(img);
        pixels -= tile.width * tile.height;
        img.classList.remove('lumo-sized');
        tile.remove();
        tile.width = tile.height = 0;
    };
    function measure(img) {
        if (!img.isConnected || !img.complete || !img.matches(selector)) return;
        const {naturalWidth, naturalHeight} = img;
        if (naturalWidth < 8 || naturalHeight < 8) return;
        const width = img.clientWidth, height = img.clientHeight;
        if (width < 8 || height < 8 || width * height > 512 * 1024) return;
        // Snapshot values now. A computed style object is live.
        const {objectPosition, objectFit} = getComputedStyle(img);
        return {img, width, height, naturalWidth, naturalHeight, objectPosition, objectFit};
    }
    function paintCover({img, width, height, naturalWidth, naturalHeight, objectPosition, objectFit}) {
        const area = width * height;
        release(img);
        if (pixels + area > budget || covers.size >= limit) return;
        if (objectPosition !== '50% 50%' || !['cover', 'contain', 'fill'].includes(objectFit))
            return;
        const tile = document.createElement('canvas');
        tile.width = width;
        tile.height = height;
        tile.className = 'lumo-cover';
        tile.setAttribute('aria-hidden', 'true');
        const context = tile.getContext('2d', {alpha: false});
        if (!context) return;
        let w = width, h = height;
        if (objectFit !== 'fill') {
            const fit = objectFit === 'cover' ? Math.max : Math.min;
            const scale = fit(width / naturalWidth, height / naturalHeight);
            w = naturalWidth * scale;
            h = naturalHeight * scale;
        }
        context.fillStyle = '#172d39';
        context.fillRect(0, 0, width, height);
        try {
            context.drawImage(img, (width - w) / 2, (height - h) / 2, w, h);
        } catch {
            // Leave the original visible and continue with the other covers.
            return;
        }
        // Immich Lite uses the first child to load and unload each tile.
        img.after(tile);
        img.classList.add('lumo-sized');
        covers.set(img, tile);
        pixels += area;
    }
    // Read the whole batch before inserting any canvases. Interleaving
    // these operations can force another layout for each loaded poster.
    // Give overflow its own batch in case earlier covers do not fit.
    let pending;
    function prepare(img) {
        if (pending?.has(img)) return;
        if (!pending || pending.size === limit) {
            const batch = pending = new Set();
            requestAnimationFrame(() => {
                if (pending === batch) pending = null;
                // An earlier batch can fill the cache. Only an existing
                // cover in this batch can then free room for another.
                if ((covers.size === limit || pixels === budget) &&
                    !Array.from(batch).some(img => covers.has(img))) return;
                const plans = Array.from(batch, measure);
                for (const plan of plans) if (plan) paintCover(plan);
            });
        }
        pending.add(img);
    }
    // A canvas gets nothing from a picture that is still being decoded, and
    // would stay empty. Asking for it here also moves that work off the
    // thread that answers the keys. WebKit draws the original when it is
    // ready, so a cover that cannot be made leaves nothing blank.
    document.addEventListener('load', event => {
        const img = event.target;
        if (!(img instanceof HTMLImageElement) || !img.matches(selector)) return;
        const source = img.currentSrc;
        img.decode().then(() => { if (img.currentSrc === source) prepare(img); }, () => {});
    }, true);
    // Both apps recycle cards. Reveal the publisher's image again as soon
    // as its source changes, even if the new download fails.
    new MutationObserver(changes => {
        if (!covers.size) return;
        let trimmed = false;
        for (const change of changes) {
            if (change.type === 'attributes') release(change.target);
            else if (change.removedNodes.length) trimmed = true;
        }
        if (trimmed) {
            for (const [img, tile] of covers)
                if (!img.isConnected || tile.previousElementSibling !== img) release(img);
        }
    }).observe(document.documentElement, {
        subtree: true, childList: true, attributes: true, attributeFilter: ['src', 'srcset']
    });
    addEventListener('resize', () => {
        for (const img of covers.keys()) release(img);
    });
})();
