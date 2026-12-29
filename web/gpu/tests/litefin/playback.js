// SPDX-License-Identifier: GPL-2.0-or-later
// Included in offline.js for --tv --play only. Titles and item routes
// refer to the same objects. Give only Sample 01 a media source.
    const film = movies[0];
    const streams = [
        {
            Type: 'Video', Index: 0, Codec: 'h264', CodecTag: 'avc1', Profile: 'High',
            Level: 12, Width: 320, Height: 180, AspectRatio: '16:9', BitDepth: 8,
            PixelFormat: 'yuv420p', VideoRange: 'SDR', VideoRangeType: 'SDR',
            ColorSpace: 'bt709', AverageFrameRate: 24, RealFrameRate: 24,
            BitRate: 85764, IsDefault: true, IsInterlaced: false
        },
        {
            Type: 'Audio', Index: 1, Codec: 'aac', Profile: 'LC', SampleRate: 48000,
            ChannelLayout: 'stereo', Channels: 2, BitRate: 18489, IsDefault: true
        }
    ];
    const source = {
        Id: film.Id, Name: 'Alternating cues', Type: 'Default', Protocol: 'File',
        Container: 'mp4', Size: 163987, Bitrate: 109324, RunTimeTicks: 120000000,
        MediaStreams: streams, DefaultAudioStreamIndex: 1, DefaultSubtitleStreamIndex: -1,
        SupportsDirectStream: false, SupportsTranscoding: false, IsRemote: false
    };
    guest.Policy.EnableMediaPlayback = true;
    Object.assign(film, {
        Overview: 'Twelve seconds of numbered pictures with alternating left and right cues.',
        RunTimeTicks: source.RunTimeTicks, Container: source.Container, VideoType: 'VideoFile',
        MediaSources: [source], MediaStreams: streams, Chapters: []
    });

    // Keep the original fetch bound to one read-only bundle member.
    // Litefin can prefetch metadata without starting media playback.
    const readClip = window.fetch.bind(window, new URL('/clip.mp4', location.href).href,
                                       {credentials: 'omit', redirect: 'error'});
    let pending;
    async function clipURL() {
        const response = await readClip();
        if (!response.ok) throw new Error('Missing cue clip');
        const data = await response.arrayBuffer();
        if (data.byteLength !== source.Size) throw new Error('Incomplete cue clip');
        return URL.createObjectURL(new Blob([data], {type: 'video/mp4'}));
    }
    window.addEventListener('pagehide', event => {
        if (!event.persisted && pending) {
            pending.then(url => URL.revokeObjectURL(url), () => {});
            pending = null;
        }
    });

    const contains = (value, codec) => typeof value === 'string' &&
        value.toLowerCase().split(',').some(name => name.trim() === codec);
    function acceptsClip(body) {
        const profiles = body?.DeviceProfile?.DirectPlayProfiles;
        return body?.EnableDirectPlay !== false && (!body?.UserId || body.UserId === guest.Id) &&
            (!body?.MediaSourceId || body.MediaSourceId === source.Id) &&
            (!body?.MaxStreamingBitrate || body.MaxStreamingBitrate >= source.Bitrate) &&
            Array.isArray(profiles) && profiles.some(p => p?.Type === 'Video' &&
                contains(p.Container, 'mp4') && contains(p.VideoCodec, 'h264') &&
                contains(p.AudioCodec, 'aac'));
    }
    const reports = new Set(['/Sessions/Capabilities/Full', '/Sessions/Playing',
                             '/Sessions/Playing/Progress', '/Sessions/Playing/Stopped']);
    const reply = (value, status = 200) => new Response(JSON.stringify(value), {
        status, headers: {'Content-Type': 'application/json'}
    });
    window.fetch = async (request, options = {}) => {
        const url = new URL(request.url || request, location.href);
        const method = options.method || request.method || 'GET';
        if (method !== 'POST' || !url.href.startsWith(site + '/'))
            return localData(request, options);
        const route = url.href.split(/[?#]/, 1)[0].slice(site.length);
        if (reports.has(route)) return new Response(null, {status: 204});
        if (route !== '/Items/' + film.Id + '/PlaybackInfo') return reply({}, 404);
        let body;
        try {
            body = options.body ? JSON.parse(options.body) : await request.json();
        } catch {
            return reply({}, 400);
        }
        if (!acceptsClip(body))
            return reply({MediaSources: [], ErrorCode: 'NoCompatibleStream'});
        try {
            // 2.12.0 uses Path verbatim for direct play without remuxing.
            // The client owns player selection, controls and HTML media.
            if (!pending) pending = clipURL();
            const Path = await pending;
            return reply({PlaySessionId: id(4), MediaSources: [{...source, SupportsDirectPlay: true, Path}]});
        } catch {
            pending = null;
            return reply({}, 503);
        }
    };
