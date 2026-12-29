// SPDX-License-Identifier: GPL-2.0-or-later
// The original client still parses its timeline, lays out the grid,
// handles every key and loads its own thumbnails and previews.
(() => {
    'use strict';
    const site = new URL('/offline', location.href).href;
    const count = Number(document.currentScript.dataset.count);
    const ids = Array.from({length: count}, (_, i) => String(i + 1).padStart(2, '0'));
    const day = '2024-01-08T12:00:00.000Z';
    const routes = new Map([
        ['/api/users/me', {name: 'Guest'}],
        ['/api/timeline/buckets', [{timeBucket: day, count}]],
        ['/api/timeline/bucket', {
            id: ids, fileCreatedAt: ids.map(() => day), ratio: ids.map(() => 4 / 3),
            isImage: ids.map(() => true)
        }]
    ]);
    for (const id of ids) {
        routes.set('/api/assets/' + id, {
            id, type: 'IMAGE', originalFileName: 'Sample ' + id, fileCreatedAt: day,
            exifInfo: {exifImageWidth: 640, exifImageHeight: 480}
        });
    }
    // A fixed marker selects the saved-profile route in the disposable
    // viewer. No credentials are needed or accepted by this data source.
    localStorage.setItem('immichlite.server', site);
    localStorage.setItem('immichlite.token', 'offline');
    localStorage.setItem('immichlite.authMode', 'login');
    window.XMLHttpRequest = class {
        open(method, url) {
            const path = new URL(url, location.href).href.split(/[?#]/, 1)[0];
            this.data = method === 'GET' && path.startsWith(site + '/') ?
                routes.get(path.slice(site.length)) : undefined;
        }
        setRequestHeader() {}
        send() {
            setTimeout(() => {
                this.status = this.data ? 200 : 404;
                this.responseText = JSON.stringify(this.data || {});
                this.readyState = 4;
                this.onreadystatechange?.();
            }, 0);
        }
    };
})();
