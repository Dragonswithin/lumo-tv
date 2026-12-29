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
console.log('Only converted AVC gets size limits. Existing lower limits are preserved.');
