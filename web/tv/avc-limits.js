// SPDX-License-Identifier: GPL-2.0-or-later
// Litefin still decides whether to request a conversion. Jellyfin can
// choose one on the very first request, before a decoder error or retry.
window.lumoAvcLimits = (profile, transcode, copyVideo) => {
    'use strict';
    const profiles = profile?.CodecProfiles || [];
    const convertsAvc = profile?.TranscodingProfiles?.some(p => p.Type === 'Video' &&
        p.VideoCodec?.toLowerCase().split(',').some(codec => codec.trim() === 'h264'));
    const matches = p => p.Type === 'Video' && p.Codec?.toLowerCase() === 'h264';
    // A codec probe has no frame rate or picture processor state. Keep
    // advertised compatible base layers, but never offer standalone DV.
    const standalone = value => /^(DOVI|DOVIInvalid)$/i.test(value.trim());
    const ranges = entry => {
        if (entry.Type !== 'Video' || !entry.Conditions) return entry;
        let changed = false;
        const conditions = entry.Conditions.flatMap(c => {
            if (c.Property !== 'VideoRangeType' || c.Condition !== 'EqualsAny') return [c];
            const values = c.Value.split('|');
            const keep = values.filter(v => !standalone(v));
            if (keep.length === values.length) return [c];
            changed = true;
            if (keep.length) return [{...c, Value:keep.join('|')}];
            // Never turn a list containing only DV into an empty wildcard.
            return [c, ...values.map(Value => ({...c, Condition:'NotEquals', Value}))];
        });
        return changed ? {...entry, Conditions:conditions} : entry;
    };
    // AVC is limited to 1088 coded rows. Ask for 1080 visible lines.
    // Jellyfin takes the limits for its output URL from codec conditions.
    const limits = {Width:1920, Height:1080, VideoFramerate:60};
    const constrain = entry => {
        const conditions = [...(entry.Conditions || [])];
        for (const [name, value] of Object.entries(limits)) {
            const at = conditions.findIndex(c => c.Property === name && c.Condition === 'LessThanEqual');
            if (at < 0) {
                conditions.push({Condition:'LessThanEqual', Property:name, Value:String(value), IsRequired:true});
            } else if (Number(conditions[at].Value) > value) {
                conditions[at] = {...conditions[at], Value:String(value)};
            }
        }
        return {...entry, Conditions:conditions};
    };
    const result = profiles.map(p => {
        const supported = ranges(p);
        return convertsAvc && matches(p) ? constrain(supported) : supported;
    });
    // A forced retry may omit the AVC codec entry altogether.
    if (convertsAvc && transcode === true && copyVideo === false && !profiles.some(matches))
        result.push(constrain({Type:'Video', Codec:'h264'}));
    if (result.length === profiles.length && result.every((p,i) => p === profiles[i])) return profile;
    return {...profile, CodecProfiles:result};
};

(() => {
    'use strict';
    // Match Player's test for a picture with no usable base layer.
    const requiresVision = video => video?.DvProfile === 5 ||
        (/^DOVI(Invalid)?$/i.test(video?.VideoRangeType) && video.DvProfile == null &&
         !video.DvBlSignalCompatibilityId);

    // A high count can rule out this edition. A low one cannot promise
    // playback. Some servers report one even when the header says twelve.
    const tooManyReferences = video => {
        if (typeof video?.Codec !== 'string' || video.Codec.toLowerCase() !== 'h264') return false;
        const {Width, Height, RefFrames} = video;
        if (![Width, Height, RefFrames].every(n => Number.isSafeInteger(n) && n > 0)) return false;
        return !lumoAvcReferences.some(([w, h, count]) =>
            Width <= w && Height <= h && RefFrames <= count);
    };

    window.lumoVideoLimits = (profile, transcode, copyVideo, video) => {
        if (transcode !== false && copyVideo !== true && (requiresVision(video) || tooManyReferences(video))) {
            // Jellyfin can still offer the original when only stream copy
            // is disabled. Require new video on all three request paths.
            return {DeviceProfile:window.lumoAvcLimits(profile, true, false),
                EnableDirectPlay:false, EnableDirectStream:false, AllowVideoStreamCopy:false};
        }
        return {DeviceProfile:window.lumoAvcLimits(profile, transcode, copyVideo)};
    };

    // A server without video conversion may still offer an HTTP stream
    // or remux. Check the chosen method before the player opens the URL.
    window.lumoCheckVideo = (video, converting) => {
        if (requiresVision(video) && !converting)
            throw new Error('This film needs video conversion. Choose an HDR10 or SDR version.');
        if (tooManyReferences(video) && !converting)
            throw new Error('This film needs video conversion. Choose a different version.');
    };
})();
