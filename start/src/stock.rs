// SPDX-License-Identifier: GPL-2.0-or-later
//! The files of the original that `clean` keeps for two extras: Streaming Apps, which is the TV's
//! own browser and Cobalt for YouTube, and Google's Cast receiver. Protected films need the sealed part of the chip, and
//! only these programs reach it. Nobody could bring them back to a TV that deleted them.
//!
//! These are names only. None of the files is in Lumo or its downloads. `clean::system` and
//! `clean::data` add them to what stays; a name that a TV does not have changes nothing.
//! What a library needs from the locked `/lib` is not here, and what Lumo's own libraries stand in
//! for is not kept. The maker's client certificate and the keys of the chip are on partitions that
//! `clean` never opens.

/// On the system partition. A link and what it leads to are both named.
pub const SYSTEM: &[&str] = &[
    // The browser says which firmware this is.
    "build.prop",
    // Google's receiver, whole and as Google shipped it.
    "chrome",
    // Graphics: the driver of the chip and the names it is loaded under. Browser and receiver.
    "lib/libMali.so",
    "lib/libEGL.so",
    "lib/libEGL.so.1",
    "lib/libEGL.so.1.4",
    "lib/libGLESv1_CM.so",
    "lib/libGLESv1_CM.so.1",
    "lib/libGLESv1_CM.so.1.1",
    "lib/libGLESv2.so",
    "lib/libGLESv2.so.2",
    "lib/libGLESv2.so.2.0",
    // NSS, the encryption and certificates of both browsers.
    "lib/libfreebl3.so",
    "lib/libfreeblpriv3.so",
    "lib/libnspr4.so",
    "lib/libnss3.so",
    "lib/libnssckbi.so",
    "lib/libnssutil3.so",
    "lib/libplc4.so",
    "lib/libplds4.so",
    "lib/libsoftokn3.so",
    "lib/libsqlite3.so",
    // Protected films, both: Widevine and PlayReady with the way to the sealed part of the chip.
    "lib/liboemcrypto_libtee.so",
    "lib/libplayready2tee.so",
    "lib/libarmorgate.so",
    "lib/libarmorutil.so",
    "lib/libgbus.so",
    "lib/libllad.so",
    "lib/librmchannel.so",
    "misc/xtask/xtask_playready.aload",
    "misc/xtask/xtask_widevine.aload",
    // Netflix's own program for the sealed part, see webcrypto/. Its libraries are among those below.
    "misc/xtask/xtask_webcrypto_NativeNf.aload",
    // Google's receiver: its ways into the sealed part of the chip.
    "lib/libcast_widevine_ce_cdm.so",
    "lib/libcast_auth.so",
    "lib/libteewebcrypto.so",
    "lib/libCPUComm.so",
    "lib/libUtility.so",
    "misc/xtask/xtask_cast_auth.aload",
    "misc/xtask/xtask_webcrypto.aload",
    "oem_cast_shlib/libcast_cryptokeys_1.0.so",
    "oem_cast_shlib/libcast_oemcrypto.so",
    "oem_cast_shlib/libcast_playready.so",
    "oem_cast_shlib/libcast_playready_sdk.so",
    "oem_cast_shlib/libcast_widevine_ce_cdm.so",
    // Google's receiver: sound, settings, measurements and the network daemon's client.
    "lib/libasound.so",
    "lib/libcutils.so",
    "lib/libmetrics.so",
    "lib/libwpa_client.so",
];

/// On the data partition: the browser and Cobalt, each one image with its version beside it, and the
/// maker's list with the addresses of the streaming apps, see `lumo_line::streaming`.
pub const DATA: &[&str] = &[
    "Demo/apps/conjure.sx7.img",
    "Demo/apps/conjure.sx7.img.ver",
    "apps/cobalt/cobalt.63bebd137ba35cb6ee80fbae39fee9d4bc29e218.img",
    "apps/cobalt/cobalt.63bebd137ba35cb6ee80fbae39fee9d4bc29e218.ver",
    "tv/save/sc-config.json",
];
