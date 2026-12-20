# install_manager and the app catalog

The application installer handles asset versions, downloads, staging
and removal. The [application inventory](index.md) distinguishes
installed browser and SDK images from directories left by older apps.
The local catalog records a version, source, size, digest and, for
some assets, whether activation needs a reboot.

## What we observed

The release contains a download client, a JSON parser and routines
for install, stage and uninstall. The browser images inspected had
a version header before their filesystem. Strings also describe
reporting of build and device details. This establishes a capability.
We did not measure whether any particular report was sent.

## Why the comparison keeps the installer unchanged

Updates can replace an app or change what an app launches. Record
the image versions alongside a test. If either side changes, compare
again from the same saved starting point. The [Settings and launcher
work](../reproduce.md) used two individual system files. Neither
requires a replacement app image.
