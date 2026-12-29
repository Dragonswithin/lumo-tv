#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Enable one opt-in, local presentation experiment in a private WPE 2.54.6 source build."""
import argparse
from hashlib import sha256
import os
from pathlib import Path
import stat


def checked(path, expected):
    data = path.read_bytes()
    if path.is_symlink() or sha256(data).hexdigest() != expected:
        raise SystemExit("Unexpected WPE source for " + path.name)
    return data.decode("utf-8")


def insert(text, marker, addition, *, after=False):
    if text.count(marker) != 1:
        raise SystemExit("Unexpected WPE anchor " + marker)
    return text.replace(marker, marker + addition if after else addition + marker)


# Opt in at process creation in the isolated clip test only. Leave the
# headless page on the direct CPU path. Retain WebKit's own sample,
# dimensions, orientation, time callbacks and first-frame bookkeeping.
SELECT = r'''    if (!m_videoSink && !g_strcmp0(g_getenv("LUMO_WPE_EXTERNAL"), "1")) {
        m_videoSink = makeGStreamerElement("lumoframes"_s);
        if (m_videoSink && g_signal_lookup("lumo-sample", G_OBJECT_TYPE(m_videoSink.get()))) {
            m_lumoExternalVideo = true;
            g_signal_connect_swapped(m_videoSink.get(), "lumo-sample", G_CALLBACK(+[](MediaPlayerPrivateGStreamer* player, GstSample* frame) {
                player->triggerRepaint(GRefPtr<GstSample>(frame));
            }), this);
            GRefPtr pad = adoptGRef(gst_element_get_static_pad(m_videoSink.get(), "sink"));
            g_signal_connect(pad.get(), "notify::caps", G_CALLBACK(+[](GstPad* pad, GParamSpec*, MediaPlayerPrivateGStreamer* player) {
                player->videoSinkCapsChanged(pad);
            }), this);
            return m_videoSink.get();
        }
        m_videoSink = nullptr;
    }

'''


def apply(root):
    folder = root / "Source/WebCore/platform/graphics/gstreamer"
    source = folder / "MediaPlayerPrivateGStreamer.cpp"
    header = source.with_suffix(".h")
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
            or stat.S_IMODE(scratch.stat().st_mode) != 0o700
            or not folder.resolve(strict=True).is_relative_to(scratch)):
        raise SystemExit("Use a disposable WPE source copy in private foreground scratch.")
    cpp = checked(source, "12d119807b1578bb23ec5d8b63b91085ad538cb46de358c6ceb204693fd473d8")
    h = checked(header, "23d9a690cc9d204ba793b72f27d17195eb620c86d1175b3787cdca0b78322259")
    h = insert(h, "    bool m_isUsingFallbackVideoSink { false };",
               "    bool m_lumoExternalVideo { false };\n")
    cpp = insert(cpp, "#if USE(GSTREAMER_GL)\n    if (!m_videoSink && m_canRenderingBeAccelerated)",
                 SELECT)
    cpp = insert(cpp, "        m_videoSink = nullptr;\n        m_audioSink = nullptr;",
                 "        m_lumoExternalVideo = false;\n")
    cpp = insert(cpp, "        m_sample = WTF::move(sample);",
                 "        if (m_lumoExternalVideo && !isDuplicateSample)\n            ++m_sampleCount;\n")
    cpp = insert(cpp, "    if (!m_canRenderingBeAccelerated) {",
                 "    if (m_lumoExternalVideo)\n        return;\n\n")
    cpp = insert(cpp, "void MediaPlayerPrivateGStreamer::paint(GraphicsContext& context, const FloatRect& rect)\n{\n",
                 "    if (m_lumoExternalVideo)\n        return;\n\n", after=True)
    # Write only after both version checks and all anchors succeeded.
    for path, data in [(header, h), (source, cpp)]:
        temp = path.with_suffix(".lumo-new")
        with temp.open("x", encoding="utf-8") as f:
            f.write(data)
        temp.replace(path)
        print(path.name, sha256(data.encode()).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    apply(parser.parse_args().source)
