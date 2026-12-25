# Getting started on Linux

*[← Back to README](../README.md) · [All docs](../README.md#documentation) · [macOS](getting-started.md) · [Windows](getting-started-windows.md)*

This guide goes from a fresh Ubuntu desktop to the full hands-free loop:
hold a trigger, speak, hear Claude answer. It takes about ten minutes,
most of it building whisper.cpp and downloading the speech model. Other
distributions work the same way with their own package names.

## Requirements

- A 64-bit desktop with glibc 2.35 or newer (Ubuntu 22.04 and later,
  Debian 12, Fedora 36 and later), on X11 or Wayland. What works on which
  desktop is in the [probe table](windows-linux.md#linux-what-works-on-which-desktop).
- The `claude` CLI installed and logged in: `claude` should work in a new
  terminal. See the [Claude Code docs](https://docs.claude.com/claude-code).
- Optionally, a controller (see [Pairing a controller](#pairing-a-controller)).
  Every control also works from the [keyboard and mouse](windows-linux.md#keyboard-shortcuts).

## Installing

From the project's GitHub **Releases** page:

- **Ubuntu and Debian:** download `PowerUp_<version>_amd64.deb`, then
  ```sh
  sudo apt install ./PowerUp_*_amd64.deb
  ```
  The install prints how to add the controller rule (next section). It
  also pulls in speech-dispatcher (spoken replies) and `pulseaudio-utils`
  (the microphone) where they are missing.
- **Other distributions:** download the `.AppImage`, then
  `chmod +x PowerUp_*.AppImage` and run it. Install `speech-dispatcher`
  and `pulseaudio-utils` (or `pipewire`'s `pw-record`) from your
  distribution.

## Controller permissions (udev)

Xbox pads and most gamepads work as they are. For a DualSense's light bar
and rumble, install PowerUp's udev rule once:

```sh
sudo cp /usr/share/powerup/udev/70-powerup-controllers.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger
```

With the AppImage, copy the rule from `packaging/linux/` in the
repository instead. Then unplug the controller and plug it in again.
PowerUp's Settings → Devices says if a controller still can't be opened,
and why.

## Setting up dictation

Dictation runs on your computer with whisper.cpp; nothing you say leaves
the machine.

1. Build `whisper-cli` (it takes a few minutes):
   ```sh
   sudo apt install build-essential cmake git
   git clone https://github.com/ggml-org/whisper.cpp
   cmake -S whisper.cpp -B whisper.cpp/build
   cmake --build whisper.cpp/build -j --config Release
   mkdir -p ~/.local/bin && cp whisper.cpp/build/bin/whisper-cli ~/.local/bin/
   ```
   `~/.local/bin` is on Ubuntu's PATH from your next login (or run
   `source ~/.profile` and start PowerUp from that terminal).
2. In PowerUp, click **Voice** under **Settings** at the bottom of the
   window (Ctrl+, opens the last Settings drawer you used),
   and choose **Download** next to a model: `base` (about 150 MB) is
   quicker, `small` (about 490 MB) hears better.

## Pairing a controller

Open **Settings → Bluetooth**, turn it on, and put the pad in pairing mode.
PowerUp shows the same steps above the picture whenever no controller is
connected, and PowerUp's **Settings → Devices** always has a **Pair a
Controller** row. Its **Open Bluetooth Settings** button opens your
desktop's Bluetooth panel: GNOME's or COSMIC's Settings, KDE's System
Settings, or blueman, your own desktop's first. When none of them is
installed the button is off, and `bluetoothctl` (then `scan on`, `pair`,
`connect`) does the same in a terminal.

- **DualSense (PS5):** hold **PS** and **Create** (left of the touchpad)
  until the light bar flashes, then pick "Wireless Controller". A USB-C
  cable works too.
- **Xbox:** hold the small **pair** button on the pad's top edge until the
  Xbox button flashes quickly, then pick "Xbox Wireless Controller".
- **Any other gamepad:** put it in pairing mode as its manual says.

## First run

1. Click **Choose Project Folder…** at the top of the window and pick
   your project folder, or paste its full path (for example
   `/home/you/code/my-app`) into the project card beside the picture and
   choose **Use This Folder**. Claude Code starts there.
2. **The hands-free loop.** Hold **R2** (RT on an Xbox pad) and say "List
   the files in this project". Let go: what you said is sent, and the reply
   is read aloud and shown on the **Last reply** card. Press **Triangle**
   (Y) to stop the voice, and **Cross** (A) to approve when Claude asks. The
   **Activity** feed under the card says what each press did, and clicking a
   button on the picture changes what it does. The window is not a chat; the
   whole conversation is saved per project
   ([Configuration](configuration.md#transcript-history)).
3. No controller? **Ctrl+Shift+D** starts and stops the same loop from the
   keyboard while PowerUp's window is in front. To talk from any app, pick
   the **Shortcuts** chip, record a shortcut such as Ctrl+Alt+P and give
   it Talk to Claude: hold it, speak, let go
   ([Your own keyboard shortcuts](controls.md#your-own-keyboard-shortcuts);
   on Wayland your desktop asks you to confirm it).

## Next steps

- [Buttons and controls](controls.md).
- [Windows and Linux](windows-linux.md): typing into other apps on X11
  and Wayland, the F13–F24 keys, the media keys, your own shortcuts, and
  cmux.
- [Remote Control](remote-control.md#windows-and-linux): drive a Claude
  Code session you run yourself in a terminal or in cmux. What your
  desktop allows is in the
  [Linux matrix](windows-linux.md#linux-what-works-on-which-desktop).
- [Troubleshooting](troubleshooting.md#linux).
