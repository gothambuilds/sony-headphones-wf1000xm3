# Sony Headphones

Desktop app to control Sony headphones over Bluetooth from Windows, no phone needed. Designed for and tested with the **WF-1000XM3**.

<p align="center">
  <img src="docs/principal.png" alt="Main screen: battery level of each earbud and the case, and noise control" width="32%">
  <img src="docs/ecualizador.png" alt="Five-band equalizer with Clear Bass" width="32%">
  <img src="docs/ajustes.png" alt="Settings: connection, alerts, start with Windows and keyboard shortcut" width="32%">
</p>

> The app's interface is currently available in Spanish only.

## Features

- **Battery level** of each earbud and the case, with a Windows notification at 20%.
- **Noise control:** noise cancelling, ambient sound with adjustable level and voice focus, wind noise reduction, or off.
- **Equalizer:** Sony's presets, plus a manual five-band curve with Clear Bass.
- **DSEE HX**, touch controls for each side, pause when an earbud is removed, and power off from the PC.
- **Player:** play, pause and skip whatever is playing on Windows.
- **Direct connection** to the last headphones used, without searching every time.
- **System tray:** battery level and quick noise mode switching.
- **Optional:** global keyboard shortcut to switch noise modes, start with Windows, and keep running in the background.

The controls show what the earbuds report, and every change is confirmed by reading it back.

## Install

1. Download the installer from the [`instalador`](instalador) folder and run it. If an older version is installed, it is replaced automatically.
2. Pair the headphones in Windows, under **Settings > Bluetooth & devices**.
3. Open the app and select them. Next time it connects on its own.

The installer is not signed, so Windows may show a SmartScreen warning. If you prefer, you can [build it yourself](#build).

The headphones accept only one control app at a time. If they don't connect, close the Sony app on your phone.

## Compatibility

| Model | Status |
|---|---|
| WF-1000XM3 | Tested with real earbuds on Windows 11 |
| WF-1000XM4, WF-1000XM5 | Not tested in this version |
| WH-1000XM3, XM4, XM5, XM6 | Not tested in this version |

Reading the current settings, the manual curve, wind noise reduction, touch controls, automatic pause, power off and the keyboard shortcut are only available on the WF-1000XM3.

The Linux code comes from the original project and has not been tested. On macOS, the Bluetooth connection is not implemented.

## Build

You need:

- [Bun](https://bun.sh)
- [Rust](https://rustup.rs)
- Visual Studio Build Tools, with **Desktop development with C++**

```bash
bun install
bun run tauri dev                      # development
bun run tauri build --bundles nsis     # installer
```

The installer is created in `src-tauri/target/release/bundle/nsis`.

To run the checks:

```bash
bun run check
cd src-tauri && cargo test --lib
```

## Project structure

| Path | Contents |
|---|---|
| `src/` | User interface (Svelte 5, TypeScript and Tailwind) |
| `src-tauri/src/lib.rs` | Commands, system tray and app startup (Tauri 2) |
| `src-tauri/src/background.rs` | Automatic connection and battery alerts |
| `src-tauri/src/media.rs` | Windows media player control |
| `src-tauri/src/bluetooth/` | Bluetooth RFCOMM connection for each platform |
| `src-tauri/src/protocol/` | Sony protocol; the WF-1000XM3 code is in `wf1000xm3.rs` |
| `src-tauri/installer-hooks.nsh` | Automatic updates in the installer |

## Credits

- Based on [ibatra/sony-headphones-client](https://github.com/ibatra/sony-headphones-client) by ishaan, released under the MIT license.
- [Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge): protocol reference for the WF-1000XM3.
- [mos9527/SonyHeadphonesClient](https://github.com/mos9527/SonyHeadphonesClient): protocol reference used by the original project.

Unofficial project, not affiliated with Sony. Sony and its product names are trademarks of their respective owners.

## License

MIT
