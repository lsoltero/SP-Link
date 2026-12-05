#!/bin/bash
# Build SP-Link's macOS disk image from the built app.
#
#   packaging/macos/make-dmg.sh [--unstyled] [app] [outdir]
#
# app     defaults to desktop/src-tauri/target/release/bundle/macos/SP-Link.app
# outdir  defaults to build/dmg (git-ignored)
#
# Writes <outdir>/SP-Link-<version>.dmg (the version is the app's
# CFBundleShortVersionString). The volume, "SP-Link <version>", holds the app,
# an Applications link, READ ME FIRST.txt, StarPilot Manual.pdf (MANUAL, the
# manual's path) and LICENSE.txt (the GPL), on the StarPilot backdrop drawn by
# tools/dmg_background.py.
#
# Adapted from RadarTrainer's packaging/macos/make-dmg.sh, which came from
# StarPilot's and SPKeyGen's: the same signing order, backdrop fix and checks.
#
# Signing: with CODESIGN_IDENTITY set to an identity in this Mac's keychain (a
# Developer ID Application name, exactly as `security find-identity -v -p
# codesigning` prints it), the app is signed with it, with the hardened runtime
# and a secure timestamp, and so is the image. Unset, both are ad hoc, for
# testing only. An identity that was asked for but is not in the keychain stops
# the build; it never falls back to ad hoc. ENTITLEMENTS names an entitlements
# file if one is ever needed (SP-Link is not sandboxed and needs none today).
#
# This script never submits anything to Apple: that is notarize.sh (make
# notarize), asked for by name. Signing and notarizing are Luis's to run.
#
# Styling: create-dmg lays out the window (backdrop, icon positions) by
# scripting Finder, which opens a Finder window on this screen, and fails if
# the screen is locked or the shell has no Automation permission for Finder.
# Then the image is built without the layout. --unstyled skips that step.
#
# The backdrop is recorded where a user mounts the image (SPKeyGen's fix:
# create-dmg sets it on a scratch mount, /Volumes/dmg.XXXXXX, and Finder
# sometimes can't follow that record on a user's Mac and draws a plain
# window). So create-dmg leaves the image writable, this script mounts it at
# /Volumes/<volume name>, Finder sets the backdrop again
# (dmg-backdrop.applescript), check-backdrop-alias.sh checks the record, and
# only then is the image compressed. The check runs again on the finished
# image.
#
# Requires create-dmg (brew install create-dmg).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "${here}/../.." && pwd)"

styled=1
if [ "${1:-}" = "--unstyled" ]; then
    styled=0
    shift
fi
app="${1:-${root}/desktop/src-tauri/target/release/bundle/macos/SP-Link.app}"
outdir="${2:-${root}/build/dmg}"
[ -d "${app}" ] || { echo "error: no app at ${app} (make app builds it)" >&2; exit 1; }

plist="${app}/Contents/Info.plist"
info() { /usr/libexec/PlistBuddy -c "Print :$1" "${plist}"; }
name="$(info CFBundleName)"
version="$(info CFBundleShortVersionString)"
[ -n "${name}" ] && [ -n "${version}" ] || {
    echo "error: no CFBundleName or CFBundleShortVersionString in ${plist}" >&2
    exit 1
}
exe="${app}/Contents/MacOS/$(info CFBundleExecutable)"
echo "app:       $(basename "${app}")"
echo "bundle ID: $(info CFBundleIdentifier)"
echo "version:   ${version} ($(info CFBundleVersion))"
echo "arch:      $(lipo -archs "${exe}")"
src_branch="$(git -C "${root}" branch --show-current 2>/dev/null || true)"
src_commit="$(git -C "${root}" rev-parse --short=12 HEAD 2>/dev/null || echo '?')"
src_dirty=""
[ -z "$(git -C "${root}" status --porcelain 2>/dev/null)" ] || src_dirty=", with uncommitted changes"
echo "source:    ${src_branch:-a detached HEAD} at ${src_commit}${src_dirty}"
# The app's own build time, to catch an image made from a stale app.
echo "built:     $(stat -f '%Sm' -t '%Y-%m-%d %H:%M' "${exe}")"
# StarPilot's manual, from StarPilot for TI-Nspire's own repository (private,
# so the PDF is never committed here). MANUAL names it; the Makefile sets it.
manual="${MANUAL:-}"
manual_name="StarPilot Manual.pdf"
[ -n "${manual}" ] || { echo "error: no MANUAL: the path of StarPilot's manual PDF" >&2; exit 1; }
[ -f "${manual}" ] || { echo "error: no manual at ${manual}" >&2; exit 1; }
manual_from=""
if git -C "$(dirname "${manual}")" rev-parse >/dev/null 2>&1; then
    md="$(dirname "${manual}")"; mf="$(basename "${manual}")"
    manual_from=", $(git -C "${md}" log -1 --format='%h %ad' --date=short -- "${mf}")"
    [ -z "$(git -C "${md}" status --porcelain -- "${mf}")" ] || manual_from="${manual_from}, with uncommitted changes"
fi
echo "manual:    ${manual}${manual_from}"
echo "           $(mdls -raw -name kMDItemTitle "${manual}" 2>/dev/null), $(mdls -raw -name kMDItemNumberOfPages "${manual}" 2>/dev/null) pages, sha256 $(shasum -a 256 "${manual}" | cut -c1-16)…"
command -v create-dmg >/dev/null || {
    echo "error: create-dmg is not installed (brew install create-dmg)" >&2
    exit 1
}

appname="$(basename "${app}")"
volname="${name} ${version}"
dmg="${outdir}/${name// /}-${version}.dmg"
identity="${CODESIGN_IDENTITY:-}"
entitlements="${ENTITLEMENTS:-}"
[ -z "${entitlements}" ] || [ -f "${entitlements}" ] || {
    echo "error: no entitlements file ${entitlements}" >&2; exit 1; }
# Read whole, not piped into grep -q: with pipefail, grep leaving early can
# kill `security` with SIGPIPE and fail the test.
if [ -n "${identity}" ]; then
    identities="$(security find-identity -v -p codesigning 2>&1)" || true
    case "${identities}" in
        *"\"${identity}\""*) ;;
        *)
            echo "error: the signing identity asked for is not in this Mac's keychain:" >&2
            echo "         ${identity}" >&2
            echo "       security find-identity -v -p codesigning lists:" >&2
            printf '%s\n' "${identities}" | sed 's/^/         /' >&2
            echo "       Unlock the login keychain (security unlock-keychain) and build" >&2
            echo "       again, or build ad hoc: no CODESIGN_IDENTITY, no SIGN=1." >&2
            exit 1
            ;;
    esac
fi

# The styled build mounts its image at /Volumes/<volume name>, so that name
# must be free: an earlier image opened there is ejected; anything else stops.
if [ "${styled}" = 1 ] && [ -e "/Volumes/${volname}" ]; then
    mounted_image="$(hdiutil info | awk -F'\t' -v mp="/Volumes/${volname}" '
        /^image-path/ { img = $0; sub(/^image-path[ \t]*:[ \t]*/, "", img) }
        $NF == mp && !found { print img; found = 1 }')"
    if [ -n "${mounted_image}" ]; then
        echo "note: ejecting the disk image mounted at /Volumes/${volname}:"
        echo "        ${mounted_image}"
        for _ in 1 2 3; do
            hdiutil detach "/Volumes/${volname}" >/dev/null 2>&1 && break
            sleep 2
        done
        for _ in $(seq 1 15); do [ -e "/Volumes/${volname}" ] || break; sleep 1; done
    fi
    if [ -e "/Volumes/${volname}" ]; then
        echo "error: /Volumes/${volname} is taken and will not eject." >&2
        echo "  Eject it and build again, or --unstyled." >&2
        exit 1
    fi
fi

stage="$(mktemp -d)"
art="$(mktemp -d)"   # the backdrop, kept off the volume
trap 'rm -rf "${stage}" "${art}"' EXIT

cp -R "${app}" "${stage}/"
# Each ends with the blank line before the licence paragraph.
if [ -n "${identity}" ]; then
    unsigned=$'\n'
else
    unsigned="
This copy is not signed by Starpath, so the first time you open it macOS
may say it cannot check it for malicious software. To open it anyway, open
System Settings > Privacy & Security, scroll down to the message about
${name}, click Open Anyway and confirm. You only need to do this once.

"
fi
UNSIGNED="${unsigned}" perl -pe "s/\@APP_NAME\@/${name}/g; s/\@VERSION\@/${version}/g; s/\@UNSIGNED\@\n/\$ENV{UNSIGNED}/g" \
    "${here}/READ ME FIRST.txt.in" > "${stage}/READ ME FIRST.txt"
cp "${root}/LICENSE" "${stage}/LICENSE.txt"
cp "${manual}" "${stage}/${manual_name}"

staged_app="${stage}/${appname}"
if [ -n "${identity}" ]; then
    echo "signing ${appname} with ${identity} (hardened runtime, timestamp)"
    sign=(codesign --force --options runtime --timestamp --sign "${identity}")
else
    echo "signing ${appname} ad hoc (no CODESIGN_IDENTITY; make dmg SIGN=1 names the Developer ID)"
    sign=(codesign --force --sign -)
fi
# The app is one executable with no frameworks today; anything nested is
# signed first, inside out, if that ever changes.
if [ -d "${staged_app}/Contents/Frameworks" ]; then
    find "${staged_app}/Contents/Frameworks" -depth \( -name '*.framework' -o -name '*.dylib' \) -print0 |
        while IFS= read -r -d '' code; do
            "${sign[@]}" "${code}"
        done
fi
if [ -n "${entitlements}" ]; then
    "${sign[@]}" --entitlements "${entitlements}" "${staged_app}"
else
    "${sign[@]}" "${staged_app}"
fi
codesign --verify --deep --strict "${staged_app}"

# The 1x and 2x backdrops in one TIFF, so Finder picks by screen density.
background="${art}/dmg-background.tiff"
tiffutil -cathidpicheck "${here}/dmg-background.png" \
         "${here}/dmg-background@2x.png" -out "${background}" >/dev/null

mkdir -p "${outdir}"
rm -f "${dmg}" "${dmg}.source" "${outdir}"/rw.*.dmg

# Slot positions match tools/dmg_background.py.
layout=(
    --volname "${volname}"
    --background "${background}"
    --window-pos 200 120
    --window-size 640 580
    --icon-size 128
    --icon "${appname}" 160 268
    --app-drop-link 480 268
    --icon "READ ME FIRST.txt" 160 440
    --icon "${manual_name}" 320 440
    --icon "LICENSE.txt" 480 440
    --no-internet-enable
)

if [ "${styled}" = 1 ] && create-dmg --skip-finalize "${layout[@]}" "${dmg}" "${stage}"; then
    # The backdrop again, at the mount a user will have (see the header).
    rw="${outdir}/rw.relayout.dmg"
    at="/Volumes/${volname}"
    mv "${dmg}" "${rw}"
    hdiutil attach "${rw}" -readwrite -noverify -noautoopen -nobrowse -mountpoint "${at}" >/dev/null
    relayout_fail() {
        hdiutil detach "${at}" -quiet || true
        rm -f "${rw}"
        echo "error: $1" >&2
        exit 1
    }
    # Finder learns of a fresh mount in its own time: asked until it sees it.
    seen=0
    for _ in $(seq 1 30); do
        [ "$(/usr/bin/osascript -e 'on run argv' -e 'tell application "Finder" to return (exists disk (item 1 of argv)) as text' -e 'end run' "${volname}" 2>/dev/null)" = true ] && { seen=1; break; }
        sleep 1
    done
    [ "${seen}" = 1 ] || relayout_fail "Finder did not see the disk \"${volname}\" at ${at} in 30 s"
    /usr/bin/osascript "${here}/dmg-backdrop.applescript" "${volname}" ||
        relayout_fail "Finder could not set the backdrop on ${at}"
    for _ in $(seq 1 20); do
        "${here}/check-backdrop-alias.sh" "${at}/.DS_Store" "${volname}" >/dev/null 2>&1 && break
        sleep 1
    done
    "${here}/check-backdrop-alias.sh" "${at}/.DS_Store" "${volname}" ||
        relayout_fail "the backdrop is not recorded at ${at}"
    rm -rf "${at}/.fseventsd"
    hdiutil detach "${at}" -quiet
    hdiutil convert "${rw}" -format UDZO -imagekey zlib-level=9 -o "${dmg}" >/dev/null
    rm -f "${rw}"
else
    if [ "${styled}" = 1 ]; then
        echo >&2
        echo "warning: could not lay out the disk image window (Finder scripting" >&2
        echo "  failed: screen locked, or no Automation permission for Finder)." >&2
        echo "  Building without the layout instead." >&2
        echo >&2
        styled=0
    fi
    rm -f "${dmg}" "${outdir}"/rw.*.dmg
    create-dmg --skip-jenkins "${layout[@]}" "${dmg}" "${stage}"
fi

if [ -n "${identity}" ]; then
    codesign --force --timestamp --sign "${identity}" "${dmg}"
    codesign --verify --strict "${dmg}"
    echo "note: signed with ${identity}, not notarized: make notarize"
else
    echo "note: ad hoc signed, for testing only. Gatekeeper will not open it"
    echo "      until the user allows it; see READ ME FIRST.txt."
fi
if [ "${styled}" = 1 ]; then
    at="$(mktemp -d)/check"
    hdiutil attach "${dmg}" -readonly -noverify -noautoopen -nobrowse -mountpoint "${at}" >/dev/null
    vrc=0
    "${here}/check-backdrop-alias.sh" "${at}/.DS_Store" "${volname}" || vrc=1
    hdiutil detach "${at}" -quiet || true
    [ "${vrc}" = 0 ] || { echo "error: the finished image's backdrop is not recorded at /Volumes/${volname}" >&2; exit 1; }
else
    echo "note: no backdrop or icon positions in this image."
fi

# What the image was made from, for make publish (tools/publish-release.sh),
# which will not upload an image made from another commit or an unclean tree.
{
    echo "commit    $(git -C "${root}" rev-parse HEAD 2>/dev/null || echo '?')"
    echo "clean     $([ -z "${src_dirty}" ] && echo yes || echo no)"
    echo "arch      $(lipo -archs "${exe}")"
    echo "signed    ${identity:-ad hoc}"
    echo "made      $(date -u +%Y-%m-%dT%H:%M:%SZ)"
} > "${dmg}.source"

echo
echo "${dmg}"
echo "  from ${src_branch:-a detached HEAD} at ${src_commit}${src_dirty}"
ls -lh "${dmg}" | awk '{print "  " $5}'
shasum -a 256 "${dmg}" | awk '{print "  sha256 " $1}'
