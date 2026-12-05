"""Finder layout for the manual installer (positions in points, not Retina pixels)."""

format = "UDZO"
files = [defines["app"]]
symlinks = {"Applications": "/Applications"}
background = defines["background"]
window_rect = ((160, 140), (568, 320))
icon_locations = {"Monoptah Native.app": (138, 148), "Applications": (430, 148)}
icon_size = 92
text_size = 12
# Leave extension visibility to Finder. Setting it on the bundle writes FinderInfo
# after signing, which makes codesign --verify --strict reject the installed app.
