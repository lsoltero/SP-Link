# Makefile -- SP-Link's builds and installers, without having to remember the
# yarn, create-dmg, notarytool and gh lines.
#
# Modelled on RadarTrainer's Makefile, with the same habits:
#   - every recipe is commands you could type, and `make -n <target>` shows them;
#   - nothing outward-facing happens as a side effect of a build: `dmg` builds
#     and signs, `notarize` submits to Apple, `WinBuild` starts a GitHub run,
#     each asked for by name;
#   - the signing identity's NAME is here (it is public), the notarytool
#     profile's NAME is here (the password is in the keychain), and no secret
#     is in any file.
#
#   make app         the macOS release build (desktop/src-tauri/target/.../SP-Link.app)
#   make run         open it                       (a window on this screen)
#   make dmg         the app in a disk image, signed ad hoc   (build/dmg/)
#   make notarize    the image signed with Starpath's Developer ID (SIGN=1),
#                    submitted to Apple, stapled, checked     (Luis's)
#   make WinBuild    build the Windows installer on GitHub and fetch it
#   make WinSetup    fetch the newest Windows installer GitHub has built
#   make help        every target, with a word on each

VERSION := $(shell sed -n 's/^version *= *"\(.*\)"/\1/p' desktop/src-tauri/Cargo.toml | head -n 1)
APP     := desktop/src-tauri/target/release/bundle/macos/SP-Link.app
DMG_DIR := build/dmg
DMG     := $(DMG_DIR)/SP-Link-$(VERSION).dmg

# Sourced before yarn if it exists: a checkout's own settings (on Luis's Mac,
# the one that keeps the cargo, npm and yarn caches inside the checkout).
LOCAL_ENV ?= work/env.sh
WITH_ENV  := $(if $(wildcard $(LOCAL_ENV)),. ./$(LOCAL_ENV) &&,)

# **Signing is Luis's; every other build is ad hoc.** Nothing picks up the
# Developer ID by itself: an image is signed with it only when asked for.
#     make dmg                                    ad hoc (the default)
#     make dmg SIGN=1                             Starpath's Developer ID
#     make dmg CODESIGN_IDENTITY="<identity>"     that identity
#     make notarize                               SIGN=1, then submit (Luis)
STARPATH_IDENTITY := Developer ID Application: Starpath Corp (875RK4YTGK)
SIGN ?= 0
# `:=`, so `make notarize`'s own `$(MAKE) dmg SIGN=1` is not left with the
# empty CODESIGN_IDENTITY this file exports on an ad hoc run.
ifeq ($(SIGN),1)
CODESIGN_IDENTITY := $(STARPATH_IDENTITY)
endif
CODESIGN_IDENTITY ?=
export CODESIGN_IDENTITY
# The notarytool keychain profile's NAME (StarPilot's, the same Apple team),
# made once with `xcrun notarytool store-credentials`. Not exported:
# make-dmg.sh must not be able to submit to Apple.
NOTARY_PROFILE ?= notarytool-starpilot

# BUILD=0: make the image from the app already built, without rebuilding it
# (a rebuild replaces the app, even while it is open).
BUILD ?= 1
# STYLED=0: no window layout. The layout is made by scripting Finder, which
# opens a Finder window on this screen.
STYLED ?= 1

WIN_REF ?= $(shell git branch --show-current)
export WIN_REF

.PHONY: help version app run dmg package notarize WinBuild WinSetup background clean

help:
	@echo "SP-Link $(VERSION)"
	@echo
	@echo "  version        print the version (desktop/src-tauri/Cargo.toml)"
	@echo "  app            the macOS release build: $(APP)"
	@echo "  run            open it                       (a window on this screen)"
	@echo "  clean          remove build/ (the disk images)"
	@echo
	@echo "Packaging, macOS:"
	@echo "  dmg            app, then $(DMG), signed ad hoc"
	@echo "                 BUILD=0: from the app already built, without rebuilding"
	@echo "                 STYLED=0: no window layout (styling opens a Finder window)"
	@echo "                 SIGN=1: signed with Starpath's Developer ID instead (Luis's)"
	@echo "  notarize       dmg SIGN=1, then submit to Apple, staple, ask Gatekeeper"
	@echo "                 (packaging/macos/notarize.sh; DRY_RUN=1 checks and prints only)"
	@echo "                 Only with a clean tree, so the image is a commit."
	@echo "  package        = dmg"
	@echo "  background     redraw the disk image backdrop (tools/dmg_background.py; needs Pillow)"
	@echo
	@echo "Windows -- built on GitHub, fetched into Downloads/WinSetup/:"
	@echo "  WinBuild       start the windows workflow on $(WIN_REF) (pushed), wait, fetch its .msi"
	@echo "  WinSetup       fetch the newest successful run's .msi from $(WIN_REF)"
	@echo "                 (WIN_REF=<branch> for another)"
	@echo
	@echo "Signing -- names only; the keys and the password stay in the keychain:"
	@echo "  this run:  CODESIGN_IDENTITY=\"$(CODESIGN_IDENTITY)\"$(if $(CODESIGN_IDENTITY),, (empty: ad hoc))"
	@echo "  SIGN=1:    \"$(STARPATH_IDENTITY)\""
	@echo "  NOTARY_PROFILE=$(NOTARY_PROFILE)"

version:
	@echo "$(VERSION)"

# --- build -------------------------------------------------------------------

app:
	$(WITH_ENV) cd desktop && yarn tauri:build -b app

run:
	open "$(APP)"

# --- macOS packaging ---------------------------------------------------------

dmg: $(if $(filter 0,$(BUILD)),,app)
	packaging/macos/make-dmg.sh $(if $(filter 0,$(STYLED)),--unstyled) "$(APP)" "$(DMG_DIR)"

package: dmg

# **Notarizing is reachable from a build, never a side effect of one**: `dmg`
# is entirely local; this uploads the image to Apple under Starpath's
# account. Luis runs it.
notarize:
	@if [ -n "$$(git status --porcelain)" ]; then \
	   echo "error: make notarize wants a clean tree, so the image is a commit:" >&2; \
	   git status --short >&2; exit 1; fi
	@# The identity first, before a build that would need it.
	@ids="$$(security find-identity -v -p codesigning 2>&1)"; \
	case "$$ids" in *'"$(STARPATH_IDENTITY)"'*) ;; \
	*) echo "error: $(STARPATH_IDENTITY) is not in this Mac's keychain." >&2; \
	   echo "       security find-identity -v -p codesigning lists:" >&2; \
	   printf '%s\n' "$$ids" | sed 's/^/         /' >&2; \
	   echo "       Unlock the login keychain (security unlock-keychain) and run make notarize again." >&2; \
	   exit 1;; esac
	$(MAKE) dmg SIGN=1
	packaging/macos/notarize.sh "$(DMG)" "$(NOTARY_PROFILE)"

background:
	python3 tools/dmg_background.py

# --- Windows: GitHub builds, this fetches ------------------------------------
#
# Neither builds anything here: there is no Windows toolchain on the Mac.
# Downloads/ is git-ignored.

WinBuild:
	tools/windows-installer.sh build "$(WIN_REF)"

WinSetup:
	tools/windows-installer.sh fetch "$(WIN_REF)"

# --- cleaning ----------------------------------------------------------------

clean:
	rm -rf build
