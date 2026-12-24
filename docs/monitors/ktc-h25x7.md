# KTC H25X7

This is the monitor KTC Display was developed and tested on. The codes were read
from a real H25X7. The self-test tries one change per setting, not every option in the lists.
Firmware versions can differ, so yours may behave slightly differently.

## The monitor

| | |
| --- | --- |
| Size | 24.5 inches (54 × 31 cm picture) |
| Panel | Fast IPS |
| Resolution | 1920 × 1080 |
| Refresh rate | 360 Hz, or 400 Hz with overclock |
| Inputs | 2 × HDMI, 2 × DisplayPort |
| Name in Windows | `H25X7`, hardware ID `SKG2505` |

## Set it up

1. In the monitor's own menu, open **Advanced settings** and turn on **DDC/CI**.
2. Open KTC Display and press <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>M</kbd>.
3. If no settings appear, right-click the icon next to the clock and choose **Refresh**.

## What only the monitor's buttons can change

| Setting | What the PC sees |
| --- | --- |
| Overclock | Code E3 always reports "off" |
| Low input lag | No code was found for it |
| MPRT | Code E1 can be read but not changed |
| DDC/CI | Has to be on for the app to work at all |

## Settings and codes

Codes are in hexadecimal. **Tested** means the app's self-test changed the setting, read the new
value back, and restored it. The others are left out of that test because they can blank the screen,
change other settings or cannot be changed.

### Display

| Setting | Code | Values | Tested |
| --- | --- | --- | --- |
| Picture mode | DC | 1 User, 2 Movie, 3 Photo, 4 ECO, 5 Reader, 6 RTS, 7 FPS | No |
| Brightness | 10 | 0–100 | Yes |
| Contrast | 12 | 0–100 | Yes |
| Sharpness | 87 | 0–10, shown as 0–100 in steps of 10 | Yes |
| Black equalizer | 2E | 0–100 in steps of 5 | Yes |
| Aspect ratio | DB | 0 Full, 1 16:9, 2 4:3 | No |
| Colour space | F1 | 0 Native, 1 sRGB, 2 DCI-P3 | No |
| Black level red, green, blue | 6C, 6E, 70 | 0–255 | Yes |

### Colors

| Setting | Code | Values | Tested |
| --- | --- | --- | --- |
| Colour temperature | 14 | 1 Normal, 2 Warm, 3 Cool, 4 User | No |
| User colour red, green, blue | 16, 18, 1A | 0–100 | Yes |
| Gamma | 72 | 0 Off, 1 1.8, 2 2.0, 3 2.2, 4 2.4 | Yes |
| Low blue light | FB | 0, 25, 50, 75 or 100 | Yes |
| Saturation: red, yellow, green, cyan, blue, magenta | 59–5E | 0–100 | Yes |
| Hue: same six colours | 9B–A0 | 0–100 | Yes |

### Gaming setup

| Setting | Code | Values | Tested |
| --- | --- | --- | --- |
| FreeSync / G-Sync | CF | 0 Off, 1 On | No |
| Overdrive | E0 | 1 Off, 2 Standard, 3 Advanced, 4 Ultra fast, 5 Dynamic | Yes |
| Crosshair | D8 | 0 Off, 1–6 | Yes |
| FPS counter | E4 | 0 Off, 1 On | Yes |
| Game timer | AF | 0 Off, 1 15 min, 2 30 min, 3 45 min, 4 60 min, 5 90 min | Yes |
| DCR | F3 | 0 Off, 1 On | No |

### Advanced settings, input and system

| Setting | Code | Values | Tested |
| --- | --- | --- | --- |
| HDR | E9 | 0 Off, 1 On | No |
| Menu colour | BE | 0 Orange, 1 Blue, 2 Red, 3 Green | Yes |
| Input | 60 | 0F DisplayPort 1, 10 DisplayPort 2, 11 HDMI 1, 12 HDMI 2 | No |
| Volume | 63 | 0–100 | Yes |
| Sound | 8D | 0 On, 1 Muted | No |
| Power light | EA | 0 or 1 | Yes |
| Menu closes after | 3F | 5–60 seconds | No |
| Menu transparency | A7 | 0–5, for 0% to 100% | Yes |
| Menu position left/right, up/down | 90, AD | 0–100 | Yes |

## Things that work differently from other monitors

- **Overdrive counts from 1.** Off is 1, not 0.
- **Volume uses code 63.** The standard volume code, 62, gives no answer.
- **Changing the volume unmutes the sound.**
- **Hue uses code 9B–A0.** The standard hue code, 90, moves the monitor's menu left and right.
- **The current input is not reported.** Code 60 always reads 0, so the app cannot show which input
  is in use.
- **Some settings report late.** The crosshair and FPS counter take about 0.4 seconds to show their
  new value.
- **The list of supported settings is incomplete.** The monitor's own capabilities text leaves out
  most of the codes on this page.

## Codes never to write

The app blocks codes 7B, 82, CC, DD, DE and E7. They are known or believed to be for firmware
updates, factory settings or calibration. Do not send them with other tools either.

## Found something different?

[Open an issue](https://github.com/sshbgp/ktc-display/issues) with your monitor's model and what you
saw.
