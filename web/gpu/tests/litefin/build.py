#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Prepare the offline Litefin motion fixture in a disposable project step."""
import argparse
import os
from pathlib import Path
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory
from textwrap import indent

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2]))
from pack import digest, package, publish
from trials import TRIALS, adapt_library, defer_preloads, tv_layout, web_files


# Keep this test pinned even if the ordinary online trial is updated.
IPK = "8a2adcc4a39e09964f47709e52cd500c57987370548c9eb7d4982d1f4de1662e"
ORIGINAL = "cd2e2d4352d388fc99fd0f7eca1fe3b948d49b43dc1655d1f8512b8bf28d8b35"
CLIP = "d7c8ec84780e2dbc6eed4698378438f1d061df88db41d9588ef21d4e54ab43d5"
LOOPBACK = b"https://127.0.0.1:18443/clip.mp4"
HEAD = b"""<head><meta http-equiv="Content-Security-Policy"
content="default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline';
font-src 'self' data:; img-src 'self' data: blob:; connect-src 'self'; base-uri 'none'; form-action 'none'">
<script src="offline.js"></script>"""


def pair_titles(playback):
    # Give each title its own source, session and prefetch promise. Reuse
    # the direct fixture's exact profile checks and single read-only asset.
    film = b"    const film = movies[0];"
    fetch = b"    window.fetch = async (request, options = {}) => {"
    miss = b"if (route !== '/Items/' + film.Id + '/PlaybackInfo') return reply({}, 404);"
    session = b"PlaySessionId: id(4)"
    if any(playback.count(key) != 1 for key in (film, fetch, miss, session)):
        raise ValueError("unexpected direct playback fixture")
    body = playback.partition(film)[2].replace(fetch, b"    return async (request, options = {}) => {")
    body = body.replace(miss, b"""if (route !== '/Items/' + film.Id + '/PlaybackInfo')
            return next ? next(request, options) : reply({}, 404);""")
    body = body.replace(session, b"PlaySessionId: session")
    return (b"    function title(film, session, next) {" + indent(body.decode("ascii"), "    ").encode("ascii")
            + b"    }\n    window.fetch = title(movies[6], id(4), title(movies[7], id(5)));\n")


def request_info(entry, playback):
    # Keep the client profile check. Never forward its URL, headers, identity
    # fields or session marker. The original fetch can only reach this route.
    endpoint = b"https://127.0.0.1:18443/Items/00000000000000000000000000000101/PlaybackInfo"
    policy = b"connect-src 'self';"
    begin = b"    let pending;"
    end = b"    const contains ="
    answer = b"        try {\n            // 2.12.0 uses Path verbatim"
    if entry.count(policy) != 1 or any(playback.count(x) != 1 for x in (begin, end, answer)):
        raise ValueError("unexpected direct profile or policy")
    entry = entry.replace(policy, policy[:-1] + b" " + endpoint + b";")
    profile = (HERE.parents[2] / "media/loopback/profile.json").read_bytes().strip()
    playback = (playback[:playback.index(begin)] +
                b"    const send = window.fetch.bind(window, '" + endpoint + b"');\n" +
                playback[playback.index(end):playback.index(answer)] + b"""        const ticks = body.StartTimeTicks ?? 0;
        if (!Number.isSafeInteger(ticks) || ticks < 0 || ticks > source.RunTimeTicks)
            return reply({}, 400);
        return send({
            method: 'POST', mode: 'cors', credentials: 'omit', redirect: 'error',
            referrerPolicy: 'no-referrer', signal: options.signal ?? request.signal,
            headers: {'Content-Type': 'application/json'},
            body: JSON.stringify({...%s, StartTimeTicks: ticks})
        });
    };
""" % profile)
    return entry, playback


def playable(site, entry, mock, *, direct, loopback, two_titles, playback_info=False):
    # Extend only our synthetic server. Keep all of the publisher's
    # modules identical to the existing --tv fixture, including player.js.
    if not loopback:
        clip = site / "clip.mp4"
        subprocess.run(["bash", HERE.parent / "gst/cues.sh", clip], check=True,
                       stdout=subprocess.DEVNULL, timeout=60)
        if digest(clip.read_bytes()) != CLIP:
            raise ValueError("unexpected playback fixture")
    fetch = b"    window.fetch = async (request, options = {}) => {"
    end = b"    window.WebSocket = class {"
    policy = b"connect-src 'self';"
    if entry.count(policy) != 1 or mock.count(fetch) != 1 or mock.count(end) != 1:
        raise ValueError("unexpected offline Litefin fixture")
    playback = (HERE / "playback.js").read_bytes()
    if direct:
        # Keep the same profile checks and shared PlaybackInfo promise.
        # WebKit alone reads the MP4 when Litefin assigns its media URL.
        start = b"    // Keep the original fetch bound to one read-only bundle member."
        stop = b"    const contains ="
        if playback.count(start) != 1 or playback.count(stop) != 1:
            raise ValueError("unexpected local clip provider")
        provider = b"""    let pending;
    async function clipURL() {
        return '%s';
    }

""" % (LOOPBACK if loopback else b"lumo-app://app-litefin/clip.mp4")
        playback = playback[:playback.index(start)] + provider + playback[playback.index(stop):]
    if two_titles:
        playback = pair_titles(playback)
    media = LOOPBACK if loopback else (b"'self'" if direct else b"blob:")
    entry = entry.replace(policy, policy + b" media-src " + media + b";")
    if playback_info:
        entry, playback = request_info(entry, playback)
    mock = mock.replace(fetch, fetch.replace(b"window.fetch", b"const localData"))
    mock = mock.replace(end, playback + b"\n" + end)
    return entry, mock


def build(archive, site, *, tv=False, play=False, cold=False, direct=False, loopback=False,
          two_titles=False, playback_info=False):
    if playback_info and not (tv and play and direct and loopback and not cold and not two_titles):
        raise ValueError("--playback-info requires only --tv --play --direct --loopback")
    if two_titles and not (tv and play and direct and not cold and not loopback):
        raise ValueError("--two-titles requires only --tv --play --direct")
    if loopback and not (tv and play and direct):
        raise ValueError("--loopback requires --tv --play --direct")
    if direct and not (tv and play):
        raise ValueError("--direct requires --tv --play")
    if cold and not play:
        raise ValueError("the delayed response requires --tv --play")
    if play and not tv:
        raise ValueError("the playable guest fixture requires --tv --play")
    trial = TRIALS["litefin"]
    if (trial.version, trial.source, trial.result) != ("2.12.0", IPK, ORIGINAL):
        raise ValueError("the lab requires the reviewed Litefin 2.12.0 trial")
    if not archive.is_file() or archive.stat().st_size > 8 << 20:
        raise ValueError("expected the local Litefin 2.12.0 webOS Modern IPK")
    raw = archive.read_bytes()
    if digest(raw) != IPK:
        raise ValueError("unexpected Litefin publisher archive")
    data = subprocess.run(["bsdtar", "-xOf", "-", "data.tar.gz"],
                          input=raw, stdout=subprocess.PIPE, check=True).stdout
    web_files(data, site, trial.root)
    if digest(package(site, "litefin", trial.title, online=True)) != ORIGINAL:
        raise ValueError("the unmodified Litefin package changed")

    page = site / "index.html"
    before = page.read_bytes()
    if before.count(b"<head>") != 1:
        raise ValueError("unexpected Litefin entry page")
    entry = before.replace(b"<head>", HEAD)
    if tv:
        # Use the same layout, cover cache and module edits as trials.py.
        entry = tv_layout(entry, "litefin")
        defer_preloads(site)
        adapt_library(site)
    mock = (HERE / "offline.js").read_bytes()
    if play:
        entry, mock = playable(site, entry, mock, direct=direct, loopback=loopback,
                               two_titles=two_titles, playback_info=playback_info)
        if cold:
            # Hold the first generated PlaybackInfo response beyond the
            # two-second playback watchdog. Never delay the media clock.
            start = b"    async function clipURL() {"
            if mock.count(start) != 1:
                raise ValueError("unexpected clip provider")
            mock = mock.replace(start, start + b"\n        await new Promise(r => setTimeout(r, 2500));")
    page.write_bytes(entry)
    with (site / "offline.js").open("xb") as target:
        target.write(mock)
    # Litefin loads images by URL rather than through its JSON client.
    # Supply ordinary local assets at those exact paths, including the
    # extensionless image name. The viewer detects the type by content.
    for n in range(1, 19):
        folder = site / "offline" / "Items" / f"{100 + n:032}" / "Images"
        folder.mkdir(parents=True)
        poster = f"""<svg xmlns="http://www.w3.org/2000/svg" width="240" height="360">
<rect width="240" height="360" fill="hsl({n * 47 % 360},48%,30%)"/>
<circle cx="{35 + n * 29 % 170}" cy="{48 + n * 37 % 146}" r="72" fill="#ffe6ac"/>
<path d="M0 275 L98 130 L240 292 V360 H0Z" fill="#25495e"/>
<path d="M0 318 L184 189 L240 260 V360 H0Z" fill="#102434"/>
</svg>"""
        (folder / "Primary").write_bytes(poster.encode("ascii"))
    title = "Litefin Playback Lab" if play else "Litefin Motion Lab"
    return package(site, "litefin", title, online=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tv", action="store_true", help="apply the reviewed Litefin TV layout and loading changes")
    parser.add_argument("--play", action="store_true", help="add the 12-second cue clip to --tv for the offline guest")
    parser.add_argument("--direct", action="store_true", help="let WebKit load the local MP4 directly with --tv --play")
    parser.add_argument("--two-titles", action="store_true",
                        help="give Sample 07 and 08 the same local clip with --tv --play --direct")
    parser.add_argument("--loopback", action="store_true",
                        help="use only the isolated guest's HTTPS clip with --tv --play --direct")
    parser.add_argument("--playback-info", action="store_true",
                        help="send only the synthetic PlaybackInfo POST to the private guest helper")
    parser.add_argument("--cold", action="store_true", help="delay the first local PlaybackInfo response by 2.5 s")
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        scratch = Path(os.environ.get("TMPDIR", "")).resolve(strict=True)
        if (scratch.parent != Path("/var/tmp") or scratch.stat().st_uid != os.getuid()
                or stat.S_IMODE(scratch.stat().st_mode) != 0o700
                or not args.output.resolve().is_relative_to(scratch)):
            raise ValueError("write the fixture inside private project_step scratch")
        with TemporaryDirectory(dir=scratch, prefix="litefin.") as temp:
            data = build(args.archive, Path(temp), tv=args.tv, play=args.play,
                         cold=args.cold, direct=args.direct, loopback=args.loopback,
                         two_titles=args.two_titles, playback_info=args.playback_info)
        publish(args.output, data)
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        parser.error(str(exc))
    print(digest(data))


if __name__ == "__main__":
    main()
