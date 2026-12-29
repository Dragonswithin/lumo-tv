// SPDX-License-Identifier: GPL-2.0-or-later
// Immich Lite returns to setup on expiry but keeps trying the same
// bearer token on later visits. Only the account check can clear it.
(() => {
    'use strict';
    const client = Immich.Client.prototype;
    const me = client.me;
    client.me = function (done) {
        const {token, server, apiKey} = this;
        return me.call(this, (error, account) => {
            try {
                // A delayed reply for an earlier account, a connection
                // failure or missing library permissions must leave the
                // current sign-in alone.
                if (error?.status === 401 && !apiKey && token &&
                    server === localStorage.getItem('immichlite.server') &&
                    token === localStorage.getItem('immichlite.token'))
                    localStorage.removeItem('immichlite.token');
            } finally {
                done(error, account);
            }
        });
    };
})();
