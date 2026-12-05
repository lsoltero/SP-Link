-- dmg-backdrop.applescript -- set the disk image's backdrop again, with the
-- image mounted where a user will mount it.
--
--     osascript packaging/macos/dmg-backdrop.applescript "<volume name>"
--
-- SPKeyGen's (packaging/macos/dmg-backdrop.applescript, SPKeyGen BENCH #281),
-- for the same fault: Luis, 30 Nov 2026, "the banner is not showing at times".
-- Run by make-dmg.sh only, after create-dmg has laid the window out on its
-- scratch mount and left the image writable, and with that image mounted at
-- /Volumes/<volume name>. Finder then records the backdrop at that mount.
-- The colour first, then the picture: the view options change twice, so Finder
-- writes the .DS_Store anew rather than keeping the alias it has. The icon
-- positions and the window are create-dmg's and are not touched.
on run argv
	set volName to item 1 of argv
	tell application "Finder"
		tell disk volName
			open
			set opts to the icon view options of container window
			set background color of opts to {65535, 65535, 65535}
			set background picture of opts to file ".background:dmg-background.tiff"
			close
			open
			update without registering applications
			delay 2
			close
		end tell
	end tell
end run
