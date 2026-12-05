#!/bin/bash
# publish-release.sh -- put an SP-Link release on GitHub Releases: the Mac disk
# image, the Windows installer and the release notes, under one tag.
#
#   make publish            (sets everything below from the Makefile)
#
# Settings, from the environment:
#   VERSION        the app's version (desktop/src-tauri/Cargo.toml)
#   TAG            the release's tag, sp-link-v<version>: plain v<version> tags
#                  are n-link's own releases, which this fork inherited
#   RELEASE_NOTES  the notes (Markdown), packaging/release-notes/<version>.md
#   DMG            build/dmg/SP-Link-<version>.dmg, with its .source beside it
#   MSI            Downloads/WinSetup/SP-Link-<version>-Setup.msi, with
#                  SOURCE.txt beside it (make WinBuild)
#   REPO           lsoltero/SP-Link
#   DRAFT=1        (the default) a draft, seen only by the repository's owners:
#                  check it on GitHub and press Publish there. DRAFT=0 publishes.
#   ALLOW_UNNOTARIZED=1   upload an image that is not notarized, as a
#                  pre-release (for testers); otherwise make notarize first
#   DRY_RUN=1      check everything and print what would be uploaded, only
#
# Nothing is uploaded unless every check passes:
#   - the tree is clean and its commit is on GitHub, which the tag will name;
#   - the image and the installer were both made from that commit, or from an
#     earlier one that differs from it only in packaging/release-notes/;
#   - the image is for Apple silicon and Intel, and notarized;
#   - there is no release or tag of that name yet.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "${root}"

: "${VERSION:?}" "${TAG:?}" "${RELEASE_NOTES:?}" "${DMG:?}" "${MSI:?}" "${REPO:?}"
DRAFT="${DRAFT:-1}"
ALLOW_UNNOTARIZED="${ALLOW_UNNOTARIZED:-0}"
DRY_RUN="${DRY_RUN:-0}"

fail() { echo "error: $*" >&2; exit 1; }
field() { awk -v k="$1" '$1 == k { $1 = ""; sub(/^ +/, ""); print; exit }' "$2"; }

command -v gh >/dev/null || fail "gh is not installed; it is what makes the release"

# --- the commit ----------------------------------------------------------------
[ -z "$(git status --porcelain)" ] || { git status --short >&2; fail "the tree is not clean (above): commit first"; }
branch="$(git branch --show-current)"
[ -n "${branch}" ] || fail "detached HEAD: check out the release's branch"
head="$(git rev-parse HEAD)"
git fetch -q origin "${branch}"
git merge-base --is-ancestor "${head}" "origin/${branch}" ||
    fail "HEAD ${head:0:12} is not on GitHub: push ${branch} first"

# The artifacts' commit must be HEAD, or one before it with the same code.
same_code() {
    local c="$1" what="$2"
    [ "${c}" = "${head}" ] && return 0
    git cat-file -e "${c}^{commit}" 2>/dev/null || fail "${what} was made from ${c:0:12}, which this checkout does not have"
    git merge-base --is-ancestor "${c}" "${head}" || fail "${what} was made from ${c:0:12}, which is not in ${branch}"
    local changed
    changed="$(git diff --name-only "${c}" "${head}" -- . ':(exclude)packaging/release-notes')"
    [ -z "${changed}" ] || {
        echo "${changed}" | sed 's/^/    /' >&2
        fail "${what} was made from ${c:0:12}; these files changed since (above): build it again"
    }
}

# --- the notes -----------------------------------------------------------------
[ -s "${RELEASE_NOTES}" ] || fail "no release notes at ${RELEASE_NOTES}: write them (Markdown), commit and push"
git ls-files --error-unmatch "${RELEASE_NOTES}" >/dev/null 2>&1 || fail "${RELEASE_NOTES} is not committed"

# --- the Mac disk image ----------------------------------------------------------
[ -f "${DMG}" ] || fail "no disk image at ${DMG}: make notarize (or make dmg)"
src="${DMG}.source"
[ -f "${src}" ] || fail "no ${src}: the image is older than make publish; make it again"
[ "$(field clean "${src}")" = yes ] || fail "the image was made from a tree with uncommitted changes: make it again"
same_code "$(field commit "${src}")" "the disk image"
arch="$(field arch "${src}")"
case " ${arch} " in *" arm64 "*) ;; *) fail "the image's app is not for Apple silicon (${arch}): make dmg with ARCH=universal";; esac
case " ${arch} " in *" x86_64 "*) ;; *) fail "the image's app is not for Intel (${arch}): make dmg with ARCH=universal";; esac
prerelease=0
if xcrun stapler validate -q "${DMG}" >/dev/null 2>&1; then
    dmg_state="notarized, signed with $(field signed "${src}")"
elif [ "${ALLOW_UNNOTARIZED}" = 1 ]; then
    dmg_state="NOT notarized ($(field signed "${src}")): a pre-release for testers"
    prerelease=1
else
    fail "the image is not notarized, so Gatekeeper would stop it: make notarize (or ALLOW_UNNOTARIZED=1 for a testers' pre-release)"
fi

# --- the Windows installer -------------------------------------------------------
[ -f "${MSI}" ] || fail "no Windows installer at ${MSI}: make WinBuild"
win_src="$(dirname "${MSI}")/SOURCE.txt"
[ -f "${win_src}" ] || fail "no ${win_src}: make WinBuild"
same_code "$(field commit "${win_src}")" "the Windows installer"

# --- the tag and release -----------------------------------------------------------
if gh release view "${TAG}" --repo "${REPO}" >/dev/null 2>&1; then
    fail "${REPO} already has a release ${TAG}: delete it on GitHub, or raise the version"
fi
remote_tag="$(git ls-remote --tags origin "refs/tags/${TAG}" | awk '{print $1}')"
[ -z "${remote_tag}" ] || fail "the tag ${TAG} is already on GitHub (${remote_tag:0:12}): delete it, or raise the version"

flags=(--repo "${REPO}" --target "${head}" --title "SP-Link ${VERSION}" --notes-file "${RELEASE_NOTES}")
[ "${DRAFT}" = 1 ] && flags+=(--draft)
[ "${prerelease}" = 1 ] && flags+=(--prerelease)

echo "release   ${TAG} on ${REPO}, $([ "${DRAFT}" = 1 ] && echo "a DRAFT" || echo "PUBLISHED")$([ "${prerelease}" = 1 ] && echo ", pre-release")"
echo "commit    ${head:0:12} (${branch})"
echo "notes     ${RELEASE_NOTES}"
echo "mac       ${DMG}  $(du -h "${DMG}" | awk '{print $1}'), ${arch}, ${dmg_state}"
echo "windows   ${MSI}  $(du -h "${MSI}" | awk '{print $1}'), UNSIGNED (run $(field run "${win_src}"))"
if [ "${DRY_RUN}" = 1 ]; then
    echo "DRY_RUN=1: nothing uploaded."
    exit 0
fi

url="$(gh release create "${TAG}" "${DMG}" "${MSI}" "${flags[@]}")"
echo
echo "${url}"
[ "${DRAFT}" = 1 ] && echo "A draft: check it there, then Publish release (or Delete)."
exit 0
