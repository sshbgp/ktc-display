# Contributing

Bug reports and pull requests are welcome. For a bug, please include your monitor model, graphics
card and Windows version.

## Before you open a pull request

```powershell
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

GitHub runs the same checks. None of them need a monitor.

## How the code is organised

| Part | What it does |
| --- | --- |
| `src/ddc/` | Messages to and from a monitor, and the list of setting codes |
| `src/monitor.rs` | Finds monitors, and runs one background worker for each |
| `src/menu/` | What is in the menu, and how to move around in it |
| `src/ui/` | The window, drawing, animation and tray icon |
| `src/storage.rs` | The text files saved next to the program |
| `src/diagnostics.rs` | The checks below |

The menu never waits for a monitor. It changes a shared state, and the worker sends it, reads it
back, and sends it again if the monitor missed it.

## Checks with a real monitor

These change settings briefly and put them back:

```powershell
ktc-display --self-test result.txt
ktc-display --key-test result.txt "Enter Right Down Right 7 3 Enter ?10"
```

`--key-test` presses keys, and `?10` writes down what the monitor reports for code 10. It does not
put anything back by itself.

These only read:

```powershell
ktc-display --timing result.txt
ktc-display --screenshot menu.bmp 2.1.2
```

Set `KTC_DISPLAY_NO_NVAPI=1` to test the normal Windows route on a PC with an NVIDIA card.

## Adding a code

1. Find it with **Add hidden setting**: change one thing with the monitor's buttons, and the app
   shows which code changed.
2. Check that changing it from the PC works, and that the monitor keeps the new value.
3. Add it to `src/ddc/codes.rs` and `src/menu/tree.rs`, and say in the pull request which model you
   tested.
4. If you tested a whole monitor, add a page for it in `docs/monitors/`, like the one for the
   [KTC H25X7](docs/monitors/ktc-h25x7.md).

Do not try unknown codes at random, because some start firmware updates. Never remove a code from
`NEVER_WRITE`.

Please do not add firmware, logos or code from monitor makers. An icon for your own use can go in
`private/app.ico`, which git ignores.
