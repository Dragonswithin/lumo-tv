#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Check receiver compatibility before a Web build and receiver identity after it."""
import argparse
from hashlib import file_digest, sha256
import os
from pathlib import Path, PurePosixPath
import re
import tarfile
from tempfile import TemporaryDirectory
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "start"))
import release
sys.path.insert(0, str(Path(__file__).resolve().parent))
from install import verified_engine, upgrade_pair


LAUNCHER = "tree/bin/lumo-cast"
PRODUCTS = (LAUNCHER, "tree/bin/libcast_lumo.so", "tree/etc/licenses/FFmpeg-LICENSE")
SOURCES = (
    ("cast/Cargo.toml", "cast/Cargo.lock", "cast/build.rs", "cast/codec.c", "cast/src"),
    ("base/src/media.rs", "base/src/media", "base/src/sound.rs", "base/src/sound",
     "base/src/wiring.rs", "base/src/worker.rs", "base/src/parts.rs",
     "line/src/cast.rs", "line/src/cast"),
)

# Each complete set of Lumo products selects exactly one pair of source
# fingerprints. Video credits changed the receiver's private protocol and
# line/src/cast together, even though the existing base binary stayed on TV.
FFMPEG_NOTICE = "246041b6ecf9bc32d718a62c57877c78b5eb397b6467e74ed7ae2626ab189c30"
CREDIT_LIBRARY = "bae5d9e0fe45fe0903d2d91a0d31ec74f340fcb76bfc206734c0f40dd052c38a"
CREDIT_WORKER = "54caf323506a3e2d941f5ccefe9a87b6073175dd4c535c0c9d38315a808d2596"
# The handover releases used two builds for the receiver and picture worker.
# The only permitted runtime combinations are the complete pairs checked in
# the guest. A new worker built from source must still match SOURCES below.
STEADY = ("7969c04f17f1fcccdc8cc9691a67fe43c9aaf3d42c1b29f5ff50e4fb855ecfac",
          "6689ec898428bf90238d0dd018a6a4e16616992b8e9a5b301708b6f53a5fb767", FFMPEG_NOTICE)
ONE_TREE = ("53771e262ee1328deca163b6cd79aad23d3dbdc1230920ddf99ac21b8371709f",
            "01627922322628c10218fa52957e7b8a2aa1cf77215713fa7191d70ffa60bb4a", FFMPEG_NOTICE)
PICTURE = ("aa35e304d055d8d448f054514cbf88a8208b5827dba238b5898d553ecea80285",
           "fb52c5cb94f00c60b5c9029752c02a4134292c6f33f026fb6ebbfa9fae446e9f", FFMPEG_NOTICE)
OVERLAY = ("d19cf227ae6a9ba86de4728c5382034935eb0ad75ead13811c784b3db9db230f", *PICTURE[1:])
SLOT = ("0990c0688cf961160ff754f1fc69a8480483c7fc3b10ec83d98e032b55681fcf", *PICTURE[1:])
SCAN = ("8bfe1a673eea25482581345c7771ac9a0614695d97e10b4a46398f9d7855fbe5", *PICTURE[1:])
BUFFER = ("81fcde4fc6422a5c091856187a211c40173257e3b0740bca702e99352f5e9563", *PICTURE[1:])
FILM_DELAY = "f8ad5fb74be6755d7c1d8abdcc88dd19bd65e271b960ee75239d46bddb82f17c"
SETTINGS = ("fe44520e73ac7f09d7ff9f8f7da26a10e51c9504001351e540cbd76a871a74f5", *PICTURE[1:])
CHILD = ("9321e7f81ca2ca32008c2446ee2c7ba8a187821f4515cfc2019e0daa99bf9b65", *PICTURE[1:])
PRIVATE_FILES = ("f7005ebb20d5dd18926165697828e6c3cc9268a86b185bd822643cdb5304b058", *PICTURE[1:])
STRIPS = ("0251777465757488524f793cc2d1fd2fd6834eac1d98c03b2de91829da39d5cd", *PICTURE[1:])
ROWS = ("60ae0ae4051f43850c3b15eea941bbff1fbd7016f7428a384f5c4f24f2cdb4d1", *PICTURE[1:])
HOLDER = ("7a401c9deb686548ce505872ddef7511ef5b9dcb49676ad73748135da110d56f", *PICTURE[1:])
# A launcher update can reuse an installed worker. Each
# worker names the complete receiver triples exercised with it. Never
# combine individually allowed executables from different trials.
# On later releases the launcher, library and notice stayed identical.
# Pair each Base binary with its own reviewed media worker sources.
SLOT_WORKERS = {
    # b131417b79dc, d785ae3bc2e2, e80ea572e979 and 82755e92e9b3.
    "ee1e86cfb9d731917520615bbf48b979b3169dba4c902d0865ccaa463abdc23a":
        "d5f514ef2ee8c7cc998230069d4e6511167375cc2df91b9d502bf0a72487c383",
    "616e3c68be286d0cbafc01cd56b35fdabd41ccd90dcda97409df4a93c09d7322":
        "82f4868e5a425f4ddc37676ad7b7e530ce99005597ddb13646984108df9c5108",
    "b8dc5689c10febbbd257f354eb99d863032c7f31cd6a0ffae5c89864009837e0":
        "21f0e776fa233b0fa10d4fd5be95ee3a4f64e6d1c1758e388c8c6d2cc3c05121",
    "173bc725428bdc639b2e0b6d31d1be47382070a8283781a29b41ad40fadc8b57":
        "d7c9e6d6ab01f888cc86982619b1cf2786633e843f2c9bc8618e964f73bafebb",
    # 01ecbbb7c7fa.
    "55097905c2860bd04657f70459cfeb0d883a2ec318232a92ccf3b4496d555f17":
        "720c7c11df2a811db63c0674ca271a3603c0881c88a28e1604e23040d48ee0bd",
    # a6404f418535.
    FILM_DELAY:
        "691d3ba12ab2c8e6e28c6d1c3552d29c67576f3f8490ba46d8524000a42acf3a",
}
# Menu builds keep the media worker in HOLDER. Only this receiver
# was installed with them. Keep the earlier launchers out.
MENU_BASES = (
    "4aaf31aa9b2ef316fdcaae58d5d094e5f3cd376f323a66b05d792c5cf41b7539",  # 32d1c719f9fd
    "70d94e7e1e1c30197e89f24cfd6a706a6952f63eba002956aa01ca4ade025448",  # d5688b4a5a4b
    "ce9152eb7eda437b1ccf7aec85ad92ee5bdd970a677578ccfa530f86f2e50f74",  # 6bf2b566190d
    "094bf409e260f607da377c83268c2ceac51a85e76f44df39d1d2d3f0913a3a9b",  # 9671461423d9
    "e55756780b303e53f185fc9d3f7c065f56835dc49c318234eb2eae279bf8ca76",  # f7fe216d3e6b
)
HOLDER_WORKERS = {
    **dict.fromkeys(MENU_BASES, SLOT_WORKERS[FILM_DELAY]),
    # 18f13623a27a.
    "0007adb47b85eef06d5ebc1a9724bc6c6a572a9a6f1518579777fc513fa9f04e":
        "980cfd9325c914a06b5167a0ddba04e5fa9796a81ffd96907923cbf957606860",
}
# Terminal errors between Cast and Base are understood in both
# directions only by these complete builds.
REJECTION = ("ff7f24973d307bdfa09887cd519b55a686ef021bc7a486d0fa2dc23a1b11e5b5",
             "334f75d8d9c969547caa0e28ec07b74bb492ceaea6b505bb2c573d55f08e1792", FFMPEG_NOTICE)
# The launcher can share a display exchange between controls and video.
# Only the receiver library and the licence stay the same.
TOGETHER = ("c893c11abdac0d8a57cdc555f2975d8cdfd742abad9cee1d67e3f0c810007ef5", *REJECTION[1:])
# The draw-time breakdown changes only the launcher. Its first
# qualified pair uses the same Base as the Player Resume update.
DRAW_COUNTS = ("027c84f745c744763b70535fbd93eaa33c1bddbd3f5e48c0505b01d4a05847d5", *TOGETHER[1:])
# Seek receipts and supervisor cleanup were checked together.
SEEK_AUDIO = ("c1dd378ad3638239934099378813954d28294764dfa53958eec2a015df556c80",
              "b53f96195fa8b99118a624c4b0edfff80854356a10e945347eaee5f20a692e94", FFMPEG_NOTICE)
# Library and launcher in the qualified Cast build with licensed audio.
LICENSED_AUDIO = ("e09cdd6761c8333ecd689133aa94e772557832dc0e5899430a835e2733778686",
                  "1606c0c0f8e9c61bc6d4037a2e1c37ec05434eb2d72b7e8e5f59de6f4daa1617", FFMPEG_NOTICE)
SEEK_BASE = "fc3318fc94ebfc28916aa1a0d7e3559fc2fa19e047985ffb2360e30c1b5c7530"
DRAW_BASE = "0b5497ebd9841d88bdd0aeec1835e155a3b628f9d91d9aff4fcc82fcd0dc6068"
TOGETHER_BASE = "7ac8818c5a2d1519c779a7aaa5d46169e748f2dbcc3b17bef4932fa8d5fed3e2"
REJECTION_BASES = (
    "67f2a5d058d307cee2eb5546bcc723457fbe2f1e04cd972c017359659c1a4591",  # 6443e396ba76
    "9924e25e74234797d3dcc056f7adb2aa631e09d0c3a018fb8a7f41f25c9f9d3a",  # 47585ba11194
    "774305c43b3faeb97ed25113038c628c9bdb9e1a5314c29670c1bbf17ff474d2",  # d2c51fd40942
)
REJECTION_WORKERS = {
    TOGETHER_BASE:  # 37d2ab71dd14
        "e32ee82bfcfa1d07731878025593d74f9129efc6e0060929f62bd36e58a0b8c5",
    "0280b2581a206d652d246088d17640a4840104e9259e37401594d15053381027":  # 522edc671aba
        "b9572bd57dac146dad4bf921a40aa98bbb28ffe7cd5e7218d675ffd67fb1e7ee",
    "80b023317ca823e459b118e1b579f6674d1b9faf4f97b6c6689c60c4083f7c19":  # 5c23f08c6c20
        "6d6ba1c046feebc97540ea5f7fd0dc633d7b51e9155d569dbcedb08e2531b4c8",
    "e87ede1b4d93b0b61631c51b0c34d928dc2a687875e3c07d02d0872bc9fe5983":  # 4d4a19428c85
        "1386853380a98664a7e4efd36e34fcc9632049a067aa8a970784aae93f194a2b",
    "5b003032ecef2b951c7d7171600318fa6843a1b9bab37430289dfedb75d7a556":  # 83b97f471aa0
        "9479ab885f58735bc94a3a01aa7a13b55378859c93369a8046fbcf9a3a5d803e",
    "a5f39f45c72c5c564fc9b0453d3ce5b82c099a26c1146f781c49d94bced1cefe":  # 2745e6b7f7c4
        "199f863a3cb11f0f845c9ddeffb968bd30a3c588a5a626614c3fe9bc6b8513e2",
    **dict.fromkeys(REJECTION_BASES, "79873a76f344e479abd10f8ff462add453faab48776aad8db79b843b5799bb73"),
}
# These Base releases were qualified with the shared redraw launcher.
TOGETHER_WORKERS = {
    # 769becf40d99.
    DRAW_BASE:
        "944065a8e04f60e1b4d47ae8bbd4aa5952a95d56a4e2fcee81d61ed88eb75627",
    # 141d1880ebd3.
    "77f162077e7f153841063722d9ed80620675e7ee2b0f468673f99815881b43e6":
        "944065a8e04f60e1b4d47ae8bbd4aa5952a95d56a4e2fcee81d61ed88eb75627",
    # 2f4561eaaa97.
    "718a4af379f88bdaf78f8b51a85594e6f1309afbe8d4dddeb3a099268be73c3f":
        "8653c9e56948bbf0a99533fed33d28fc5a87b26c2b5b3323d7f2613994888c9e",
    # 75804d37d82d.
    "564507a1112decd4bb873419bf9b62dd82ed788187cde66c893c77a2c6a231a4":
        "8653c9e56948bbf0a99533fed33d28fc5a87b26c2b5b3323d7f2613994888c9e",
    # c10389d46862.
    "cb999d7ad864a0d7a35ac44d0bda8024831ae39f434a31cb43cb4a93926f1023":
        "8653c9e56948bbf0a99533fed33d28fc5a87b26c2b5b3323d7f2613994888c9e",
    # 609c95c799f5.
    "de517b6cce4c63c897389ac979b4634682987643b489966f6679ff7eab8abc9f":
        "8653c9e56948bbf0a99533fed33d28fc5a87b26c2b5b3323d7f2613994888c9e",
    # 59cdf33af641.
    "905858f8581604e067b136539177eef66fe2f01d6ea0f01890cabd83c8984fb6":
        "f19d3fc681ad4b981ac1a362ad5cd0261c1265b054c2f3a752358ef9ec25c5ad",
    # b3e8e85e78f5.
    "caf163a537c32d371bf2feac4aeea129f64fad1cd4f1fe2a1fcc8d7bf1238495":
        "7187b337888783c8316fb0636a5d10405bd7ec71bc1794c8be752c9b340b54ee",
    # d429e9fe61ab.
    "499f2442610dd4a0be5169bcbc82f72617e795270b00faf081ebc8b77227ac18":
        "fac9867d019bd6085a64e4016c11c55cc9fe85bfd9cbef874a8552d45de7211d",
    # 995ac55aab36.
    "18ba84e7808ec14ad69c424109f76e26cf4fdb4898799c64e20e1cade9abc41b":
        "fac9867d019bd6085a64e4016c11c55cc9fe85bfd9cbef874a8552d45de7211d",
    # 42f4fbf7ed2d.
    "064a8a8ebada21ed0e8e7e77c36ec43f71dd4b0c99c7f5360449dccd22e24d62":
        "bac7c775d1567ae869531f4e4a9449e461fb928c8d75a234730174692e0dacd8",
    # e1abc12bd984.
    "23af182d315cef89441e447dc5d0812776d262f751a0947f0fb8b879d7d2351b":
        "bac7c775d1567ae869531f4e4a9449e461fb928c8d75a234730174692e0dacd8",
    # f83d9e7c7ee9.
    "6fbb3ef69350f6c3bd58c903cdfc05842b8be7dbddde2960c24b60bcbf070804":
        "da6449dc23ecbfe3b1fe17be4f20fb26524ab77c662998c09484bc8f4113d790",
    # b07ca8829d2a.
    "f8cf8c712ad9561662e88bdd303655daab58f3004c281d8ca49b54a837d2b6c5":
        "91fa79349bb7d8ad8098258db3c15fa39047f0be9b1eca8b94d68c915715ec72",
    # cfc8ad4f0a30.
    "1ba59b87371fb5175d5e92856a5333c2b6db82e2e5be17948160796808ad690e":
        "68c6c2177f7c14caf8bfc0a4babe989026a5be73952bc6fed14c0a2138d82e68",
    # 0fff12f4f319.
    "a7912580e2623cfd4e3110bd886c5457686a95d1d7108e860afc5a41f40ce7a2":
        "9a13aa2a0797ee5e1189213e67c6ab297723409a814ba14744f95f7bfb173794",
    # 9f084d6f34dd.
    "a45baa4c6126a3a82866445cd3d3b2aba54c7b10cde6dafd1680c240e8104e61":
        "b267ab3e113f3e0b1a91fabb97c5605d3603cad45eae147402aeebd81029139d",
    # 4e0deb36c77b.
    "928444b93178be52a6fe26117ef801899f418eaffe968cc78c552df7b7503fa3":
        "0f92bc3615aa258a5d7c21904a8bc8873ca30241e11a4c9a830dbf2ae35dc1e5",
    # 90906a0ca064.
    "f713ebf3069ef21d29d41202ddcd6049fcf303c3be8cf9183d1aa89c5a6fe005":
        "40bf63c99a6ea911997099473e6e79522e86559642e4f9eb0ac0d5f18f796ea0",
    # 7d82fd6c703e.
    "7da5c25693fb8d8513af422bcfd8370ddf71355d9e4ef8d4f205fea14575d291":
        "73832e84d636e654f4c83ad246ad7d64ec743abe88fef113ba3d6d060212a572",
    # c58959836964.
    "b242ef6d25fca9d47356c90583d5b056d1f15481c0ebbe64e33aed8d1723048c":
        "95bb91ba8751b7a7ffce234c7f75b97e4c61025166526775c492ab4eb4dd310a",
}
# Newer Base builds checked with the draw counts launcher.
# Even when a change only touched tests, bind the exact source snapshot.
DRAW_WORKERS = {
    # 4736a8cc1c27, Player artwork, album and book pages.
    "853ca53bd4a9cf3b5e194c7cc6d121ac39e15850acbe0006208e46e0febc2128":
        "920794a660f9dfcc1745418016177f466dae69382e60d143e433e5581e2e0dde",
    # b0bacd3bd9fa, named consoles and computers, Better Picture menu.
    SEEK_BASE:
        "920794a660f9dfcc1745418016177f466dae69382e60d143e433e5581e2e0dde",
}
# Later Base builds qualified with the seek-aware Cast pair.
SEEK_WORKERS = {
    # 1a317410c77a, Set Up a Phone and audio-only delay selection.
    "e3ab7402507bd1600ad219a4b197afaf62deaf3407bae6144e6072c486f04422":
        "e4efe5f7ac03486884f3fe7aa33742a2d606466f0beb0729a91ed0e0b6293aa4",
    # 6aa07bd81664, persistent HDMI format guard on return from Player.
    "3e51bde8eb1f8cdeabb6d6356d5e374dd56e2584b8c2824cfa588f339640f8e3":
        "34d009d78c68c64c46d3cb278e1588fdc262a4fc7ac32d5cb07633700bcc9580",
    # 6c2cc6636c3c, confirm a visible Jellyfin address in Player.
    "a56775bcc406fc58792e954ba90a1833b5852448498450664655691c2e53ddd3":
        "34d009d78c68c64c46d3cb278e1588fdc262a4fc7ac32d5cb07633700bcc9580",
}
# The first three ARM packages share their media sources. Keep each
# Base executable separate, excluding builds with extra AVC timing.
LICENSED_WORKER = "da2ebebdeec5302811e96fe8318f10488e4fc70a23459d354d4350d018386331"
LICENSED_WORKERS = {
    # bf8762814b4a, Player can review the configured address.
    "cfd1b212eb62ce2082be42ae42051b0504be614fd8acddebc1121d592596ff0c": LICENSED_WORKER,
    # 92df3b35e5df, first Settings slide.
    "e47c7640c4cf211edebc7b34f6a6a7ab1d4cea947136374baddb040734099bc2": LICENSED_WORKER,
    # 41dabb806673, preparing the next small driver write.
    "bcef10d115c6073b2126055eaf1e769b5ac6185ab85f2db70de8ba45ae6be346": LICENSED_WORKER,
    # 8f89b7892d3d, Player now uses the same AVC limits as the header reader.
    "0d421fa7849648a858eb3fc959aec2757769765c798a61700de3b804f3a2f4ea":
        "cfaa281c47dfdf375e3b7413d83544381b9bb67e28654522074079cc11ada590",
    # 95079e2568e0, VP9 display handoffs after seeking.
    "5cbf1d4b11e35f6845ce7712062b205b1e365ad4c9809642df281ad2aeccbc46":
        "6a38ef5e249b620f31e12265f22e68650a511684d13ac0a85c1be94127606c5f",
    # d3581bef086b, Unique final VP9 timestamp with one picture waiting.
    "6c2a7427df3c6f57371f7a7251b79054885b11626c0f0818b2e78a9970c7f774":
        "c0fa0b525a953f52655fa96b61bfb2e5c00658e15e494866b275376e056f3d7c",
    # 2f897d4258f1, Local Quick Connect and photo status.
    "c42673bb1c544a0c0fce21b6169e33ab77950cfc2b2c3870bed738a136627949":
        "c0fa0b525a953f52655fa96b61bfb2e5c00658e15e494866b275376e056f3d7c",
    # 6ee0ad6602b4, Source selection and library galleries.
    "4df81df44e2457de0c7602619752a932c31a03f11fe8a4ae8560c21d33a8492a":
        "c0fa0b525a953f52655fa96b61bfb2e5c00658e15e494866b275376e056f3d7c",
    # d5470c83c14f, read-only USB source and isolated final VP9 handoff.
    "fd90698bf27b101a86b07b76daea2aa3fb1d4e0b3ab560bf066f3501be4130cc":
        "b50be14f257a01799f5ab81d1aa3e5673a86db375e8303e1ec6c44424c30fde9",
    # 9ac5c264bc1b, updates that confirm themselves after a day of use.
    "4ccd7ef014b82c063e20746be2e7f7e2a1aaf000ac470024141dd68dd7ffa0ef":
        "671d06357c3a0b0d943c004b63e9b76225c20a3507d787ea2c64c0600669d2b5",
    # 2bed783b341e, the pairing build. Its Base also helps a device that sends nothing.
    "856e0b7030071bc1adb73adcee799719f660edcb9ca9eb3baaa005945fe99a12":
        "0a91af776e06a729f59abbcf0036d1297a49bf4c40e89fbe8f5b55e4955645a5",
    # def49b8095b7. Its Base can also have the graphics chip turn an upright film.
    "8b2dcc42db2ce4f334093b0bf4dfcbbe4255e5cefbb42cd7e95e20d3508bcc37":
        "b13ecb5b534ccfe36fdcf06148b54ccb5d337b3ea0a294da83c8c588c6723f58",
    # da87d665e288. Its Base also says when a cast film shows no picture.
    "153377c2304681f5820eea671a66d41a1a1685232bdaca104d6643a1f47fea7f":
        "0227da462897e8d04a6b2fe05074d62e73ddcc95203a60644b66a914e208acb8",
    # 9aa2726e6e5c. Its Base goes by the coded size of a film and not by its shape.
    "0bb08a19c83d1b3c9b8999a83a856c288a62902efb3a9ce9328e2e14cfe2412c":
        "4f2ef66f451e874db360c56432a39a6f789b37254a373f5878e410da40d3d4b1",
    # 39fe327d0157, a pause no longer ends a film with a very high bitrate.
    "1c860591ef2fe18388334fd1a164acff181012230444907c604f11f22cf4b992":
        "d18252c980520dfdc99510ea3d12a28284a71d31b055d9f27b47883cf36ed21d",
    # c7db3b347bfb, web apps get ready when Hub opens.
    "87aa694a72c834cc120b0235f3a6198ff25ba73c0c00cb34d184fbb60693ebc0":
        "d18252c980520dfdc99510ea3d12a28284a71d31b055d9f27b47883cf36ed21d",
    # b3b4855222ae, streaming apps in the TV's own browser.
    "92278996d1c428b2edee277f3166f0e0947e31992d30b3a4f0175e7296e1200a":
        "0624d8170401febd49a64856f92db51bf0aae061fb8dac8e7d58b5f91bfcc20c",
    # 0941c4bf5fe8, a page for the streaming apps, YouTube, and Info in Player.
    "0b2c7ba66cf8db77219b543ee138e240d443d3906e845b1ff7f9967eb6ef33ae":
        "0e9e7053393c20f6886aacc6e894aaa190d9936adbda3fd321e4bab5e716f404",
    # 2f38f24bd713, a phone goes from one streaming app to another.
    "9308ad42706b1d2978a5820fca3bd5e5527ce89e9042310d1796f831103b4f5b":
        "58a2b1fba1255d29c92c3bb988d03e91ea51c69c6f2c49d4eb37e06e9306d0d6",
    # 4a6ae3f56fa0, films with sound in the browser, Netflix and a new Web Engine.
    "5d7084015c7c3955a236469834ac646224cef1375932a1fcdbcbfa2ed11e293a":
        "bcd40020a99fbb41dc6eed17f2eff4c888aebd6a108a9e78a14469c702445c38",
    # c2598d0851e8, films with PlayReady's keys.
    "25268ccc792f0f889637ff13a6fe980e550bbc1767b20c633beaceade5422438":
        "e5620d773ec40c421682d6d101ab8c6f0f6d37578c9d5aa0c1f55c9db799db3a",
    # 9c61df31690f, services that play as soon as they are open.
    "53fa42ad19557eb7153b5c80106bcedcb0a5eb5f6152620262b6b7c808fbcb05":
        "ce067bef9be5587605920e85f9ad8ac3c8263692d28fa8db4e030fa74a972beb",
    # 97cd415e6e64, the TV's time zone for the pages of apps.
    "b8546b8b84b2ac9ef3f46924c90cf36ad54082db8e1dc092c22e265a959dd8bf":
        "ce067bef9be5587605920e85f9ad8ac3c8263692d28fa8db4e030fa74a972beb",
    # 9a8113f3b03d, a film's clock that waits for the decoder after a stop.
    "6008f095c05bbb5d04a2e5152cd65720c9b4d95ff1f952143123ed88709ddf8b":
        "135806a6c436729fb9f7e73fd1adee2854af95596c0e80fe0e3bc1e209a12305",
    # cd0040204c92, which reads "device" in the list of the streaming apps.
    "e863149c35c8eccb1da81191938640d138a9bb62d8b67efc20bee0a73591234d":
        "135806a6c436729fb9f7e73fd1adee2854af95596c0e80fe0e3bc1e209a12305",
}
MEDIA_SOURCES = {**SLOT_WORKERS, **HOLDER_WORKERS, **REJECTION_WORKERS, **TOGETHER_WORKERS,
                 **DRAW_WORKERS, **SEEK_WORKERS, **LICENSED_WORKERS}
WORKERS = {
    **dict.fromkeys(REJECTION_WORKERS, (REJECTION,)),
    TOGETHER_BASE: (REJECTION, TOGETHER),
    **dict.fromkeys(TOGETHER_WORKERS, (TOGETHER,)),
    DRAW_BASE: (TOGETHER, DRAW_COUNTS),
    **dict.fromkeys(DRAW_WORKERS, (DRAW_COUNTS,)),
    SEEK_BASE: (DRAW_COUNTS, SEEK_AUDIO),
    **dict.fromkeys(SEEK_WORKERS, (SEEK_AUDIO,)),
    **dict.fromkeys(LICENSED_WORKERS, (LICENSED_AUDIO,)),
    **dict.fromkeys(HOLDER_WORKERS, (HOLDER,)),
    **dict.fromkeys(SLOT_WORKERS, (SLOT,)),
    FILM_DELAY: (SLOT, SETTINGS, CHILD, PRIVATE_FILES, STRIPS, ROWS, HOLDER),
    "8643e9b4c2a1050b921ada49cecaa6b658b5033172cd39ce6811b95305e54d7c": (STEADY,),
    "db0d96deffd1cba4df6f60969b5f25602b37958c940c12067d709e15fadc1cca": (ONE_TREE,),
    "03a3d4e38b53ecf542b5ed2a7cce98adf647595983d82395769158e8de5e0822": (PICTURE,),
    "f19745fb84dd126417f033462e75a00542ee16393bef4b1abc6b2d5947038313": (PICTURE,),
    "c28a9b9c50f98e5fea25974b55c4a55caf36a7dfce97fa19e09bcbc2ec7a81fc": (PICTURE, OVERLAY, BUFFER, SCAN, SLOT),
}
RECEIVERS = {
    LICENSED_AUDIO: ("40a6ef8d3f3a7378142291a42fe967cc128000e82e27594a3a00cb0610d4b0c7",
                     LICENSED_WORKER),
    # 52b9ec5eabc8.
    TOGETHER: ("e06fb28be13dbaa47374e5066d25b01a9fb1620913e016f9d97305a6d177593f",
              MEDIA_SOURCES[TOGETHER_BASE]),
    # ac6a257751e1.
    SEEK_AUDIO: ("fae6564a94cc5dad814aab233aa51c0f8e0528e34e974d87954698a2fb1ba372",
                 MEDIA_SOURCES[SEEK_BASE]),
    # 87f0b7261b15.
    DRAW_COUNTS: ("3a3edfc49f372394a559c484e61033c43fad433ef9616405db3865c150e5d5d4",
                  MEDIA_SOURCES[DRAW_BASE]),
    REJECTION: ("1f2081475ac87b5951c3a397fcbe7adb365e720a7a155bfc872d8baf13480306",
                "79873a76f344e479abd10f8ff462add453faab48776aad8db79b843b5799bb73"),
    # e3db24a5ee8b.
    SETTINGS: ("42ba02826b0980da02613d641ae51fb63d39b016e817f2127d5c2dd2daa6aa42",
               SLOT_WORKERS[FILM_DELAY]),
    # da453b02d206.
    CHILD: ("d9b45d82dd48fd84a8dd43ab283ccf2f7455bcb6deb5af37f3ab476c6f42a346",
            SLOT_WORKERS[FILM_DELAY]),
    # 00d2c3286dea.
    PRIVATE_FILES: ("e03e72b5d456301604e7d968da4cb1bd067a59889f0c8236984e1418f71b08dc",
                    SLOT_WORKERS[FILM_DELAY]),
    # 141ab36ab65a.
    STRIPS: ("1ea20a9cb95f40690cbc0ea27a866c9ffad9dc5f93aeebed4ca874cc8cb7c66c",
             SLOT_WORKERS[FILM_DELAY]),
    # f1c67cfe5df1.
    ROWS: ("e63bd78f0871860b7a8a3fb85ac3c071e3bf059985060e02122706f2549ab52c",
           SLOT_WORKERS[FILM_DELAY]),
    # e426b4ce4e45.
    HOLDER: ("e63bd78f0871860b7a8a3fb85ac3c071e3bf059985060e02122706f2549ab52c",
             SLOT_WORKERS[FILM_DELAY]),
    STEADY: ("1eba51dde6be809b7d529e3ffdfba89c34decd7cb2742c7cfd52c3352b492c69",
             "520843ddbf95e0edbd881e7aa48561f9156a2f3aee5f7f36fc4654f9a871997b"),
    ONE_TREE: ("8a4ab33d118895a9c2f26c89cd4fb4113d81af2f69855dd2e58c8b6f8c439074",
               "7edfdaf8d59c82ffe0473bd11c4cbb9ec84fcc7ac7800b5c7d16605abcba6c8c"),
    PICTURE: ("1eec7e90dde773aa9746219061b4d0dc9cda07792e60be74b15ca9baec9afaab",
              "3710cddf4ea0dcf64cf63d64a89dabdf4f152a9c0cd016d1a8acee3bb7e933bd"),
    # 7b665e1382ce. The launcher includes its renderer. The imported
    # library still uses the same protocol as the final-picture worker.
    OVERLAY: ("b53fc1196501d58c85711425df56618edc5a69930238c7302eda95e4f2cf5092",
              "1b591fe10dbe22733b75841c218092dda48f7e961f27aedbf3d6468a61c04139"),
    # a28f4c3539f7. The browser can hold adjacent 4K segments.
    BUFFER: ("bd12b037d55b36368d70b43b059a37dc66ade8fb317c2b1aef7d9a4f1364d587",
             "1b591fe10dbe22733b75841c218092dda48f7e961f27aedbf3d6468a61c04139"),
    # d19c101b0936. Single pass over the current and previous overlay.
    SCAN: ("fcc0abe591411270a2842596a2f9f394877d8511085b682025d713715f4f6f3c",
             "1b591fe10dbe22733b75841c218092dda48f7e961f27aedbf3d6468a61c04139"),
    # 912e792d46c0. Read-only shared page slot.
    SLOT: ("958a9a331d129350565c1bfea06e492e8cd32f64ad21e78050cf6580e179e43a",
             "1b591fe10dbe22733b75841c218092dda48f7e961f27aedbf3d6468a61c04139"),
    # 5846a6dcace8, controls worker
    ("decedcab786679b57325cc56898827528833f4bfa97d7543f06f938f926ca6fa",
     "1d205b5e007da494f85f42c68231b00f263f5fa7b95a44312f446ea669efef5f",
     FFMPEG_NOTICE): (
        "19bbd9b91f1a7feae22689ba33781f9e80f9a6001e158eebaf169260de650c5f",
        "49e85780b390ea10d346c53184b4ae915853cafa3c00fb87f5bfff1356de03ea"),
    # fcdfe79587ee, video credits
    ("dd8a47f2372e05f99d29a3a631a2a88724f9b79423b81de3378a8e4fab5cd2aa",
     CREDIT_LIBRARY, FFMPEG_NOTICE): (
        "a36083ac88a0f7d1c1a16025300faaabf747a74e7afa5c1c763df39d4ecf055e",
        CREDIT_WORKER),
    # 1c246e3aa8d1 shares picture memory. Only the launcher changed.
    ("44b0f1149a52769d5dc9db95161cf4818decc22867f6c858e80544d15055f162",
     CREDIT_LIBRARY, FFMPEG_NOTICE): (
        "80da122316107af6d87cdad3cb3303b3a0b728352bfdba8af6e4d91d826f7e31",
        CREDIT_WORKER),
}


def receiver(archive):
    names = {PurePosixPath(name).name for name in PRODUCTS}
    found = {}
    with (release.checked_file(archive, release.MAX_RELEASE) as source,
          tarfile.open(fileobj=source, mode="r:") as saved):
        for member in saved:
            name = member.name
            if PurePosixPath(name).name not in names:
                continue
            if (name not in PRODUCTS or name in found or not member.isfile() or member.size < 1
                    or member.mode != (0o755 if name == LAUNCHER else 0o644)):
                raise SystemExit("Invalid or withdrawn Cast player in release archive.")
            with saved.extractfile(member) as stream:
                found[name] = file_digest(stream, "sha256").hexdigest()
    products = tuple(found.get(name) for name in PRODUCTS)
    if products in RECEIVERS or (found.keys() == {LAUNCHER}
                                 and all(products[0] != key[0] for key in RECEIVERS)):
        return products
    raise SystemExit("Incomplete, mixed or withdrawn Cast player. Use a verified receiver release.")


def fingerprint(root, parts):
    # Include file names and fixed-length content digests. Sort each
    # module's descendants so an added or missing Rust file also fails.
    digest = sha256()
    for part in parts:
        path = root / part
        if path.is_dir():
            inputs = list(path.rglob("*.rs"))
            if part == "line/src/cast":
                # Compiled into the AVC sequence reader with include!.
                # Older releases predate that reader and have no table.
                limits = path / "h264/limits.json"
                if limits.exists() or limits.is_symlink():
                    inputs.append(limits)
        else:
            inputs = [path]
        for source in sorted(inputs):
            if not source.is_file() or source.resolve(strict=True) != source:
                raise SystemExit("Use regular files for the receiver sources.")
            digest.update(str(source.relative_to(root)).encode() + b"\0" + sha256(source.read_bytes()).digest())
    return digest.hexdigest()


def check(root, saved, rebuilt=None):
    files = receiver(saved)
    if files in RECEIVERS:
        required = (("base/src/lib.rs", "mod media;"), ("line/src/lib.rs", "pub mod cast;"),
                    ("base/src/main.rs", "worker::report_media_delay(now);"))
        expected = RECEIVERS[files]
        if (files in (REJECTION, TOGETHER, DRAW_COUNTS, SEEK_AUDIO, LICENSED_AUDIO)
                or files in WORKERS[FILM_DELAY]):
            info, _ = release.inventory(saved)
            base = info["components"]["bin/lumo-base"]
            if files not in WORKERS.get(base, ()):
                raise SystemExit("Unverified Base and Cast combination.")
            expected = expected[0], MEDIA_SOURCES.get(base, expected[1])
        if (any(text not in map(str.strip, (root / name).read_text().splitlines()) for name, text in required)
                or tuple(fingerprint(root, parts) for parts in SOURCES) != expected):
            raise SystemExit("Use the matching software receiver and base media worker sources.")
    else:
        # A pre-bridge archive must stay paired with a pre-bridge worker.
        for name in ("base/src/lib.rs", "base/src/worker.rs"):
            if re.search(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+media\b|crate::media::|Job::Media\b",
                         (root / name).read_text(), re.MULTILINE):
                raise SystemExit("Use a matching Web-only source snapshot without Cast media changes.")
    if rebuilt is not None and receiver(rebuilt) != files:
        raise SystemExit("Web build changed the saved Cast receiver.")


def runtime(saved, rebuilt=None):
    """No Base code is compiled. Check the actual programs and their pairing."""
    info, files = release.inventory(saved)
    products = info["components"]
    player = tuple(products.get(k.removeprefix("tree/")) for k in PRODUCTS)
    if player not in WORKERS.get(products.get("bin/lumo-base"), ()):
        raise ValueError("unverified Base and Cast combination")
    header = release.active_engine(files.get("bin/lumo-web", b""))
    if not header:
        raise ValueError("no verified current Web Engine in the saved controller")
    if rebuilt is not None:
        _, changed = release.inventory(rebuilt)
        different = {k for k in files.keys() | changed.keys() if files.get(k) != changed.get(k)}
        if different != {"bin/lumo-web", "etc/version"}:
            raise ValueError("a runtime update may only replace the Web controller")
        if not release.active_engine(changed["bin/lumo-web"]):
            raise ValueError("missing receipt in the replacement controller")
    return header


def previous_engine(saved, header, requested=None, releases=None, *, reference=False):
    """Only a full, verified bundle with the controller's current index qualifies."""
    if requested is not None:
        if not requested.is_absolute() or requested.name != "engine.json":
            raise ValueError("expected an absolute previous engine.json path")
        candidates = [requested]
    else:
        if releases is None:
            home = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share"))
            releases = home / "lumo-tv/releases"
        candidates = [saved.with_name("engine.json"), *sorted(releases.glob("*/engine.json"))]
    for path in candidates:
        try:
            if (release.read(path, 192 << 10, reference=reference) == header
                    and verified_engine(path.parent, reference=reference)[1] == header):
                return path
        except (OSError, ValueError, TypeError):
            if requested is not None:
                raise
    raise ValueError("supply the verified previous Web Engine folder matching the installed controller")


RETURN = b"Lumo Web return 1\0"


def return_receipt(controller):
    # Adopt the existing engine only on the first build with this feature.
    # Thereafter preserve that choice independently of the previous engine.
    if RETURN in controller:
        return release.engine_record(controller, RETURN)
    return release.active_engine(controller)


def controller_files(saved, folder):
    """Build just lumo-web using the receipts carried by the installed program."""
    active = runtime(saved)
    _, files = release.inventory(saved)
    fixed = return_receipt(files["bin/lumo-web"])
    for name, raw in (("engine.json", active), ("return-engine.json", fixed)):
        with (folder / name).open("xb") as out:
            out.write(raw)


def check_controller(saved, rebuilt):
    """The only allowed change is a new controller for the same engine."""
    active = runtime(saved, rebuilt)
    _, original = release.inventory(saved)
    _, changed = release.inventory(rebuilt)
    controller = changed["bin/lumo-web"]
    if release.active_engine(controller) != active:
        raise ValueError("the controller changed the active Web receipt")
    if release.engine_record(controller, RETURN) != return_receipt(original["bin/lumo-web"]):
        raise ValueError("the controller changed the fixed Web receipt")


def prepare(saved, target, *, runtime_only=True, save_return=None):
    if runtime_only:
        active = runtime(saved)
    else:
        check(Path(__file__).resolve().parents[1], saved)
        active = release.active_engine(release.inventory(saved)[1].get("bin/lumo-web", b""))
    override = os.environ.get("LUMO_WEB_PREVIOUS_RECEIPT")
    _, raw = verified_engine(target)
    if save_return is not None:
        controller = release.inventory(saved)[1].get("bin/lumo-web", b"")
        with save_return.open("xb") as out:
            out.write(return_receipt(controller) or raw)
    if active is None:
        if override is not None:
            raise ValueError("no previous Web controller in the starting release")
        return None
    if raw == active and override is None:
        return target / "engine.json"
    previous = previous_engine(saved, active, Path(override) if override is not None else None)
    if raw != active:
        upgrade_pair(previous.parent, target)
    return previous


def copy_engine(source, destination, *, reference=False):
    with (release.checked_file(source / "engine.bin", 224 << 20, single=True, reference=reference) as payload,
          (destination / "engine.bin").open("xb") as out):
        remaining = os.fstat(payload.fileno()).st_size
        while remaining:
            chunk = payload.read(min(remaining, 65536))
            if not chunk:
                raise ValueError("short engine payload")
            out.write(chunk)
            remaining -= len(chunk)
    (destination / "engine.bin").chmod(0o600)
    verified_engine(destination, reference=reference)


def stage_return(installed, fallback, output, *, releases=None):
    """Assemble a one-way Web restore from two existing system archives.

    The running side is evidence for the Web controller and the starter.
    Only the fallback can be installed. Neither source is modified.
    """
    release.require(output.name != "rollback" and not os.path.lexists(output),
                    "use a new private return directory")
    running = release.read(installed, release.MAX_RELEASE, reference=True)
    old, saved = release.contents(running, reference=True)
    target = release.read(fallback, release.MAX_RELEASE)
    new, files = release.contents(target)
    release.same_owner(saved, files)
    release.require(old["version"] != new["version"] and "web" in old and "web" in new
                    and old["web"] != new["web"], "use a normal update for an unchanged Web Engine")
    current = saved["bin/lumo-web"]
    before = release.active_engine(files["bin/lumo-web"])
    release.require(return_receipt(current) == before,
                    "running controller does not include the fallback Web receipt")
    # A later app release may have just the receipt beside its archive.
    active = previous_engine(installed, release.active_engine(current), releases=releases,
                             reference=True).parent
    prior = previous_engine(fallback, before, releases=releases).parent
    upgrade_pair(prior, active, undo=True)
    with TemporaryDirectory(dir=output.parent, prefix=".lumo-return-") as scratch:
        out = Path(scratch) / "return"
        release.stage_files(out, running, new, old, saved)
        # The paired verifier accepts a withdrawn source only as evidence.
        # Never turn a withdrawn running build into an installable copy.
        (out / "SUPERSEDED").touch(mode=0o600)
        back = out / "rollback"
        release.stage_files(back, target, old, new, files)
        copy_engine(active, out, reference=True)
        copy_engine(prior, back)
        release.paired(back / "release.txt", back / "release.tar")
        release.require(not os.path.lexists(output), "return directory appeared")
        out.rename(output)
    return new["version"]


def bundle(saved, output, old, new, *, runtime_only=True):
    """Copy only verified inputs. The old engine never goes into the new system tar."""
    rebuilt = output / "release.tar"
    if runtime_only:
        active = runtime(saved, rebuilt)
    else:
        _, original = release.inventory(saved)
        _, updated = release.inventory(rebuilt)
        for product in PRODUCTS:
            key = product.removeprefix("tree/")
            if original.get(key) != updated.get(key):
                raise ValueError("Web release changed the installed receiver")
        active = release.active_engine(original.get("bin/lumo-web", b""))
    controller = release.inventory(rebuilt)[1]["bin/lumo-web"]
    current = release.active_engine(controller)
    prior = release.inventory(saved)[1].get("bin/lumo-web", b"")
    if release.engine_record(controller, RETURN) != (return_receipt(prior) or current):
        raise ValueError("the update changed the fixed Web receipt")
    before = output / "rollback"
    if active is not None and release.read(before / "engine.json", 192 << 10) != active:
        raise ValueError("wrong rollback engine")
    if active is not None and active != current:
        if active not in controller or upgrade_pair(old, new)[2] != active:
            raise ValueError("wrong previous engine")
        copy_engine(old, before)
    if (verified_engine(new)[1] != current
            or release.read(output / "engine.json", 192 << 10) != current):
        raise ValueError("wrong current engine")
    copy_engine(new, output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("saved", type=Path)
    parser.add_argument("rebuilt", type=Path, nargs="?")
    parser.add_argument("--runtime", action="store_true")
    controller = parser.add_mutually_exclusive_group()
    controller.add_argument("--controller-files", type=Path, metavar="FOLDER",
                            help="extract the installed receipts for a controller-only build")
    controller.add_argument("--check-controller", action="store_true",
                            help="verify a rebuilt controller for the same engine")
    parser.add_argument("--prepare", type=Path, metavar="NEW_FOLDER")
    parser.add_argument("--save-return", type=Path, help="pass the fixed Web receipt into the build")
    parser.add_argument("--bundle", type=Path, nargs=3, metavar=("OUTPUT", "OLD", "NEW"))
    parser.add_argument("--stage-return", type=Path, nargs=2, metavar=("FALLBACK", "OUTPUT"),
                        help="prepare a direct return across a Web Engine change")
    args = parser.parse_args()
    if args.controller_files or args.check_controller:
        if (args.runtime or args.prepare or args.bundle or args.stage_return or
                bool(args.rebuilt) != args.check_controller):
            parser.error("use --controller-files with one archive, --check-controller with two")
    if args.save_return and not args.prepare:
        parser.error("--save-return requires --prepare")
    if args.stage_return and (args.rebuilt or args.prepare or args.runtime or args.bundle):
        parser.error("--stage-return requires only the installed archive, fallback archive and output")
    try:
        if args.controller_files:
            controller_files(args.saved, args.controller_files)
        elif args.check_controller:
            check_controller(args.saved, args.rebuilt)
        elif args.stage_return:
            print(stage_return(args.saved, *args.stage_return))
        elif args.prepare:
            print(prepare(args.saved, args.prepare, runtime_only=args.runtime, save_return=args.save_return) or "")
        elif args.bundle:
            bundle(args.saved, *args.bundle, runtime_only=args.runtime)
        elif args.runtime:
            runtime(args.saved, args.rebuilt)
        else:
            check(Path(__file__).resolve().parents[1], args.saved, args.rebuilt)
    except (OSError, tarfile.TarError, ValueError, TypeError, KeyError, OverflowError) as error:
        raise SystemExit(f"Cannot verify Web release: {error}") from None
