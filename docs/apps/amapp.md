# amapp — app lifecycle manager and key router

`amapp` is the process supervisor for everything the user can launch.
It runs as:

```
amapp -R -C -f /system/misc/ApplicationList.xml -g tvApp
```

(verified from `/proc/<pid>/cmdline` on 2026-12-20). 440 functions in
the decompiled sweep; source file names visible in strings:
`amApp_mapp.c`, `amApp_mkey.c`, `amApp_mlayout.c`,
`amApp_mmanager.c`.

## Responsibilities

- **Registry.** Parses `ApplicationList.xml` ("amapp: Parsed
  application file") into fixed 0x2040-byte app records (capped at 30:
  "app count is more than APPLISTSIZE = 30!"). The registry defines 14
  `<Application>` entries — 15 `AppName` values, because
  `cast_control_app` nests a `cast_shell` SubApplication — and 101
  `GHotKey` remote-key routes; see [the inventory](index.md).
- **Key routing.** `amapp_keyhandle_addhotkey`, `amapp_init_keyhandle`,
  `amapp_InitAllKeyGrab` implement the router: 100 hotkeys go to
  `sysapp`, one (KeyId `0x10005B`) to `mmapp` (not running at sample
  time). `amapp_keyhandle_addAppEvent` forwards app-scoped key events.
  Volume, mute, Input, Info and the microphone key visit
  [the browser first](browser-stacks.md#remote-keys).
- **Process supervision.** "sawman process_added/removed" logging,
  `AmAppCheckAppProcessState`, `amapp_CheckAppState_Timer*` — it watches
  registered apps, kills and restarts them ("APPHANDLING: Killed app %s
  with pid %d"), and tracks focus/resource state
  (`AppHasFocus`, `AppHasRes`, `AppLaunch`, `AppStopByItself`).
- **Activity state machine.** The `ACT_*` states (`ACT_Started`,
  `ACT_Created`, …) gate launches: "Application is already ACT_Started
  state, so ignore ACT_Created." Resource allocation is logged per
  appid/clientid ("Allocate resource %d to %s").
- **Leaving an app.** When something else comes to the front, amapp only
  tells the previous app that it is stopped. It ends an app itself only
  when it is asked to. Each app decides what "stopped" means. YouTube's
  player does nothing while it still holds the picture, and closes itself
  once the picture goes to another app. Netflix can wait in the background.
  `Resident` in the registry does not keep an app open: amapp starts such
  an app with the TV, and can start it again after it has ended. This is
  read in the code and not recorded. Lumo's plan is to
  [keep apps open](../roadmap.md#keep-apps-open).
- **Launch helpers.** Runs `amapp_search.sh %s %s` to resolve apps, and
  after launching a cast receiver: "amApp: After LaunchApp
  cast_receiver". Suspend scripts live in the
  `DefaultSuspendFolderName` (`. /system/misc/`).
- **Power.** `amapp_autopower_enabled`, `amapp_suspend`, and the
  registry's `DefaultConfirmTimeOut` (20 s) govern the power-off
  confirmation wait that [apps.md](../apps.md) discusses.

## Why it matters for Lumo

Every lumo-initiated launch of a stock app goes through amapp's key
handling and activity checks. A launch that "does nothing" on the remote
is first an amapp question (hotkey route, focus state, ACT_ state), not
a browser question. The [remote notes](../remote.md) and
[lumo-remote](../../AGENTS.md) compatibility work should assume amapp is
in the path.
