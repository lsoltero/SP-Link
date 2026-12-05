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
#   make publish     the disk image, the Windows installer and the release
#                    notes on GitHub Releases, as a draft          (Luis's)
#   make help        every target, with a word on each

VERSION := $(shell sed -n 's/^version *= *"\(.*\)"/\1/p' desktop/src-tauri/Cargo.toml | head -n 1)
# **One app for both Macs** (ARCH=universal, the default): built for Apple
# silicon and for Intel, then joined (tools/make-universal.sh). That needs
# rustup and both targets of RUST_TOOLCHAIN (Homebrew's rust builds only for
# this Mac); `brew install rustup` once, and `make app` installs the toolchain.
# ARCH=native builds for this Mac only, with whatever cargo is on PATH: quicker,
# for testing, never for a release.
ARCH ?= universal
RUST_TOOLCHAIN ?= 1.99.0
RUSTUP_BIN ?= /opt/homebrew/opt/rustup/bin
TAURI_OUT = desktop/src-tauri/target/$(1)/release/bundle/macos/SP-Link.app
ifeq ($(ARCH),universal)
APP     := build/universal/SP-Link.app
else ifeq ($(ARCH),native)
APP     := desktop/src-tauri/target/release/bundle/macos/SP-Link.app
else
$(error ARCH=$(ARCH): universal (the default) or native)
endif
DMG_DIR := build/dmg
DMG     := $(DMG_DIR)/SP-Link-$(VERSION).dmg

# StarPilot's manual goes in the disk image. It is in StarPilot for TI-Nspire's
# repository, which is private, so it is read from that checkout and never
# committed here.
MANUAL ?= ../SPNspire/docs/manual-lyx/StarPilot-Nspire-Manual.pdf
export MANUAL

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

# GitHub Releases (make publish). Tags are sp-link-v<version>: the plain
# v<version> tags are n-link's own releases, which this fork inherited.
RELEASE_REPO  ?= lsoltero/SP-Link
TAG           ?= sp-link-v$(VERSION)
RELEASE_NOTES ?= packaging/release-notes/$(VERSION).md
WIN_SETUP     := Downloads/WinSetup/SP-Link-$(VERSION)-Setup.msi
# DRAFT=0 publishes at once; the default is a draft to check on GitHub first.
DRAFT ?= 1

.PHONY: help version app run dmg package notarize WinBuild WinSetup publish background clean

help:
	@echo "SP-Link $(VERSION)"
	@echo
	@echo "  version        print the version (desktop/src-tauri/Cargo.toml)"
	@echo "  app            the macOS release build, for Apple silicon and Intel: $(APP)"
	@echo "                 ARCH=native: this Mac only, quicker, for testing (here: ARCH=$(ARCH))"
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
	@echo "Releasing -- on https://github.com/$(RELEASE_REPO)/releases (Luis's):"
	@echo "  publish        $(DMG) (notarized), $(WIN_SETUP)"
	@echo "                 and $(RELEASE_NOTES) as release $(TAG), a draft"
	@echo "                 DRAFT=0: published at once. DRY_RUN=1: check and print only."
	@echo "                 ALLOW_UNNOTARIZED=1: an image not notarized, as a pre-release"
	@echo "                 (tools/publish-release.sh: the checks it makes first)"
	@echo
	@echo "Signing -- names only; the keys and the password stay in the keychain:"
	@echo "  this run:  CODESIGN_IDENTITY=\"$(CODESIGN_IDENTITY)\"$(if $(CODESIGN_IDENTITY),, (empty: ad hoc))"
	@echo "  SIGN=1:    \"$(STARPATH_IDENTITY)\""
	@echo "  NOTARY_PROFILE=$(NOTARY_PROFILE)"

version:
	@echo "$(VERSION)"

# --- build -------------------------------------------------------------------

app:
ifeq ($(ARCH),universal)
	@test -x "$(RUSTUP_BIN)/rustup" || { echo "error: no rustup in $(RUSTUP_BIN): brew install rustup (or make ARCH=native)" >&2; exit 1; }
	$(WITH_ENV) export PATH="$(RUSTUP_BIN):$$PATH" RUSTUP_TOOLCHAIN=$(RUST_TOOLCHAIN) && \
	  rustup toolchain install $(RUST_TOOLCHAIN) --profile minimal --target aarch64-apple-darwin,x86_64-apple-darwin && \
	  cd desktop && \
	  yarn tauri:build -b app -t aarch64-apple-darwin && \
	  yarn tauri:build --skipBundle -b app -t x86_64-apple-darwin
	tools/make-universal.sh "$(call TAURI_OUT,aarch64-apple-darwin)" "$(call TAURI_OUT,x86_64-apple-darwin)" "$(APP)"
else
	$(WITH_ENV) cd desktop && yarn tauri:build -b app
endif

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

# --- GitHub Releases -----------------------------------------------------------
#
# **Outward-facing, so never a side effect**: only `make publish` uploads, and
# by default as a draft. It builds nothing: it uploads what make notarize and
# make WinBuild made, after checking they are this commit (tools/publish-release.sh).

publish:
	VERSION="$(VERSION)" TAG="$(TAG)" RELEASE_NOTES="$(RELEASE_NOTES)" \
	DMG="$(DMG)" MSI="$(WIN_SETUP)" REPO="$(RELEASE_REPO)" DRAFT="$(DRAFT)" \
	  tools/publish-release.sh

# --- cleaning ----------------------------------------------------------------

clean:
	rm -rf build
