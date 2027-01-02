# Roadmap

**English** · [Français](ROADMAP.fr.md)

Version 1.0.0 is the first public version: everything in it is listed in the
[README](README.md). This page lists what comes next. Nothing here has a date, and the order
may change with feedback ([issues](https://github.com/Palawizard/PalaClips/issues) welcome).

## 1. Compatibility tested on more systems

So far PalaClips has been tested on one PC (Windows 11, NVIDIA RTX 4070 Super, 1440p 240 Hz
plus two other screens), on a laptop (Intel UHD Graphics and RTX 4060) and in a Windows 11
virtual machine without a graphics card. Next:

- AMD (AMF) graphics cards: one user records with one ([#160](https://github.com/Palawizard/PalaClips/issues/160)),
  and the bitrate fix of 2.2.0 still has to be measured on such a card.
- Intel (Quick Sync) graphics chips: H.264 and HEVC work on the laptop above. Next: a game
  recorded that way, and Intel Arc cards.
- PCs with two graphics chips (integrated + dedicated): 2.3.0 first tries the one of the captured
  screen, and 2.3.1 moves to the other one if only that one has the chosen codec. Next: what it saves in a real game.
- Steam games in a window: recognized since 2.3.0, tried with a test program. Next: real games.
- Other Windows 11 versions and Windows Server 2022; display scaling from 100 to 200 %.
- More anti-cheats: tested with Easy Anti-Cheat (Fortnite); BattlEye and Vanguard to try.
- More audio setups: Bluetooth headsets, USB audio interfaces, virtual devices.

## 2. Windows 10 (2004 and later)

PalaClips needs Windows 11 today. Windows 10 version 2004 (build 19041) and later could work:

- Per-app audio capture is not officially documented before Windows 11, but it already works
  from build 19041: OBS (with the win-capture-audio plugin) and GStreamer rely on it.
- The yellow border Windows draws around a captured screen probably cannot be hidden on
  Windows 10.
- Testing needs a real Windows 10 machine. Since processor encoding (1.1.0), a virtual
  machine without a graphics card can be used too.

## 3. Markers

- A hotkey to drop a marker while recording or while the replay is running.
- Markers shown on the player's timeline, to jump straight to them.
- Export to DaVinci Resolve as a marker EDL, so they land on the editing timeline.

## 4. Other leads, to be decided

- Signing the installer (Authenticode) so Windows SmartScreen no longer warns.
- More interface languages than French, English, Spanish and Simplified Chinese.
- Long-run checks: memory over hundreds of saves and multi-hour sessions.

## Done

- **Version 2.4.0**: *Copy for Discord* on each clip compresses it to the limit of the Discord plan chosen at the
  first launch, then copies it.
- **Version 2.3.1**: the name and the card of each screen are shown, "Capturing" follows the window from one
  screen to another, and a codec that the default card lacks is encoded on the other card.
- **Version 2.3.0**: a Steam game is recognized in a window; on Automatic, the graphics card of the
  captured screen comes first.
- **Version 2.2.0**: clips can be joined without re-encoding, dragged to another app and handled several
  at a time; the state of the replay shows on every page; Replay & quality only shows the everyday settings,
  the others are under *Advanced*; the graphics card that captures and encodes can be chosen;
  interface and installer in Simplified Chinese.
- **Version 2.1.0**: failures have a sound of their own and a notification; the replay can arm when a game
  starts; the player gets full screen, typed trim times, a zoom, *Replace the original* and
  *Compress and copy*; the folder of the buffer on disk and the audio codec (AAC or Opus) can be
  chosen; the installer falls back to English and the logs are in English.
- **Version 2.0.0**: the interface is rewritten as a native app, without WebView2, and uses much
  less memory; interface and installer in Spanish; the Game track can follow an app you choose;
  the audio bitrate can be set; F1 to F11 work as hotkeys on their own.
- **Version 1.3.0**: the recording can have its own quality while the replay keeps running;
  Replay & quality estimates the size of clips and recordings; no more maximum of app tracks;
  settings changes show at once everywhere in the app.
- **Version 1.2.0**: Capture and Audio are pages of their own in the sidebar, with a warning
  when leaving a page with a change not applied yet; the clip can keep recording up to 10 min
  after the hotkey (another press extends it); videos are compressed to a target size (20 MB
  Discord, 50 / 500 MB Nitro or any size) from the Compress page, the gallery, the player or by
  dragging files from File Explorer.
- **Encoding on the processor (1.1.0)**: when no hardware encoder works, PalaClips encodes on
  the processor, in H.264 with the encoder built into Windows or in AV1 with SVT-AV1, with a
  warning about the load in game. Choose it in Settings → Hardware → Encoder.
