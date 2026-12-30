// SPDX-License-Identifier: GPL-2.0-or-later
// Build-time ARM probe. The browser SDK pins the Fontconfig runtime only.
// Use its small public interface without importing the host's header tree.
#include <stdio.h>
#include <string.h>

typedef struct _FcPattern Pattern;
typedef struct _FcConfig Config;
typedef struct {
    int count, capacity;
    Pattern **fonts;
} FontSet;
enum { FcSetSystem = 0, FcMatchPattern = 0, FcResultMatch = 0 };

extern int FcGetVersion(void);
extern int FcInit(void);
extern FontSet *FcConfigGetFonts(Config *, int);
extern Pattern *FcPatternCreate(void);
extern int FcPatternAddString(Pattern *, const char *, const unsigned char *);
extern int FcConfigSubstitute(Config *, Pattern *, int);
extern void FcDefaultSubstitute(Pattern *);
extern Pattern *FcFontMatch(Config *, Pattern *, int *);
extern int FcPatternGetString(const Pattern *, const char *, int, unsigned char **);
extern void FcPatternDestroy(Pattern *);

static int matches(const char *family, const char *wanted) {
    Pattern *pattern = FcPatternCreate();
    if (!pattern || (*family && !FcPatternAddString(pattern, "family", (const unsigned char *)family))
        || !FcConfigSubstitute(NULL, pattern, FcMatchPattern))
        return 0;
    FcDefaultSubstitute(pattern);
    int result;
    Pattern *face = FcFontMatch(NULL, pattern, &result);
    FcPatternDestroy(pattern);
    if (!face)
        return 0;
    unsigned char *name;
    int ok = FcPatternGetString(face, "family", 0, &name) == FcResultMatch
             && !strcmp((const char *)name, wanted);
    FcPatternDestroy(face);
    return ok;
}

int main(void) {
    if (FcGetVersion() != 21701 || !FcInit())
        return 1;
    const FontSet *system = FcConfigGetFonts(NULL, FcSetSystem);
    if (!system || system->count != 3)
        return 2;
    const char *families[] = {"serif", "sans-serif", "system-ui", "ui-sans-serif", "ui-serif",
                              "ui-rounded", "cursive", "fantasy", "math", "emoji", "unknown", ""};
    for (size_t i = 0; i < sizeof(families) / sizeof(*families); ++i)
        if (!matches(families[i], "DejaVu Sans"))
            return 3;
    if (!matches("monospace", "DejaVu Sans Mono") || !matches("ui-monospace", "DejaVu Sans Mono"))
        return 4;
    return 0;
}
