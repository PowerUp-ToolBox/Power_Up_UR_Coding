# Community testing: controllers

*[← Back to README](../README.md) · [All docs](../README.md#documentation)*

PowerUp's maintainer owns a DualSense and nothing else. Every other
controller is checked by people who have one. If you do, the checklist
for your pad below takes about ten minutes. Post the results on the
tracking issue for your pad or open a
[device request](https://github.com/PowerUp-ToolBox/Power_Up_UR_Coding/issues/new?template=device_request.yml)
and say "checklist report" in the title.

Before you start: quit any game or app that uses the controller, pair the
pad (the **Pair your controller** card in PowerUp's sidebar has the steps,
with a picker for your kind of pad), and open PowerUp. Copy the list into
your report and tick what worked. Write down anything that didn't, and
how it went wrong.

Always include:

- macOS version (Apple menu → About This Mac)
- PowerUp version, or the commit you built
- the controller's exact name as **System Settings → Bluetooth** shows it
- Bluetooth or USB

## Xbox controller

PowerUp should treat the pad as an **Xbox Controller** (profile `xbox`).

- [ ] The sidebar names the pad, with no "DualSense" badge.
- [ ] **Settings → Buttons** opens on **Xbox**, marked "In use", and lists
      A, B, X, Y, the D-pad, LB, RB, LT, RT, both stick clicks, View, Menu
      and the Xbox button, with Xbox glyphs (no ✕ ○ □ △).
- [ ] The sidebar's **Controls** card and **All Buttons…** sheet show the
      same names and glyphs.
- [ ] Hold **RT**, say "hello", release: the words are sent to Claude.
- [ ] Hold **LT**, say "hello", release: the words land in the prompt box,
      not sent. **LB** sends the prompt box.
- [ ] **A** approves a permission prompt and **B** interrupts a running
      turn.
- [ ] Holding **RT** and then pressing **LT** cancels the recording, and the
      pad buzzes twice (skip if your pad has no rumble).
- [ ] Each D-pad direction sends its prompt (see
      [Buttons & controls](controls.md#xbox-controller)).
- [ ] Remap **Y** to something else in **Settings → Buttons**. It works, and
      the **DualSense** tab is unchanged.
- [ ] **Reset to Defaults** on the Xbox tab brings back the Xbox layout.
- [ ] The **Xbox button** does nothing in PowerUp by default. If you map an
      action to it, write down whether it fires or macOS takes it first.
- [ ] Unplug or switch off the pad mid-hold of RT: the recording ends and
      is sent; PowerUp shows "No Controller".

## Other gamepads

Any pad that is neither a DualSense nor an Xbox pad (8BitDo, Nintendo
Switch Pro, MFi pads, …) should be a **Gamepad** (profile
`generic-gamepad`) with numbered buttons.

- [ ] The sidebar names the pad, with no "DualSense" badge.
- [ ] **Settings → Buttons** opens on **Other gamepad**, marked "In use",
      and lists Buttons 1–6, the D-pad, both triggers, both stick clicks,
      Select, Start and Home.
- [ ] Write down which physical button is **Button 1** (bottom), **2**
      (right), **3** (left) and **4** (top) on your pad. On a Nintendo
      layout the letters are swapped, and that's expected.
- [ ] Hold the **right trigger**, speak, release: the words are sent.
- [ ] Hold the **left trigger**, speak, release: the words land in the
      prompt box. **Button 5** (left shoulder) sends it.
- [ ] **Button 1** approves a permission prompt and **Button 2** interrupts.
- [ ] Remapping a button works and leaves the DualSense and Xbox tabs
      unchanged; **Reset to Defaults** restores the layout.
- [ ] **Home** does nothing by default; if you map it, note whether it
      fires.
- [ ] Note any button that never reaches PowerUp (press it with
      **Settings → Buttons** open and watch nothing happen when mapped).

## DualSense

The DualSense is the maintainer's pad, but reports from other macOS
versions are welcome: run the Xbox list above with PlayStation names
(R2 talks, L2 dictates, Cross approves, Circle interrupts) and add:

- [ ] The touchpad click cycles the permission mode.
- [ ] On macOS 27.2 and later the light bar does not follow PowerUp's
      status (expected: macOS no longer lets apps color it, #203).
