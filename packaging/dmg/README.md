# Finder layout

The image opens to a 560 × 320 icon view. The arrow runs from NetGlobe to the Applications shortcut. The image volume must be named `NetGlobe` for Finder to resolve the background alias.

The release script copies these committed assets. To regenerate them in a Python virtual environment, run the following commands from the repository root.

```sh
python3 -m pip install ds-store==1.3.2 mac-alias==2.2.2
python3 packaging/dmg/generate.py
```

Mount the finished DMG on a Mac and verify the background, icon positions, Applications shortcut and readable labels on a Retina display.
