#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""List reviewed trials or recreate one online package, for one owner or for everybody. Never touches a TV."""
import argparse
from dataclasses import dataclass
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit

from pack import digest, package, publish


@dataclass(frozen=True)
class Trial:
    title: str
    publisher: str
    version: str
    root: str
    url: str
    source: str
    result: str
    package_bytes: int
    tested: str
    server_key: str
    license: str
    home: str
    # Files that are not passed on to everybody. web/licenses has the reasons.
    left_out: tuple = ()


LICENSES = Path(__file__).resolve().parent / "licenses"

TRIALS = {
    "immich-lite": Trial(
        "Immich Lite", "cgbeaulieu", "0.3.2", "com.cgbeaulieu.immichlite",
        "https://github.com/cgbeaulieu/immich-lite/releases/download/v0.3.2/"
        "com.cgbeaulieu.immichlite.ipk",
        "24ae6c6864be94c95dcf75442422bcb4ebd05d8352ad8617ad2863f7f65e5b5e",
        "6f5226ccf42a3b104e8926d2344201b657e7d9391932462c804f669e8765b439",
        163_138,
        "Immich 4.0.1 needed a proxy allowing the app origin. The TV trial reopened a saved timeline and photo.",
        "immichlite.server",
        "MPL-2.0", "https://github.com/cgbeaulieu/immich-lite",
    ),
    "litefin": Trial(
        "Litefin", "Moaz Salem", "2.12.0", "org.litefin.app",
        "https://github.com/MoazSalem/litefin/releases/download/v2.12.0/"
        "Litefin-2.12.0-webOS-Modern.ipk",
        "8a2adcc4a39e09964f47709e52cd500c57987370548c9eb7d4982d1f4de1662e",
        "cd2e2d4352d388fc99fd0f7eca1fe3b948d49b43dc1655d1f8512b8bf28d8b35",
        11_463_700,
        "Jellyfin 12.4 showed a library. The TV layout also showed movie details and supported Quick Connect. Films played in the emulator.",
        "litefin:serverUrl",
        "MPL-2.0", "https://github.com/MoazSalem/litefin",
        ("js/subtitles-octopus-worker.*", "assets/fonts/*.woff2"),
    ),
}


def web_files(data, site, name):
    # Read only the named app's files. Ignore package metadata and services.
    # Never restore archive links, device nodes, permissions or scripts.
    prefix = "usr/palm/applications/" + name + "/"
    count = size = 0
    with tarfile.open(fileobj=io.BytesIO(data), mode="r|gz") as files:
        for item in files:
            if not item.name.startswith(prefix) or item.isdir():
                continue
            parts = item.name[len(prefix):].split("/")
            count += 1
            size += item.size
            if (not item.isfile() or item.size < 0 or item.size > 8 << 20
                    or count > 768 or size > 12 << 20 or len(parts) > 32
                    or any(p in ("", ".", "..") for p in parts)):
                raise ValueError("unexpected archive member")
            dest = site.joinpath(*parts)
            dest.parent.mkdir(parents=True, exist_ok=True)
            with files.extractfile(item) as source, dest.open("xb") as out:
                shutil.copyfileobj(source, out)


def server_url(value):
    """Accept a single HTTPS server address. Never put login data in a preset."""
    address = value.removesuffix("\n").rstrip("/")
    if not re.fullmatch(r"https://[a-zA-Z0-9.-]+(?::[0-9]{1,5})?(?:/[A-Za-z0-9._~-]+)*",
                        address) or len(address) > 240:
        raise ValueError("expected one HTTPS server address without credentials, query or fragment")
    url = urlsplit(address)
    if (not url.hostname or url.port == 0 or
            any(not re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", part)
                for part in url.hostname.split(".")) or
            any(part in (".", "..") for part in url.path.split("/"))):
        raise ValueError("invalid server address")
    return address


def preset(page, key, server):
    """Set the app's own preference before its first script in a fresh session."""
    if page.count(b"<head>") != 1:
        raise ValueError("unrecognized trial entry page")
    name = json.dumps(key)
    address = json.dumps(server_url(server))
    script = (f"<script>try{{if(!localStorage.getItem({name}))"
              f"localStorage.setItem({name},{address})}}catch{{}}")
    if key == TRIALS["immich-lite"].server_key:
        # A healthy web site can still refuse the app's JSON requests.
        # Try a public read with the same preflight, without signing in.
        script += f"window.addEventListener('load',()=>{{const site={address};" + """
const input=document.getElementById('server');
const hint=document.querySelector('#setup .hint');
if(!hint || !input || input.value!==site)return;
const original=hint.textContent;
const report=(message)=>{if(input.value===site)hint.textContent=message;};
input.addEventListener('input',()=>{hint.textContent=original;});
report('Checking the photo server...');
fetch(site+'/api/server/ping',{credentials:'omit',redirect:'error',
  headers:{'Content-Type':'application/json'},signal:AbortSignal.timeout(10000)})
  .then(r=>{if(!r.ok)throw Error();return r.json();})
  .then(data=>{if(data.res!=='pong')throw Error();report('Server found. Sign in to view your photos.');})
  .catch(()=>report('Could not reach the photo server from this TV.'));
},{once:true});"""
    script += "</script>"
    return page.replace(b"<head>", b"<head>" + script.encode("ascii"), 1)


def tv_layout(page, app_id):
    """Keep the publisher's application. Adapt the selected trial to the TV."""
    if app_id not in ("litefin", "immich-lite"):
        return page
    if page.count(b"</head>") != 1:
        raise ValueError("unrecognized trial layout")
    source = Path(__file__).resolve().parent / "tv"
    script = (source / "covers.js").read_bytes()
    if app_id == "litefin":
        script += (source / "litefin.js").read_bytes()
    style = (source / (app_id + ".css")).read_bytes()
    style += (b".lumo-cover{position:absolute;left:0;top:0;pointer-events:none}"
              b"img.lumo-sized{visibility:hidden!important}")
    return page.replace(b"</head>", b"<style>" + style + b"</style><script>" +
                        script + b"</script></head>", 1)


def defer_preloads(site):
    """Adapt only the two speculative loads in the verified Litefin 2.12.0 package.

    The published app still loads those routes on demand. Parsing the player
    while someone is typing on the TV can block the next key for most of a
    second. Do not change the app's authentication, timers or player itself.
    """
    module = site / "js/main-d91a9049.js"
    body = module.read_bytes()
    positions = []
    for pattern in (rb'\b[\w$]+\.[\w$]+\.runWhenIdle\(\(\)=>\{[\w$]+\.info\("Prewarming',
                    rb'\b[\w$]+\("idle"\)'):
        matches = list(re.finditer(pattern, body))
        if len(matches) != 1:
            raise ValueError("unrecognized Litefin background load")
        positions.append(matches[0].start())
    # On the library shelf the same idle activity can stall the first
    # direction key. Leave all three modules available on demand.
    guard = b'false&&'
    for at in sorted(positions, reverse=True):
        body = body[:at] + guard + body[at:]
    module.write_bytes(b"/* Lumo TV loads the library, details and player on demand. */\n" + body)


def adapt_library(site):
    """Adjust two calls in the already fingerprinted Litefin distribution.

    Keep the original centering calculation for other layouts. The codec
    probe must handle a viewer built without HTML media. An empty result
    means unsupported. Never report a decoder where none exists.
    """
    folder = site / "js"
    motion = folder / "main-84781932.js"
    device = folder / "main-e96e9bea.js"
    move = motion.read_bytes()
    detect = device.read_bytes()
    focus = b"const u=n-l/2+o/2,m=Math.max(0,d-l);"
    probe = b'getFallbackDeviceId("litefin_web_"),o=document.createElement("video");'
    if move.count(focus) != 1 or detect.count(probe) != 1:
        raise ValueError("unrecognized Litefin library")
    move = move.replace(focus, b"const u=window.lumoRowOffset(e,a,n,o,l,d,n-l/2+o/2),m=Math.max(0,d-l);")
    detect = detect.replace(probe, probe + b'if(typeof o.canPlayType!=="function")o.canPlayType=()=>"";')
    motion.write_bytes(b"/* Lumo TV moves a row at its visible edge. */\n" + move)
    device.write_bytes(b"/* Lumo TV handles a missing media API in the capability probe. */\n" + detect)


def limit_conversion(site, page):
    """Apply TV video capabilities to the pinned online Litefin player."""
    def request(name, item=b"e"):
        # Pass capabilities, two flags and the selected video metadata.
        # The URL, account, item and original request stay in Litefin.
        tracks = (b"(%s.MediaSourceId?%s?.MediaSources?.find(s=>s.Id===%s.MediaSourceId)"
                  b"?.MediaStreams:%s?.MediaStreams)" % (name, item, name, item))
        return (b"{...%s,...window.lumoVideoLimits(%s.DeviceProfile,%s.EnableTranscoding,"
                b"%s.AllowVideoStreamCopy,%s?.find(v=>v.Type==='Video'))}"
                % (name, name, name, name, tracks))

    def update(source, marker, replacement):
        if source.count(marker) != 1:
            raise ValueError("unrecognized Litefin playback request")
        return source.replace(marker, replacement)

    if page.count(b"</head>") != 1:
        raise ValueError("unrecognized Litefin playback page")
    # Play from a title can use an answer fetched by either details
    # module without ever making the ordinary player request.
    modules = {}
    for name, body in [("details.js", b"M"), ("player.js", b"x")]:
        path = site / "js" / name
        post = b"/PlaybackInfo?UserId=${n.api.userId}`,%s,{signal:"
        modules[path] = update(path.read_bytes(), post % body, post % request(body))
    player = site / "js/player.js"
    send = b"headers:b,body:JSON.stringify(%s)},3e4,"
    modules[player] = update(modules[player], send % b"l", send % request(b"l", b"e.item"))
    method = b"this._currentPlayMethod=S,y.PlaySessionId"
    check = (b"window.lumoCheckVideo(b,S==='Transcode'&&!_.SupportsDirectPlay&&"
             b"!_.SupportsDirectStream&&!_.TranscodingInfo?.IsVideoDirect&&"
             b"_.TranscodingSubProtocol==='hls'&&"
             b"/[?&]allowVideoStreamCopy=false(?:&|$)/i.test(_.TranscodingUrl)),")
    modules[player] = update(modules[player], method, check + method)
    helper = Path(__file__).resolve().parent / "tv" / "avc-limits.js"
    # Match the coded-picture checks in Player and the Web movie sink.
    # Only the numeric rows are included in the page, scoped to the helper.
    rows = json.loads((helper.parents[2] / "line/src/cast/h264/limits.json").read_text())
    if not rows or not isinstance(rows, list) or not all(
            isinstance(row, list) and len(row) == 3 and all(type(n) is int and 0 < n <= 65535 for n in row)
            for row in rows):
        raise ValueError("invalid AVC reference limits")
    table = json.dumps(rows, separators=(",", ":")).encode("ascii")
    script = b"((lumoAvcReferences)=>{\n" + helper.read_bytes() + b"\n})(" + table + b");"
    page = page.replace(b"</head>", b"<script>" + script + b"</script></head>")
    for path, source in modules.items():
        path.write_bytes(b"/* Lumo TV limits video ranges and AVC frames. */\n" + source)
    return page


def keep_audio_pause(site):
    """Pass the current play state into the pinned Litefin audio restart."""
    module = site / "js/player.js"
    source = module.read_bytes()
    marker = b"startPositionTicks:s,playbackMode:d,_forceDirectStream:o"
    landing = b"this._pendingStartPositionTicks=null,VP.info(e),"
    resume = b"unpause(){if(this.isSeeking&&!this.queuesPostSeekPlay)"
    if any(source.count(part) != 1 for part in (marker, landing, resume)):
        raise ValueError("unrecognized Litefin audio restart")
    # Ask before Litefin stops the old stream. The initial play option
    # can be out of date in either direction after Pause or Play.
    change = marker + b",autoPlay:!this.isPaused()"
    # A seek landing usually announces Play. A deliberately paused
    # stream needs the normal Pause event instead. It also cancels the
    # wait for motion, leaving the next OK free to resume.
    settled = (landing[:-1] + b";if(this._currentPlayOptions?.autoPlay===false&&"
               b"this._isPaused&&this.isPaused())return this._handleBackendEvent({type:GP.PAUSE});")
    # Quality changes copy the current options. Even a Play queued
    # during a seek must clear the previous audio restart's Pause.
    playing = (b"unpause(){if(this._currentPlayOptions?.autoPlay===false)"
               b"this._currentPlayOptions.autoPlay=true;" + resume[len(b"unpause(){"):])
    module.write_bytes(b"/* Lumo TV keeps Pause across a change of audio. */\n" +
                       source.replace(marker, change).replace(landing, settled).replace(resume, playing))


def refresh_paused_text(site):
    """Show a newly loaded text cue on the held picture in Litefin 2.12."""
    module = site / "js/player.js"
    source = module.read_bytes()
    attach = b"this._chapters=[],this._backend=null,this._initBackend()"
    ready = b"this._secondaryActiveIndex=-1),"
    if source.count(attach) != 1 or source.count(ready) != 1:
        raise ValueError("unrecognized Litefin subtitle delivery")
    # Only the player knows the full position, including any offset for
    # server conversion. Use the usual cue lookup for the one loaded track.
    # The loader already discards replies for an old film or selection.
    hook = (b"this._subtitleManager.lumoTextReady=t=>{if(!this.isSeeking&&this.isPaused())"
            b"this._subtitleManager._tickCues(this.getCurrentPositionTicks()/1e7,t)},")
    source = source.replace(attach, hook + attach)
    source = source.replace(ready, ready + b"this.lumoTextReady?.(t),")
    module.write_bytes(b"/* Lumo TV refreshes paused text on delivery. */\n" + source)


def observe_login(page, app_id):
    # A notification carries no data. Only the isolated world can save
    # selected fields, including the final clear when signing out.
    script = b"""<script>
(() => {
    for (const method of ['setItem', 'removeItem', 'clear']) {
        const store = Storage.prototype[method];
        Storage.prototype[method] = function (...args) {
            const result = store.apply(this, args);
            if (this === localStorage)
                document.dispatchEvent(new Event('lumo-login-update'));
            return result;
        };
    }
})();
</script>"""
    if app_id == "immich-lite":
        # The account check belongs to the published client. Install our
        # expiry handler after that client exists and before the app starts.
        marker = b'<script src="js/immich.js"></script>'
        if page.count(marker) != 1:
            raise ValueError("unrecognized Immich Lite account setup")
        helper = Path(__file__).resolve().parent / "tv" / "immich-login.js"
        page = page.replace(marker, marker + b"<script>" + helper.read_bytes() + b"</script>", 1)
    return page.replace(b"<head>", b"<head>" + script, 1)


def for_everybody(site, app_id, trial):
    """Leave out what we may not pass on, and add the license, the sources and the notices."""
    for pattern in trial.left_out:
        found = list(site.glob(pattern))
        if not found:
            raise ValueError("unrecognized files")
        for path in found:
            # A font with the text of its open license stays.
            if not path.with_name(path.stem + "-OFL.txt").exists():
                path.unlink()
    folder = site / "licenses"
    folder.mkdir()
    notice = (LICENSES / (app_id + ".txt")).read_bytes()
    (folder / "README.txt").write_bytes(notice)
    for text in LICENSES.glob("LICENSE-*.txt"):
        if text.name.encode() in notice:
            shutil.copyfile(text, folder / text.name)


def build(app_id, archive=None, server=None, *, tv=False, remember=False, public=False):
    trial = TRIALS[app_id]
    if public and (server is not None or remember):
        raise ValueError("a package for everybody has nobody's server")
    tv = tv or public
    if remember and server is None:
        raise ValueError("a saved sign-in requires the owner's HTTPS server")
    with TemporaryDirectory(prefix="lumo-trial.", dir="/var/tmp") as tmp:
        site = Path(tmp) / "site"
        site.mkdir()
        if archive is None:
            archive = site.parent / "app.ipk"
            subprocess.run(["curl", "-qfsSL", "--proto", "=https", "--proto-redir", "=https",
                            "--max-filesize", str(8 << 20), "--max-time", "60", "--retry", "2",
                            "--output", str(archive), trial.url], check=True)
        if not archive.is_file():
            raise ValueError("expected a local publisher release")
        with archive.open("rb") as f:
            raw = f.read((8 << 20) + 1)
        if digest(raw) != trial.source:
            raise ValueError("unexpected publisher archive")
        payload = subprocess.run(["bsdtar", "-xOf", "-", "data.tar.gz"],
                                 input=raw, stdout=subprocess.PIPE, check=True)
        web_files(payload.stdout, site, trial.root)
        data = package(site, app_id, trial.title, online=True)
        if len(data) != trial.package_bytes or digest(data) != trial.result:
            raise ValueError("generated package differs from the tested trial")
        if server is not None or tv:
            # Keep this owner's address in the one private package only.
            index = site / "index.html"
            page = index.read_bytes()
            if server is not None:
                page = preset(page, trial.server_key, server)
            if tv:
                page = tv_layout(page, app_id)
                if app_id == "litefin":
                    defer_preloads(site)
                    adapt_library(site)
                    page = limit_conversion(site, page)
                    keep_audio_pause(site)
                    refresh_paused_text(site)
            if remember:
                page = observe_login(page, app_id)
            index.write_bytes(page)
            if public:
                for_everybody(site, app_id, trial)
            return package(site, app_id, trial.title, online=True,
                           remember=server_url(server) if remember else None,
                           publisher=trial.publisher, version=trial.version, experimental=True,
                           license=trial.license if public else None,
                           source=trial.home if public else None)
        return data


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", choices=TRIALS, nargs="?")
    parser.add_argument("output", type=Path, nargs="?")
    parser.add_argument("--archive", type=Path, help="use a saved IPK instead of downloading it")
    parser.add_argument("--server-file", type=Path, help="read a private HTTPS address from a file")
    parser.add_argument("--tv", action="store_true", help="adapt sign-in and browsing to the TV remote")
    parser.add_argument("--remember", action="store_true",
                        help="retain only the configured server's active account session on this TV")
    parser.add_argument("--public", action="store_true",
                        help="make the package for web/list.sh: with --tv, the license and the source, and "
                             "without the files that we may not pass on")
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--list", action="store_true", help="show the reviewed apps offline")
    action.add_argument("--online", action="store_true",
                        help="permit this web app to access the network on the TV")
    args = parser.parse_args(argv)
    if args.list:
        if args.app or args.output or args.archive or args.server_file or args.tv or args.remember or args.public:
            parser.error("--list takes no package or file arguments")
        print("Lumo web trials · network access including the LAN · films need an engine with the parts for them")
        print("  Sign-ins last one visit by default. Viewer 2 can save one configured login with --remember.")
        for app_id, trial in TRIALS.items():
            print(f"\n{trial.title} {trial.version} ({app_id}) · {trial.package_bytes:,} bytes")
            print("  Guest test · " + trial.tested)
            print("  " + trial.url)
        return
    if not args.app or not args.output:
        parser.error("--online requires an app and a new output file")
    if args.remember and not args.server_file:
        parser.error("--remember requires --server-file")
    if args.public and args.server_file:
        parser.error("--public takes no --server-file")
    os.umask(0o077)
    try:
        if args.output.exists() or args.output.is_symlink():
            raise ValueError("choose a new output path")
        address = None
        if args.server_file:
            if not args.server_file.is_file() or args.server_file.stat().st_size > 256:
                raise ValueError("expected a short text file with one server address")
            address = server_url(args.server_file.read_text(encoding="ascii"))
        data = build(args.app, args.archive, address, tv=args.tv, remember=args.remember, public=args.public)
        publish(args.output, data)
    except (OSError, ValueError, tarfile.TarError, subprocess.SubprocessError) as error:
        parser.error(str(error))
    print(digest(data))


if __name__ == "__main__":
    main()
