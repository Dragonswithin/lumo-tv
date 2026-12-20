# amazonHawaiiServer — Amazon video player bridge

`amazonHawaiiServer` bridges a local websocket client to
Amazon's video player library. It owns **127.0.0.1:4567**.

## Architecture (from strings)

- **Transport**: `libwebsockets.so.10` ("libwebsocket init failed",
  `lws_hdr_copy`, "Websocket connection closed..Cleanup Sigma
  bindings", "Websocket is not open").
- **Player**: `libamazon_player.so` — "registering the callback with
  amazon video player library", "message_callback from amazon_player :
  %s". The server is a thin relay: websocket messages in, Amazon player
  callbacks out and back.
- **Cloud endpoint**: `https://atv-ext.amazon.com` — Amazon's ATV
  extension service (the same family the Fire TV stack uses).
- **Access control**: "Websocket connection rejected because it is not
  local: %s" and "Websocket connection rejected due to incorrect
  origin: %s" — it refuses non-loopback clients and wrong origins.
- **Signal handling**: "AmazonHawaiiServer received SIGNAL = %d".

## Launch environment

`amazon_server_init.sh` (in the boot scripts) exports the player's
environment: `AMAZON_DPI_VIDEOSCREENWIDTH=3840` /
`AMAZON_DPI_VIDEOSCREENHEIGHT=2160` (4K), `DRM_PLAYREADY_ROPATH`
pointing at `/system/etc/netflix/playready/`, the CA bundle paths, and
the server argument `getprop persist.amazon_server_options`. It also
reads the `/tmp/HDR` and `/tmp/EDR` sentinel files — their presence
selects `AMAZON_ENABLE_HDR_VIDEO`/`AMAZON_HDR_VERSION` (and
`CAST_SUPPORT_EDR`, `AMAZON_ENABLE_HEVC_10BIT` for EDR) so the player
negotiates the right video mode (see [the control
files](index.md)). It prepares `/data/tv/amazon/playready/nvram` for
the DRM data-store.

## Why it matters for Lumo

The Amazon app has a dedicated playback path. A successful local
video or Cast test cannot establish Amazon playback or HDR behavior.
The Settings and storage changes leave its player and configuration
alone.
