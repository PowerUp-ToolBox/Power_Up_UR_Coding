# Getting started on Windows

*[← Back to README](../README.md) · [All docs](../README.md#documentation) · [macOS](getting-started.md) · [Linux](getting-started-linux.md)*

This guide goes from a fresh Windows install to the full hands-free loop:
hold a trigger, speak, hear Claude answer. It takes about ten minutes,
most of it the speech model's download.

## Requirements

- Windows 10 or 11, 64-bit. Both come with the WebView2 runtime the app
  uses.
- The `claude` CLI installed and logged in: `claude` should work in a new
  PowerShell window. See the [Claude Code docs](https://docs.claude.com/claude-code)
  if you haven't set it up yet.
- Optionally, a controller (see [Pairing a controller](#pairing-a-controller)).
  Every control also works from the [keyboard and mouse](windows-linux.md#keyboard-shortcuts).

## Installing

1. From the project's GitHub **Releases** page, download
   `PowerUp-<version>-windows-x64.zip`.
2. Right-click the zip → **Extract All…**, into a folder of your own, such
   as `Documents\PowerUp`.
3. Double-click `powerup.exe`. The build isn't code-signed yet, so
   Windows shows **"Windows protected your PC"** (SmartScreen) the first
   time. Choose **More info**, then **Run anyway**. Windows remembers the
   choice for this file.

If **Run anyway** doesn't appear, right-click `powerup.exe` →
**Properties**, tick **Unblock** at the bottom of the General tab, choose
**OK**, and open it again.

## Setting up dictation

Dictation runs on your computer with whisper.cpp; nothing you say leaves
the machine.

1. From [whisper.cpp's releases](https://github.com/ggml-org/whisper.cpp/releases),
   download the Windows x64 zip (`whisper-bin-x64.zip`). Copy
   `whisper-cli.exe` **and the `.dll` files beside it** into the folder
   with `powerup.exe`.
2. In PowerUp, click **Voice** under **Settings** at the bottom of the
   window (Ctrl+, opens the last Settings drawer you used),
   and choose **Download** next to a model: `base` (about 150 MB) is
   quicker, `small` (about 490 MB) hears better. Nothing is downloaded
   until you choose it.

The first time you dictate, Windows may ask whether PowerUp can use the
microphone. Allow it. If it never asked and nothing is heard, see
[Troubleshooting](troubleshooting.md#windows).

## Pairing a controller

Open **Settings → Bluetooth & devices → Add device → Bluetooth**.
PowerUp shows the same steps above the picture whenever no controller is
connected, and PowerUp's **Settings → Devices** always has a **Pair a
Controller** row: its **Open Bluetooth Settings** button opens Bluetooth &
devices for you.

- **DualSense (PS5):** hold **PS** and **Create** (left of the touchpad)
  until the light bar flashes, then pick "Wireless Controller". A USB-C
  cable works too.
- **Xbox:** hold the small **pair** button on the pad's top edge until
  the Xbox button flashes quickly, then pick "Xbox Wireless Controller".
  A USB cable or the Xbox Wireless Adapter also works.
- **Any other gamepad:** put it in pairing mode as its manual says.

## First run

1. Click **Choose Project Folder…** at the top of the window and pick
   your project folder, or paste its full path (for example
   `C:\Users\you\code\my-app`) into the project card beside the picture
   and choose **Use This Folder**. Claude Code starts there.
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
   the **Shortcuts** chip, record a shortcut such as Ctrl+Alt+F9 and give
   it Talk to Claude: hold it, speak, let go
   ([Your own keyboard shortcuts](controls.md#your-own-keyboard-shortcuts)).

## Next steps

- [Buttons and controls](controls.md): the three core controls cover the
  whole voice loop.
- [Windows and Linux](windows-linux.md): what works on Windows today, the
  keyboard shortcuts, and the differences from the Mac app.
- [Remote Control](remote-control.md#windows-and-linux): drive a Claude
  Code session you run yourself in a terminal. PowerUp types into it with
  Windows' own SendInput, so it needs no permission; run PowerUp as
  administrator only if your terminal runs as administrator.
- [Troubleshooting](troubleshooting.md#windows).
