// SPDX-License-Identifier: GPL-2.0-or-later
// Measurement build only. Tests use generated inputs, never an account.
// This object and all pixel readback stay out of the installable renderer.
#ifndef LUMO_OFFSCREEN
#error "The observation must never link into the window renderer."
#endif
#include "compositor.h"
#include <GLES2/gl2.h>
#include <unistd.h>

bool check_frame(void) {
#ifdef LUMO_PIXELS
    const int points[][2] = {
        {0, 0}, {1919, 1079}, {95, 64}, {96, 64}, {239, 151}, {751, 355},
        {905, 355}, {1161, 355}, {1759, 751}, {1760, 751}, {200, 752}, {960, 540}
    };
    unsigned char out[sizeof points / sizeof points[0]][4];
    for (size_t i = 0; i < sizeof points / sizeof points[0]; i++)
        glReadPixels(points[i][0], HEIGHT - 1 - points[i][1], 1, 1,
                     GL_RGBA, GL_UNSIGNED_BYTE, out[i]);
    return glGetError() == GL_NO_ERROR && write(1, out, sizeof out) == (int)sizeof out;
#else
    return true;
#endif
}
