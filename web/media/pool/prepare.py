#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Change just the last I420 transfer in a prepared clocked movie guest."""
import argparse
import os
from pathlib import Path
import stat
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "base"))
sys.path.insert(0, str(HERE))
from geometry import adjust
from inject import checked

# Outputs of the movie preparer, including the Litefin control-strip variant.
PINS = {
    "base/src/graphics/renderer.rs": (
        "b617ea6eb6a71c0f2d52c3886d47d2a7846dfd6666cc34f005316759e200526e",
        "c1f9335611d6f7d82e0127779804b0f552f33a6e2cda204ad4cfe238e8aa30b9"),
    "base/src/media_visit/mod.rs": (
        "b2e583f869f81a636d026de7874cebde25be73bd1ed8a00c00b536237066e378",
        "e2520d51bc6867e681ddaf155b2cf20198e4d36168eda5935e32bd2a40799cb0"),
    "base/src/media_visit/track.rs": "0b0cc94707c346a8a97f9866dc77f4bed65f06d732b13b99cc07c0bf757072da",
    "line/src/web.rs": (
        "913200ba3dcb75f0f4b94b2486bb5466ba90cb280788a55dcf85f64118df7d82",
        "c1311c51eba9797c87463a0aa90f77ee07328856f530be5d401acbfcb19b2cd4"),
    "line/src/web/motion.rs": "fa30ad1366649fe80003b81a83d3c29d92a5271e2a25400b733c61ae097e38cb",
    # All three use the same Web movie path. The second clips shelf motion.
    # Only the Cast build selects alternate textures in the third.
    "web/gpu/compositor.c": (
        "7ee54b0881ac2e4a81b8af0212063657a5c296bdd8b7c5ea4a3e98e34a4ad669",
        "cfbab61a122d54cdbc9b5c4da4b3748a8a59d1a12762361346c2c7200cca310a",
        "77392307b6ce4e3b79a4db7e89ff6a94749c537fc863230a2068b487126fe403"),
}


def change(s, old, new):
    if s.count(old) != 1:
        raise SystemExit("Unexpected movie guest source")
    return s.replace(old, new)


def renderer(s):
    s = change(s, '#include "compositor.h"', '#include "receive.h"\n#include "compositor.h"')
    s = change(s, "static void movie(struct command c, bool repeat) {\n    if (!repeat) {\n"
               "        stage_movie(c, pixels);", """static void movie(struct command c, const uint8_t *data) {
    if (data) {
        stage_movie(c, data);""")
    s = change(s, "movie(c, false);", "movie(c, pixels);")
    s = change(s, "movie(last_movie, true);", "movie(last_movie, NULL);")
    s = change(s, "    switch (c.op) {", """    // Only Base can attach the private read-only pool, after qualification.
    // Commands 64..79 encode four slots times four SDR color formats.
    if (c.op == 63)
        return !motion.op && empty && !c.a && !c.b && web_receive_pool(0);
    if (c.op >= 64 && c.op < 64 + 4 * WEB_POOL_SLOTS) {
        const uint8_t *plane = web_frame((c.op - 64) / 4, c.a, c.b);
        if (motion.op || !plane || !inside(r))
            return false;
        c.op = I420_601 + ((c.op - 64) % 4);
        movie(c, plane);
        return glGetError() == GL_NO_ERROR && present();
    }
    switch (c.op) {""")
    return change(s, "    return done;", "    web_close_pool();\n    return done;")


def reader(s):
    s = change(s, "    tracks: [Track; 2],", """    tracks: [Track; 2],
    pool: Option<lumo_line::web::buffers::Pool>,""")
    s = change(s, "            tracks: Default::default(),",
               "            tracks: Default::default(),\n            pool: None,")
    return change(s, "Packet::read(tag, src, page, &self.tracks)?;",
                  "Packet::read(tag, src, page, &self.tracks, &mut self.pool)?;")


def packets(s, mapped):
    s = change(s, "        tracks: &[Track; 2],", """        tracks: &[Track; 2],
        pool: &mut Option<lumo_line::web::buffers::Pool>,""")
    s = change(s, "                // Let the normal reader allocate the one I420 picture.",
               """                require(w <= 1280 && h <= 720)?;""" + ("""
                if pool.is_none() && !cfg!(test) {
                    let path = std::path::Path::new("/tmp/lumo-dual");
                    *pool = Some(lumo_line::web::buffers::Pool::create(path)?);
                }""" if mapped else ""))
    return change(s, "Message::following(&mut bytes, page)?",
                  "Message::buffered(&mut bytes, page, pool.as_ref())?")


def line(s):
    s = change(s, "mod motion;", """pub mod buffers;
mod planes;
pub use planes::Pixels;
mod motion;""")
    s = change(s, "    pub fn following(mut stream: impl Read, previous: Option<&Frame>) -> Result<Self> {",
               """    pub fn following(stream: impl Read, previous: Option<&Frame>) -> Result<Self> {
        Self::buffered(stream, previous, None)
    }

    pub fn buffered(mut stream: impl Read, previous: Option<&Frame>, pool: Option<&buffers::Pool>) -> Result<Self> {""")
    return change(s, "sample: Arc::new(Video::read(stream)?),", """sample: Arc::new(match pool {
                        Some(pool) => Video::in_pool(stream, Some(pool))?,
                        None => Video::read(stream)?,
                    }),""")


def motion(s):
    s = change(s, "pub planes: Box<[u8]>,", "pub planes: super::Pixels,")
    s = change(s, "impl Video {\n    pub(super) fn read(mut input: impl Read) -> Result<Self> {",
               """impl Video {
    pub(super) fn read(input: impl Read) -> Result<Self> {
        Self::in_pool(input, None)
    }

    pub(super) fn in_pool(mut input: impl Read, pool: Option<&super::buffers::Pool>) -> Result<Self> {""")
    return change(s, """        let mut planes = vec![0; width * height * 3 / 2].into_boxed_slice();
        input.read_exact(&mut planes)?;""",
                  "        let planes = super::Pixels::read(&mut input, width * height * 3 / 2, pool)?;")


def sender(s):
    s = change(s, "pub(crate) mod panel;", "pub(crate) mod panel;\nmod transfer;")
    s = change(s, "    let mut movie = Weak::new();",
               "    let mut movie = Weak::new();\n    let mut transfer = transfer::Link::default();")
    s = change(s, "                if movie.ptr_eq(&sample) {",
               "                let mut inflight = None;\n                if movie.ptr_eq(&sample) {")
    s = change(s, "                    let size = (video.width as i32, video.height as i32);\n", "")
    s = change(s, """                    wire.write_all(&header(op, crate::layer::dual::MOVIE, size))?;
                    wire.write_all(&video.planes)?;""",
               "                    inflight = transfer.send(wire, op, crate::layer::dual::MOVIE, video)?;")
    return change(s, "                if present(wire, flips, &output, true)? == Release::Advance {",
                  """                let release = present(wire, flips, &output, true)?;
                if let Some(slot) = inflight {
                    // The TV released the flip AND the renderer completed its upload.
                    slot.release();
                }
                if release == Release::Advance {""")


def prepare(root, mapped):
    temp = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (temp.parent != Path("/var/tmp") or not temp.name.startswith("project-step.")
            or temp.stat().st_uid != os.getuid() or stat.S_IMODE(temp.stat().st_mode) != 0o700
            or root != temp / "audioguest" or root.resolve(strict=True) != root):
        raise SystemExit("Use a disposable movie guest in project_step scratch.")
    sources = {name: checked(root / name, digest) for name, digest in PINS.items()}
    height = 720 if "[1279, 1280, 1281" in sources["base/src/graphics/renderer.rs"] else 1080
    checked(root / "web/gpu/compositor.h", {
        720: "9d9cbe5e5dc3f8dd47b3a97f81cd0005c8e775c417091f630d956d5c068047d5",
        1080: "63a73c6b20e479cdc533e8540e169324dcb23c2ffecccb3a8ad238b8d1834499",
    }[height])
    result = {
        "base/src/media_visit/mod.rs": reader(sources["base/src/media_visit/mod.rs"]),
        "base/src/media_visit/track.rs": packets(sources["base/src/media_visit/track.rs"], mapped),
        "base/src/graphics/renderer.rs": sender(sources["base/src/graphics/renderer.rs"]),
        "line/src/web.rs": line(sources["line/src/web.rs"]),
        "line/src/web/motion.rs": motion(sources["line/src/web/motion.rs"]),
        "web/gpu/compositor.c": renderer(sources["web/gpu/compositor.c"]),
    }
    result.update(adjust(root, height))
    for source, name in (("planes.rs", "line/src/web/planes.rs"),
                         ("buffers.rs", "line/src/web/buffers.rs"),
                         ("send.rs", "base/src/graphics/renderer/transfer.rs"),
                         ("receive.h", "web/gpu/receive.h")):
        path = root / name
        if (os.path.lexists(path) or path.parent.resolve(strict=True) != path.parent
                or not path.parent.is_dir()):
            raise SystemExit(f"Expected a new source file for {source}")
        result[name] = (HERE / source).read_text()
    with TemporaryDirectory(dir=root) as directory:
        for name, text in result.items():
            path = Path(directory, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        for name in result:
            Path(directory, name).replace(root / name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--transport", choices=("socket", "mapped"), required=True)
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    prepare(args.root.absolute(), args.transport == "mapped")
