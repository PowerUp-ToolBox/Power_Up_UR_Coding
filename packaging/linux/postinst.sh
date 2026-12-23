#!/bin/sh
# The deb's post-install note (#182, DESIGN v2.48). It only prints: the
# udev rules give access to controllers (and, opted into, a virtual
# keyboard), so installing them is the person's choice, never silent.
cat <<'NOTE'

PowerUp is installed. To use a controller without running as root,
install its udev rule once, then reconnect the controller:

  sudo cp /usr/share/powerup/udev/70-powerup-controllers.rules /etc/udev/rules.d/
  sudo udevadm control --reload && sudo udevadm trigger

Wayland desktops without the Remote Desktop portal can type through a
virtual keyboard instead. That rule lets any program you run type into
every window, so read docs/windows-linux.md before installing it:
/usr/share/powerup/udev/71-powerup-uinput.rules

NOTE
exit 0
