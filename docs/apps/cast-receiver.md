# Google Cast receiver (`/system/chrome`)

The TV's Chromecast receiver lives in `/system/chrome`, a separate
filesystem subtree from the Vizio-built programs in `/system/bin`. It is
Google's closed cast receiver, not Vizio code: a 55 MB monolithic
`cast_shell` process supervised by `process_manager`, which also starts
`update_engine` (Omaha, app-id `{ff7149a9-6fbc-43ee-a8d0-ad2ecd9c82bc}`,
the Chromecast firmware channel) and `crash_uploader`.

## What pins it

- `cast_receiver_build_number` **243780**, from Google's own
  178-entry file manifest (`cast_receiver_build_property.json`) with
  per-file sha1sums — an exact, self-describing version pin.
- Supporting data: Chrome `.pak` locale resources, the Google Sans font
  family, a V8 `snapshot_blob.bin`, and a 10.5 MB `icudtl.dat`.
- `dogfood`, `setup` and `watchdog` are tiny stub files (8–16 bytes),
  the same `.dummy` pattern used elsewhere on the TV.

## OEM bridge layering

`cast_shell` and `process_manager` carry RPATH
`/oem_cast_shlib:$ORIGIN/lib:$ORIGIN`. A root symlink
`/oem_cast_shlib` points at `/system/oem_cast_shlib`, which holds 11
Vizio/OEM cast bridge libraries (avsettings, graphics, hotspot,
sys_info, widevine_ce_cdm, playready, oemcrypto, media, wifi,
cryptokeys, playready_sdk). Five of those names also exist inside
`/system/chrome/lib` as Google-built duplicates; the two copies are
different builds, and the OEM copy is the one that loads at runtime
because of the RPATH order. A Lumo Cast-replacement path would need to
decide which set to keep or reimplement.

## Why it matters to Lumo TV

The receiver is the only thing that answers Cast traffic. `cast_control_app`
in `/system/bin` wraps its state for the Vizio registry. Because the
receiver self-updates over Omaha, a firmware update can replace it
independently of everything else on the set — treat it as a moving
target when comparing versions, and record the build number in every
change record that touches cast behavior.

Nothing here authorizes disabling, replacing or updating the receiver on
the physical TV.
