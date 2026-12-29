// SPDX-License-Identifier: GPL-2.0-or-later
// Only for a fresh Litefin request that has already chosen conversion.
// The client still selects the title, track, speed, delivery and bitrate.
window.lumoAvcLimits = (profile, transcode, copyVideo) => {
    'use strict';
    if (transcode !== true || copyVideo !== false ||
        !profile?.TranscodingProfiles?.some(p => p.Type === 'Video' &&
            p.VideoCodec?.toLowerCase().split(',').some(codec => codec.trim() === 'h264')))
        return profile;
    // AVC is limited to 1088 coded rows. Ask for 1080 visible lines.
    // Jellyfin takes the limits for its output URL from codec conditions.
    const limits = {Width:1920, Height:1080, VideoFramerate:60};
    const matches = p => p.Type === 'Video' && p.Codec?.toLowerCase() === 'h264';
    const profiles = profile.CodecProfiles || [];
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
    const result = profiles.map(p => matches(p) ? constrain(p) : p);
    if (!profiles.some(matches)) result.push(constrain({Type:'Video', Codec:'h264'}));
    return {...profile, CodecProfiles:result};
};
