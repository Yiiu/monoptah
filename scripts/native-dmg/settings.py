"""Finder layout for the manual installer (positions in points, not Retina pixels)."""

format = "UDZO"
files = [defines["app"]]
symlinks = {"Applications": "/Applications"}
background = defines["background"]
window_rect = ((160, 140), (568, 320))
icon_locations = {"Monoptah Native.app": (138, 148), "Applications": (430, 148)}
icon_size = 92
text_size = 12
hide_extensions = ["Monoptah Native.app"]
