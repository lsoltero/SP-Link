#!/bin/bash
# make-universal.sh -- join the Apple silicon and Intel builds of SP-Link.app
# into one app that runs on both.
#
#   tools/make-universal.sh <arm64 app> <x86_64 app> <out app>
#
# The out app is the arm64 one with its executable replaced by both
# executables joined (lipo), signed ad hoc so it opens here; make-dmg.sh signs
# it again for the disk image. Everything else in the two bundles must match
# but Info.plist's CFBundleVersion, which is each build's time.
set -euo pipefail

arm="${1:?the arm64 app}"; x86="${2:?the x86_64 app}"; out="${3:?the out app}"
for a in "${arm}" "${x86}"; do [ -d "${a}" ] || { echo "error: no app at ${a}" >&2; exit 1; }; done
exe_of() { /usr/libexec/PlistBuddy -c "Print :CFBundleExecutable" "$1/Contents/Info.plist"; }
exe="$(exe_of "${arm}")"
[ "${exe}" = "$(exe_of "${x86}")" ] || { echo "error: the two apps' executables differ" >&2; exit 1; }
[ "$(lipo -archs "${arm}/Contents/MacOS/${exe}")" = arm64 ] || { echo "error: ${arm} is not arm64" >&2; exit 1; }
[ "$(lipo -archs "${x86}/Contents/MacOS/${exe}")" = x86_64 ] || { echo "error: ${x86} is not x86_64" >&2; exit 1; }

# The rest of the bundles must be the same files.
if ! diff -rq -x "${exe}" -x Info.plist -x _CodeSignature "${arm}" "${x86}"; then
    echo "error: the two apps differ in more than their executables (above)" >&2
    exit 1
fi

rm -rf "${out}"
mkdir -p "$(dirname "${out}")"
ditto "${arm}" "${out}"
rm -rf "${out}/Contents/_CodeSignature"
lipo -create "${arm}/Contents/MacOS/${exe}" "${x86}/Contents/MacOS/${exe}" \
     -output "${out}/Contents/MacOS/${exe}"
codesign --force --sign - "${out}"
codesign --verify --strict "${out}"
echo "${out}: $(lipo -archs "${out}/Contents/MacOS/${exe}")"
