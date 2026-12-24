<div align="center">

<img src="assets/logo.svg" alt="" width="110">

# KTC Display

**Your monitor's menu, on your keyboard and mouse.**

A small, fast Windows app for the [KTC H25X7](docs/monitors/ktc-h25x7.md), other KTC gaming monitors
and other DDC/CI monitors.

[![CI](https://github.com/sshbgp/ktc-display/actions/workflows/ci.yml/badge.svg)](https://github.com/sshbgp/ktc-display/actions/workflows/ci.yml)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-C400CC)
![Written in Rust](https://img.shields.io/badge/written%20in-Rust-C400CC)
[![MIT license](https://img.shields.io/badge/license-MIT-C400CC)](LICENSE)

[**Download**](https://github.com/sshbgp/ktc-display/releases/latest) ·
[Get started](#get-started) ·
[Supported monitors](#supported-monitors) ·
[Contribute](CONTRIBUTING.md)

<img src="docs/menu.png" alt="The full menu, open on the overdrive setting" width="800">

</div>

> [!NOTE]
> This is an unofficial project. It is not made, approved or supported by KTC, and its icon is not
> KTC's logo.

## Features

- **Your settings in one place.** Brightness, contrast, sharpness, colours, input, volume and
  presets.
- **Made for gaming.** Picture mode, overdrive, FreeSync, HDR, black equalizer, crosshair, FPS
  counter and game timer on KTC monitors.
- **Exact values.** Drag a slider, or type the number you want.
- **Finds hidden settings.** Change something with the monitor's buttons, and the app can add it to
  the menu.
- **Easy to undo.** **Presets > Original** puts back the values from the first time you ran it.
- **Light.** One 400 KB file, about 5 MB of memory, and no processor use while idle.
- **Private.** It never connects to the internet and does not need administrator rights.

<table>
  <tr>
    <td width="50%"><img src="docs/slider.png" alt="The brightness slider with a box to type a number"></td>
    <td width="50%"><img src="docs/colors.png" alt="The colour settings"></td>
  </tr>
  <tr>
    <td align="center">Drag, scroll or type an exact value</td>
    <td align="center">Colour temperature, gamma, saturation and hue</td>
  </tr>
</table>

## Get started

1. Turn on **DDC/CI** in the monitor's own menu.
2. [Download `ktc-display.exe`](https://github.com/sshbgp/ktc-display/releases/latest) and put it in
   its own folder. There is nothing to install.
3. Open it, then press **Ctrl+Alt+M** whenever you want the menu.

Windows may warn you the first time, because the app is not signed. You can compare the file with
the SHA-256 checksum on the download page, or [build it yourself](#build-it-yourself).

<div align="center">
<img src="docs/quick.png" alt="The quick menu with mode, overdrive, brightness and black equalizer" width="640">
</div>

| Key | Action |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>M</kbd> | Open or close the menu |
| <kbd>↑</kbd> <kbd>↓</kbd> <kbd>←</kbd> <kbd>→</kbd> | Move, or adjust a slider |
| <kbd>Page Up</kbd> <kbd>Page Down</kbd> | Adjust by 10 |
| <kbd>0</kbd>–<kbd>9</kbd>, then <kbd>Enter</kbd> | Set an exact value |
| <kbd>Enter</kbd> | Confirm |
| <kbd>Esc</kbd> | Back, or close |
| <kbd>Tab</kbd> | Next monitor |

The app saves two small text files per monitor next to itself: the original values, and the settings
you added.

## Supported monitors

| Monitor | Status |
| --- | --- |
| [**KTC H25X7**](docs/monitors/ktc-h25x7.md) | Developed and tested on this model. See its [full guide and code list](docs/monitors/ktc-h25x7.md) |
| Other KTC monitors | Should work, but codes can differ between models |
| Other DDC/CI monitors | Standard settings only |

It needs 64-bit Windows 10 or 11. The blurred background needs Windows 11.

Does it work on yours? [Open an issue](https://github.com/sshbgp/ktc-display/issues) with the model
name.

## Good to know

- On the H25X7, overclock, low input lag and MPRT cannot be changed from a PC. Use the monitor's
  own buttons for those.
- The menu is only in English, and screen readers cannot read it yet.
- The app never changes the monitor's firmware. Codes known to be for firmware updates and factory
  settings are blocked in [`src/ddc/codes.rs`](src/ddc/codes.rs).
- Changes that can blank the screen or erase settings ask for a second press.

<details>
<summary><b>Why it is fast</b></summary>
<br>

Windows waits about 50 ms for every monitor message. On NVIDIA cards this app uses NVIDIA's own
driver interface (NVAPI) instead, and checks each reply so it only waits longer when it has to.

| Reading 45 settings on an H25X7 | Time |
| --- | --- |
| Normal Windows route | 2.8 s |
| NVIDIA route | 0.5 s |

Other graphics cards use the normal Windows route.

</details>

## Build it yourself

Install [Rust](https://rustup.rs) with the Microsoft C++ build tools, then:

```powershell
git clone https://github.com/sshbgp/ktc-display.git
cd ktc-display
cargo build --release
```

The app is `target\release\ktc-display.exe`. If the linker cannot open a file, move the project to a
folder with a shorter path.

## Contributing

Bug reports, new monitors and pull requests are welcome. Start with
[CONTRIBUTING.md](CONTRIBUTING.md).

## Credits and license

The KTC codes build on the
[KTC M27P6S Control Center](https://github.com/DenSwitch/KTC-M27P6S-Control-Center) by DenSwitch.

Released under the [MIT license](LICENSE). KTC, NVIDIA and other names belong to their owners.
