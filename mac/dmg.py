# The installer window, read by dmgbuild (see build-dmg.sh).
files = ["dist/Manga Translator.app"]
symlinks = {"Applications": "/Applications"}
icon = "icons/icon.icns"
background = "mac/background.tiff"
window_rect = ((240, 180), (600, 408))
default_view = "icon-view"
icon_size = 112
text_size = 13
icon_locations = {
    "Manga Translator.app": (150, 190),
    "Applications": (450, 190),
    # Out of view for people whose Finder shows hidden files.
    ".background.tiff": (150, 700),
    ".VolumeIcon.icns": (300, 700),
    ".DS_Store": (450, 700),
}
format = "UDZO"
