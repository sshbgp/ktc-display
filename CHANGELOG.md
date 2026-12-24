# Changelog

This project follows [Semantic Versioning](https://semver.org).

## 2.0.0

- Rewritten in Rust. It uses about 5 MB of memory instead of 26 MB.
- Reads a monitor about five times faster on NVIDIA cards.
- Reads the monitor again each time the menu opens, so changes made with its buttons show up.
- Waits longer for settings that are slow to report, such as the crosshair.
- Shows the right sound setting after the volume changes.

## 1.0.0

- First version, written in C#. It was never published.
