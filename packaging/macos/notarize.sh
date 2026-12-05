#!/bin/bash
# notarize.sh -- submit SP-Link's disk image to Apple, staple the
# ticket, and ask Gatekeeper. RadarTrainer's packaging/macos/notarize.sh, from
# StarPilot's: the sequence that got StarPilot's image accepted.
#
#   packaging/macos/notarize.sh <path/to.dmg> <notarytool-keychain-profile>
#   DRY_RUN=1 packaging/macos/notarize.sh <dmg> <profile>
#
# **Outward-facing: it uploads the image to Apple under Starpath's
# account.** Nothing runs it as a side effect of a build: `make dmg` builds
# and signs, `make notarize` submits, asked for by name. Luis runs it.
#
# The steps:
#   1. make dmg SIGN=1     signs the app with the Developer ID, inside out,
#                          hardened runtime, timestamp;
#                          then the image (make-dmg.sh). `make notarize`
#                          runs it so; a plain `make dmg` is ad hoc.
#   2. the pre-check       here, before anything leaves this Mac: the app
#                          INSIDE the image has Authority=Developer ID
#                          Application, a secure timestamp, the runtime flag,
#                          no get-task-allow, and the image itself is signed
#                          with a Developer ID. A failure here submits
#                          nothing: Apple would reject it minutes later for
#                          the same reasons.
#   3. notarytool submit   --wait; the status must read Accepted (notarytool
#                          has returned 0 while reporting Invalid). Not
#                          Accepted means not stapled.
#   4. stapler staple      and validate, so the image opens offline.
#   5. spctl --assess      Gatekeeper's verdict, which must say
#                          "source=Notarized Developer ID".
#
# DRY_RUN=1 runs step 2 for real (it needs no credentials) and prints steps
# 3-5 instead of running them.
#
# The keychain holds the secrets. The profile is the NAME of a notarytool
# profile Luis made once with `xcrun notarytool store-credentials`; the
# app-specific password lives in the keychain and in no file here.
set -uo pipefail

dmg="${1:-}"
profile="${2:-}"
dry="${DRY_RUN:-0}"

if [ -z "${dmg}" ] || [ -z "${profile}" ]; then
    echo "usage: notarize.sh <dmg> <notarytool-keychain-profile>" >&2
    exit 2
fi
if [ ! -f "${dmg}" ]; then
    echo "error: no such disk image: ${dmg}" >&2
    echo "  build it first:  make dmg SIGN=1" >&2
    exit 1
fi
name="$(basename "${dmg}")"
run() {
    if [ "${dry}" = 1 ]; then
        printf '  would run:'; printf ' %q' "$@"; echo
    else
        "$@"
    fi
}

# --- step 2: the pre-check ---------------------------------------------------
echo "== ${name}: checking the image and the app inside before submitting =="
mnt="$(hdiutil attach "${dmg}" -nobrowse -readonly -noautoopen | tail -1 |
       sed 's/.*\(\/Volumes\/.*\)/\1/')"
# Detached on every exit path, not only the happy one.
trap '[ -n "${mnt:-}" ] && hdiutil detach "${mnt}" -quiet >/dev/null 2>&1 || true' EXIT
if [ -z "${mnt}" ] || [ ! -d "${mnt}" ]; then
    echo "  FAIL could not mount ${name}" >&2
    exit 1
fi
app=""
for a in "${mnt}"/*.app; do [ -d "${a}" ] && { app="${a}"; break; }; done
info=""
ents=""
if [ -n "${app}" ]; then
    info="$(codesign -dvvv "${app}" 2>&1)"
    ents="$(codesign -d --entitlements - "${app}" 2>&1)"
fi
styled=0
[ -f "${mnt}/.DS_Store" ] && styled=1
hdiutil detach "${mnt}" -quiet || true
mnt=""

if [ -z "${app}" ]; then
    echo "  FAIL no application in ${name}" >&2
    exit 1
fi
fail=0
grep -q "^Authority=Developer ID Application" <<<"${info}" || {
    echo "  FAIL the app is not signed with a Developer ID" >&2
    grep -q "Signature=adhoc" <<<"${info}" && echo "       it is AD HOC" >&2
    fail=1
}
grep -q "^Timestamp=" <<<"${info}" || {
    echo "  FAIL the app's signature has no secure timestamp" >&2; fail=1; }
grep -q "flags=.*runtime" <<<"${info}" || {
    echo "  FAIL the app does not use the hardened runtime" >&2; fail=1; }
if grep -q "get-task-allow" <<<"${ents}"; then
    echo "  FAIL the app has the get-task-allow entitlement (a debug signature)" >&2
    fail=1
fi
# Read whole, then searched, as the app's checks above are: piped straight
# into grep -q, codesign died of SIGPIPE once grep had its line, and pipefail
# made a signed image FAIL (Luis's make notarize, 1 Dec; 30 of 30 here).
dinfo="$(codesign -dvv "${dmg}" 2>&1)"
grep -q "^Authority=Developer ID Application" <<<"${dinfo}" || {
    echo "  FAIL the image itself is not signed with a Developer ID" >&2; fail=1; }
[ "${styled}" = 1 ] || echo "  note the image has no window layout (.DS_Store): it was built unstyled"

if [ "${fail}" != 0 ]; then
    echo >&2
    echo "  NOTHING WAS SUBMITTED. Apple would reject this for the reasons above." >&2
    echo "  Build the image signed with a Developer ID this Mac's keychain holds" >&2
    echo "  (make dmg SIGN=1, or make notarize, which does), and check again." >&2
    exit 1
fi
echo "  ok   Developer ID, timestamped, hardened runtime, image signed"

# --- step 3: submit -----------------------------------------------------------
echo "== ${name}: submitting to Apple (this waits) =="
if [ "${dry}" = 1 ]; then
    run xcrun notarytool submit "${dmg}" --keychain-profile "${profile}" --wait
else
    out="$(xcrun notarytool submit "${dmg}" --keychain-profile "${profile}" --wait 2>&1)"
    rc=$?
    printf '%s\n' "${out}" | sed 's/^/  /'
    if [ "${rc}" != 0 ] || ! grep -qE "status: *Accepted" <<<"${out}"; then
        echo >&2
        echo "  FAIL not Accepted: NOT stapling. For Apple's reasons, take the id" >&2
        echo "  above and run:" >&2
        echo "    xcrun notarytool log <id> --keychain-profile ${profile}" >&2
        exit 1
    fi
fi

# --- step 4: staple -----------------------------------------------------------
echo "== ${name}: stapling the ticket =="
run xcrun stapler staple "${dmg}" || { echo "  FAIL stapling failed" >&2; exit 1; }
run xcrun stapler validate "${dmg}" || { echo "  FAIL the staple does not validate" >&2; exit 1; }

# --- step 5: Gatekeeper -------------------------------------------------------
echo "== ${name}: asking Gatekeeper =="
if [ "${dry}" = 1 ]; then
    run spctl -a -t open --context context:primary-signature -vv "${dmg}"
    echo
    echo "DRY RUN: the pre-check passed; nothing was submitted"
    exit 0
fi
assess="$(spctl -a -t open --context context:primary-signature -vv "${dmg}" 2>&1)"
printf '%s\n' "${assess}" | sed 's/^/  /'
if ! grep -q "source=Notarized Developer ID" <<<"${assess}"; then
    echo >&2
    echo "  FAIL Gatekeeper does not call this a notarized Developer ID image." >&2
    exit 1
fi

echo
echo "VERDICT: PASS -- ${name} is notarized, stapled, and accepted by Gatekeeper"
