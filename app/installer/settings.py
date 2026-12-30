# The window a person opens with a double click (tools/make_installer.sh, dmgbuild).
app = defines["app"]
files = [(app, "Kode Emu.app")]
symlinks = {"Applications": "/Applications"}
# No hide_extensions: that is written on the app itself, whose signature is then
# refused by a strict check. A Mac does not show ".app" unless told to.
icon = "app/icons/icon.icns"
background = "app/installer/background.png"  # and background@2x.png beside it
window_rect = ((200, 200), (640, 400))
icon_size = 120
text_size = 13
icon_locations = {"Kode Emu.app": (170, 180), "Applications": (470, 180)}
format = "ULMO"  # the smallest one; any Mac the app runs on opens it
