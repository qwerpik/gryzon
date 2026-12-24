<img src="packaging/io.github.qwerpik.gryzon.svg" width="96" alt="">

# Gryzoń

Settings and battery level for ATK and VXE wireless mice on Linux. It is a native app written in Rust, with a widget for the [Omarchy](https://omarchy.org) bar. No browser, no Electron, no account.

![The home page: battery at 65%, DPI, polling rate and sleep timer](docs/home.png)

*Gryzoń* is Polish for rodent. Say it "GRIH-zone", more or less.

## What it does

- Shows the battery level, the voltage and a chart of the last 30 days. After a few percent it works out how many days you have left at your own pace.
- Changes DPI (up to 8 stages, as high as the sensor goes), polling rate up to 8000 Hz, lift-off distance, debounce, sleep timer, sensor mode, rotation, motion sync, ripple control and angle snapping.
- Gives the buttons other jobs: clicks, scrolling, DPI, media keys, and shortcuts such as copy and paste. They are stored in the mouse, so they work on any computer. It refuses to leave you without a left click.
- Reminds you to charge at 30%, 20% and 10%, and during Do Not Disturb too if you turn that on.
- Follows your Omarchy theme while it runs, light or dark, in English or Polish.

| | |
|---|---|
| ![DPI stages](docs/dpi.png) | ![Sensor settings](docs/sensor.png) |
| ![Button assignment](docs/buttons.png) | ![Light theme in Polish](docs/light.png) |

## In the bar

![65% and a mouse icon in the bar](docs/bar.png)

Click it for a card with the battery and your DPI stages. Right click opens the app.

<img src="docs/card.png" width="322" alt="The card: battery, days left, DPI stages">

These mice switch themselves off when they lie still, to save battery. Mine came set to 10 seconds. You choose the time, from 10 seconds to 4 minutes, and the bar never keeps the mouse awake. It asks the USB receiver whether the mouse is awake, which the mouse does not notice, and reads the battery when the mouse wakes, when something changes, and every five minutes while you use it. While the mouse sleeps, the bar keeps the last level.

## Install

Download the archive from [Releases](https://github.com/qwerpik/gryzon/releases), unpack it and run:

```sh
./install.sh
```

It copies the program to `~/.local/bin`, adds a menu entry and, on Omarchy, puts the widget on the bar. It asks for your password once, for a udev rule that lets you reach the mouse without root. `./install.sh --uninstall` takes everything away again.

To build it yourself, install Rust 1.97 or newer and the development files of Wayland, xkbcommon and fontconfig, then run the same script in a clone of this repository.

## Which mice

I tested every setting on one mouse, the **ATK A9 Ultimate +** (sensor PAW3955 Master, 8K receiver `373b:1278`), over its receiver. I have not tried the cable yet.

Gryzoń knows 161 ATK and VXE models that speak the same protocol, including the A9, F1, X1, R1 and Dragonfly families. They should work, and every change is read back from the mouse before the app calls it done. Please open an issue with the output of `gryzon status` and tell me how it went.

What does not work:

- Mice with the newer 64-byte protocol. For those, use [atk-control](https://github.com/NasirA1991/atk-control), which supports both.
- DPI on the PAW3311, PAW3315 and Core 26K sensors, which use a table I have not decoded. Everything else on those mice is there.
- Lighting and macros.

A model that is not in the list is read-only.

## Command line

```console
$ gryzon battery
65%
$ gryzon stage next
$ gryzon dpi 3 1600
$ gryzon set polling 4000
$ gryzon button forward play-pause
$ gryzon status --json
```

`gryzon stage next` is handy as a keyboard shortcut. `gryzon watch` prints a line of JSON whenever something changes, so you can feed Waybar or any other bar.

## How it works

The mouse takes 17-byte reports on a vendor HID interface and keeps its settings in a small memory. `src/proto.rs` describes the frames, the checksums and the DPI encodings, with tests made from bytes captured from a real mouse. `src/mouse.rs` has the memory map in use.

The window is drawn with [Slint](https://slint.dev). `cargo run --features snapshot -- snapshot shots` renders every page to PNG files without opening it, which is how the pictures above were made.

## Thanks

To the [atk-control](https://github.com/NasirA1991/atk-control) project, whose model table and protocol notes saved me a lot of time.

Gryzoń is free software under the [GPL 3.0 or later](LICENSE). [NOTICE](NOTICE) lists the parts made by others. This project has nothing to do with ATK or VXE.
