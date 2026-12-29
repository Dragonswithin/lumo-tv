// SPDX-License-Identifier: GPL-2.0-or-later
'use strict';
const assert = require('node:assert/strict');
global.window = {};
require('../avc-limits.js');
const adjust = window.lumoAvcLimits;
const video = {Type:'Video', VideoCodec:'hevc, H264'};
const profile = {TranscodingProfiles:[video]};
for (const flags of [[true,true],[true,undefined],[false,false],[undefined,false]])
    assert.equal(adjust(profile, ...flags), profile);
for (const other of [{}, {TranscodingProfiles:[{Type:'Video', VideoCodec:'hevc'}]},
                      {TranscodingProfiles:[{Type:'Audio', AudioCodec:'aac'}]}])
    assert.equal(adjust(other, true, false), other);
const first = adjust(profile, true, false);
assert.equal(profile.CodecProfiles, undefined);
const limits = first.CodecProfiles[0];
assert.deepEqual(limits.Conditions.map(c => c.Value), ['1920','1080','60']);
assert.ok(limits.Conditions.every(c => c.IsRequired && c.Condition === 'LessThanEqual'));
const w = {Property:'Width', Condition:'LessThanEqual', Value:'1280'};
const h = {Property:'Height', Condition:'LessThanEqual', Value:'2160'};
const other = {Type:'Video', Codec:'hevc', Conditions:[h]};
const chosen = {...profile, CodecProfiles:[other,{...limits, Conditions:[w,h]}]};
const adjusted = adjust(chosen, true, false);
assert.equal(adjusted.CodecProfiles[0], other);
assert.deepEqual(adjusted.CodecProfiles[1].Conditions.map(c => c.Value), ['1280','1080','60']);
assert.equal(h.Value, '2160');
assert.deepEqual(adjust(adjusted, true, false), adjusted);
// Both details modules may prefetch without conversion flags. The server
// can choose to transcode immediately, including after an audio change.
const range = {Condition:'EqualsAny', Property:'VideoRangeType', IsRequired:false,
    Value:'SDR|DOVI|HDR10|DOVIWithHDR10|DOVIWithSDR|DOVIInvalid'};
const hevc = {Type:'Video', Codec:'hevc', Conditions:[h,range]};
const audio = {Type:'Audio', Codec:'aac', Conditions:[range]};
const automatic = {...profile, CodecProfiles:[hevc,{Type:'Video', Codec:'h264', Conditions:[range,w]},audio]};
const original = JSON.stringify(automatic);
const limited = adjust(automatic);
const [high, normal, sound] = limited.CodecProfiles;
assert.equal(high.Conditions[0], h);
assert.deepEqual(high.Conditions[1], {...range, Value:'SDR|HDR10|DOVIWithHDR10|DOVIWithSDR'});
assert.deepEqual(normal.Conditions.map(c => c.Value), [high.Conditions[1].Value,'1280','1080','60']);
assert.equal(sound, audio);
assert.equal(JSON.stringify(automatic), original);
assert.equal(limited.TranscodingProfiles, automatic.TranscodingProfiles);
assert.deepEqual(adjust(limited), limited);
const direct = {CodecProfiles:[hevc]};
const refused = adjust(direct, false, false);
assert.deepEqual(refused, {CodecProfiles:[high]});
assert.equal(adjust(refused), refused);
const sole = {...hevc, Conditions:[{...range, Value:'DOVI'}]};
const blocked = adjust({CodecProfiles:[sole]}).CodecProfiles[0];
assert.ok(blocked.Conditions.some(c => c.Condition === 'NotEquals' && c.Value === 'DOVI'));
assert.ok(blocked.Conditions.every(c => c.Value));
assert.equal(adjust(undefined), undefined);
console.log('Standalone DV is excluded. Initial and retry AVC limits leave compatible ranges and HEVC sizes alone.');

const request = window.lumoVideoLimits, check = window.lumoCheckVideo;
const version = {VideoRangeType:'DOVIWithHDR10', DvProfile:8, DvBlSignalCompatibilityId:1};
for (const stream of [undefined, {VideoRangeType:'SDR'}, version, {...version, VideoRangeType:'DOVI'}]) {
    assert.deepEqual(request(automatic, undefined, undefined, stream), {DeviceProfile:limited});
    check(stream, false);
}
for (const stream of [{DvProfile:5}, {VideoRangeType:'DOVI'}, {VideoRangeType:'DOVIInvalid'}]) {
    const fields = request(automatic, undefined, undefined, stream);
    assert.deepEqual(fields, {DeviceProfile:limited, AllowVideoStreamCopy:false});
    // Preserve explicit direct-only choices. Reject an incompatible reply.
    assert.equal(request(automatic, false, false, stream).AllowVideoStreamCopy, undefined);
    assert.equal(request(automatic, true, true, stream).AllowVideoStreamCopy, undefined);
    assert.throws(() => check(stream, false), /HDR10 or SDR/);
    check(stream, true);
}
console.log('A standalone Dolby Vision edition needs actual conversion. A compatible base remains eligible.');
