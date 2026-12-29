// SPDX-License-Identifier: GPL-2.0-or-later
// A disposable guest's data source. Litefin owns routing, focus, layout,
// scrolling, key handling and the details page. No synthetic key events.
(() => {
    'use strict';
    const site = new URL('/offline', location.href).href;
    const id = n => String(n).padStart(32, '0');
    const guest = {Id: id(1), Name: 'Guest', Configuration: {}, Policy: {EnableMediaPlayback: false}};
    const info = {
        Id: id(2), ServerName: 'Sample shelves', ProductName: 'Jellyfin Server',
        Version: '12.4.0', StartupWizardCompleted: true
    };
    const library = {
        Id: id(3), Name: 'Motion', Type: 'CollectionFolder', CollectionType: 'movies',
        IsFolder: true, ImageTags: {}
    };
    const movies = Array.from({length: 18}, (_, i) => ({
        Id: id(101 + i), Type: 'Movie', MediaType: 'Video',
        Name: 'Sample ' + String(i + 1).padStart(2, '0'), ProductionYear: 2000 + i,
        RunTimeTicks: 54000000000, Overview: 'Synthetic movie for the offline motion test.',
        UserData: {Played: false, IsFavorite: false, PlaybackPositionTicks: 0},
        ImageTags: {Primary: 'poster'}, BackdropImageTags: [], Genres: ['Demo'],
        MediaSources: [], MediaStreams: [], People: [], ProviderIds: {}
    }));

    // A fixed nonempty placeholder selects the published client's saved
    // profile flow. It has no authority anywhere, including in this mock.
    const profile = {userId: guest.Id, userName: guest.Name, accessToken: 'offline'};
    for (const [key, value] of Object.entries({
        'litefin:activeUserId': guest.Id,
        'litefin:deviceId': 'test-fixture',
        'litefin:serverUrl': site,
        'litefin:serverSessions': JSON.stringify({[site]: [profile]}),
        'litefin:serverInfoMap': JSON.stringify({[site]: info}),
        'pref:rememberLastActiveUser': 'true',
        'pref:heroCarousel': 'false',
        'pref:scrollSmoothingDuration': 'instant',
        'pref:horizontalScrollMode': 'native',
        'pref:verticalScrollMode': 'native',
        'pref:homeRowsLimit': String(movies.length)
    })) localStorage.setItem(key, value);

    // Some Web Engine builds omit the media API. As in the TV trial,
    // the app's capability probe must find no playable codecs there.
    const create = document.createElement.bind(document);
    if (typeof create('video').canPlayType !== 'function') {
        document.createElement = (name, ...rest) => {
            const element = create(name, ...rest);
            if (name === 'video') element.canPlayType = () => '';
            return element;
        };
    }

    const list = Items => ({Items, TotalRecordCount: Items.length, StartIndex: 0});
    const routes = new Map([
        ['/Users/' + guest.Id, guest],
        ['/System/Info/Public', info],
        ['/Users/' + guest.Id + '/Views', list([library])],
        ['/UserItems/Resume', list([])],
        ['/Shows/NextUp', list([])],
        ['/Items/Latest', movies],
        ['/Items', list(movies)],
        ['/Items/' + library.Id, library],
        ['/Plugins', []]
    ]);
    for (const movie of movies) {
        const item = '/Items/' + movie.Id;
        routes.set(item, movie);
        routes.set(item + '/SpecialFeatures', []);
        routes.set(item + '/Collections', list([]));
        routes.set(item + '/Similar', list([]));
        routes.set('/Videos/' + movie.Id + '/AdditionalParts', list([]));
    }

    // No fall-through to a real fetch, even on an unfamiliar request.
    // The locale files and artwork still load from the read-only bundle.
    window.fetch = async (request, options = {}) => {
        const url = new URL(request.url || request, location.href);
        const method = options.method || request.method || 'GET';
        const route = url.href.split(/[?#]/, 1)[0].slice(site.length);
        const found = method === 'GET' && url.href.startsWith(site + '/') && routes.has(route);
        return new Response(JSON.stringify(found ? routes.get(route) : {}), {
            status: found ? 200 : 404, headers: {'Content-Type': 'application/json'}
        });
    };
    window.WebSocket = class {
        constructor() { throw new DOMException('Offline fixture', 'SecurityError'); }
    };
})();
