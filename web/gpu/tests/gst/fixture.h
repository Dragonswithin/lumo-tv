// SPDX-License-Identifier: GPL-2.0-or-later
// One offline fixture per disposable viewer build. None can be used
// with a configured server or a real app profile.
#ifndef LUMO_MEDIA_TEST
#error "This header is for the isolated ARM media fixture"
#endif
#ifdef LUMO_LITEFIN_TEST
#define TEST_APP "litefin"
#else
#define TEST_APP "film-lab"
#endif
