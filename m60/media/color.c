// SPDX-License-Identifier: GPL-2.0-or-later
// Limited-range BT.709 YUV420P to the little-endian ARGB overlay. Each
// chroma pair serves two columns on two adjacent rows. Center the output
// on signed zero so saturating arithmetic also clips to the byte range.
// Coefficients are rounded after multiplication by 128. Subtracting
// 18768 accounts for the 16-offset black level and the signed bias.
#include <arm_neon.h>
#include <stdint.h>
#include <string.h>
static inline uint8x8_t clamp8(int16x8_t luma, int16x8_t add) {
    return veor_u8(vreinterpret_u8_s8(vqrshrn_n_s16(vqaddq_s16(luma, add), 7)), vdup_n_u8(128));
}
static inline int16x8_t multiply_y(uint8x8_t bytes) {
    return vmlaq_n_s16(vdupq_n_s16(-18768), vreinterpretq_s16_u16(vmovl_u8(bytes)), 149);
}
static inline void stretch(uint8_t *out, uint32x4_t px) {
    uint32x2_t a = vget_low_u32(px);
    uint32x2_t b = vget_high_u32(px);
    vst1_u32((uint32_t *)out, a);
    vst1_u32((uint32_t *)(out + 8), vext_u32(a, b, 1));
    vst1_u32((uint32_t *)(out + 16), b);
}
// Caller provides a packed 720p or 1080p picture and a full-width output
// band. Convert only [left, right) in source pixels, in whole NEON groups.
// At 720p duplicate the middle two pixels of each four and the second
// row of each pair. No sampling across the rectangle edges.
void lumo_sdr_region(unsigned w, const uint8_t *src, uint32_t *pixels, unsigned first,
                     unsigned rows, unsigned left, unsigned right) {
    if (w != 1280 && w != 1920)
        return;
    unsigned h = w == 1920 ? 1080 : 720;
    if (first >= h || rows > h - first || ((first | rows) & 1) ||
        left >= right || right > w || ((left | right) & 15))
        return;
    const uint8_t *u0 = src + w * h, *v0 = u0 + w * h / 4;
    uint8_t *dest = (uint8_t *)pixels;
    // 16 source pixels occupy 24 or 16 output pixels respectively.
    unsigned offset = left * (w == 1280 ? 6 : 4);
    uint8x8_t neutral = vdup_n_u8(128);
    for (unsigned row = first; row < first + rows; row += 2) {
        const uint8_t *y = src + row * w;
        const uint8_t *u = u0 + row * w / 4;
        const uint8_t *v = v0 + row * w / 4;
        uint8_t *out = dest + offset;
        for (unsigned x = left; x < right; x += 16) {
            int16x8_t cb = vreinterpretq_s16_u16(vsubl_u8(vld1_u8(u + x / 2), neutral));
            int16x8_t cr = vreinterpretq_s16_u16(vsubl_u8(vld1_u8(v + x / 2), neutral));
            int16x8_t r = vmulq_n_s16(cr, 229);
            int16x8_t g = vmlaq_n_s16(vmulq_n_s16(cr, -68), cb, -27);
            int16x8_t b = vqaddq_s16(vshlq_n_s16(cb, 8), vmulq_n_s16(cb, 14));
            int16x8x2_t red = vzipq_s16(r, r);
            int16x8x2_t green = vzipq_s16(g, g);
            int16x8x2_t blue = vzipq_s16(b, b);
            for (unsigned j = 0; j < 2; j++) {
                uint8x16_t ys = vld1q_u8(y + x + j * w);
                int16x8_t lo = multiply_y(vget_low_u8(ys)), hi = multiply_y(vget_high_u8(ys));
                uint8x16x4_t bgra = {{vcombine_u8(clamp8(lo, blue.val[0]), clamp8(hi, blue.val[1])),
                                      vcombine_u8(clamp8(lo, green.val[0]), clamp8(hi, green.val[1])),
                                      vcombine_u8(clamp8(lo, red.val[0]), clamp8(hi, red.val[1])),
                                      vdupq_n_u8(255)}};
                if (w == 1920) {
                    vst4q_u8(out + j * 7680, bgra);
                } else {
                    uint32_t tmp[16];
                    vst4q_u8((uint8_t *)tmp, bgra);
                    for (unsigned k = 0; k < 4; k++)
                        stretch(out + j * 7680 + 24 * k, vld1q_u32(tmp + 4 * k));
                }
            }
            out += w == 1920 ? 64 : 96;
        }
        if (w == 1280) {
            memcpy(dest + 15360 + offset, dest + 7680 + offset, (right - left) * 6);
            dest += 23040;
        } else
            dest += 15360;
    }
}

void lumo_sdr(unsigned w, const uint8_t *src, uint32_t *pixels, unsigned first, unsigned rows) {
    lumo_sdr_region(w, src, pixels, first, rows, 0, w);
}
