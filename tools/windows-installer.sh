#!/bin/bash
# windows-installer.sh -- get SP-Link's Windows installer onto this Mac.
#
#   tools/windows-installer.sh build [ref]   start the windows workflow on <ref>
#                                            (gh workflow run), wait for it, and
#                                            fetch that run's installer
#   tools/windows-installer.sh fetch [ref]   fetch the installer of the newest
#                                            successful run on <ref>; builds nothing
#
# Nothing builds Windows on the Mac: .github/workflows/windows.yml builds the
# installer on a GitHub-hosted Windows runner and uploads it as the artifact
# SP-Link-<version>-Setup-unsigned. This puts it in Downloads/WinSetup/
# (git-ignored), with SOURCE.txt saying which run and commit it came from.
#
# <ref> defaults to WIN_REF, or the current branch, which must be pushed: the
# runner builds what is on GitHub, not what is here.
#
# Adapted from RadarTrainer's tools/windows-installer.sh. UNSIGNED.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
repo="${GH_REPO:-lsoltero/SP-Link}"
workflow=windows.yml
out="${root}/Downloads/WinSetup"

cmd="${1:-}"
ref="${2:-${WIN_REF:-$(git -C "${root}" branch --show-current)}}"
case "${cmd}" in build|fetch) ;; *)
    echo "usage: windows-installer.sh build|fetch [ref]" >&2; exit 2 ;;
esac
[ -n "${ref}" ] || { echo "error: no ref (detached HEAD?): pass one, or set WIN_REF" >&2; exit 2; }
command -v gh >/dev/null || { echo "error: gh is not installed; it is what starts and downloads the run" >&2; exit 1; }

if [ "${cmd}" = build ]; then
    remote="$(git -C "${root}" ls-remote origin "refs/heads/${ref}" | awk '{print $1}')"
    [ -n "${remote}" ] || { echo "error: ${ref} is not a branch on origin: push it first" >&2; exit 1; }
    if [ "${ref}" = "$(git -C "${root}" branch --show-current)" ] &&
       [ "${remote}" != "$(git -C "${root}" rev-parse HEAD)" ]; then
        echo "note: origin/${ref} is ${remote:0:12}, not this checkout's HEAD"
        echo "      $(git -C "${root}" rev-parse --short=12 HEAD); the runner builds origin's."
    fi
    # A push to starpilot starts a run by itself: that commit's run, if there
    # is one, is waited for rather than a second one started.
    run="$(gh run list --repo "${repo}" --workflow "${workflow}" --branch "${ref}" \
             --commit "${remote}" --limit 1 --json databaseId --jq '.[0].databaseId // empty')"
    if [ -n "${run}" ]; then
        echo "${workflow} is already building ${ref} at ${remote:0:12}"
    else
        since="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
        echo "starting ${workflow} on ${ref} (${remote:0:12})"
        gh workflow run "${workflow}" --repo "${repo}" --ref "${ref}"
        # gh does not say which run it made: the newest dispatch on this ref
        # created since we asked is it.
        for _ in $(seq 1 30); do
            run="$(gh run list --repo "${repo}" --workflow "${workflow}" --branch "${ref}" \
                     --event workflow_dispatch --limit 5 --json databaseId,createdAt \
                     --jq "[.[] | select(.createdAt >= \"${since}\")] | first | .databaseId // empty")"
            [ -n "${run}" ] && break
            sleep 2
        done
        [ -n "${run}" ] || { echo "error: the run did not appear within a minute" >&2; exit 1; }
    fi
    echo "run ${run}: https://github.com/${repo}/actions/runs/${run}"
    echo "(a build takes about 7 minutes: GitHub builds wdi-simple, then SP-Link and its installer)"
    gh run watch "${run}" --repo "${repo}" --interval 30 --exit-status >/dev/null || {
        echo "error: run ${run} did not succeed:" >&2
        gh run view "${run}" --repo "${repo}" >&2 || true
        exit 1
    }
else
    run="$(gh run list --repo "${repo}" --workflow "${workflow}" --branch "${ref}" \
             --status success --limit 1 --json databaseId --jq '.[0].databaseId // empty')"
    [ -n "${run}" ] || { echo "error: no successful ${workflow} run on ${ref}" >&2; exit 1; }
fi

meta="$(gh run view "${run}" --repo "${repo}" --json headSha,headBranch,event,createdAt,url \
          --jq '"\(.headSha) \(.headBranch) \(.event) \(.createdAt) \(.url)"')"
read -r sha branch event created url <<<"${meta}"
artifact="$(gh api "repos/${repo}/actions/runs/${run}/artifacts" \
              --jq '[.artifacts[] | select(.name | endswith("-Setup-unsigned")) | select(.expired | not) | .name] | first // empty')"
[ -n "${artifact}" ] || { echo "error: run ${run} has no unexpired *-Setup-unsigned artifact" >&2; exit 1; }

# gh run download refuses to overwrite, and a half-replaced folder is worse
# than none: download beside it, then swap.
mkdir -p "${root}/Downloads"
tmp="$(mktemp -d "${root}/Downloads/.tmp.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT
gh run download "${run}" --repo "${repo}" -n "${artifact}" --dir "${tmp}"
setup="$(find "${tmp}" -name '*-Setup.msi' -type f -print -quit)"
[ -n "${setup}" ] || { echo "error: no *-Setup.msi in ${artifact}" >&2; exit 1; }
sum="$(shasum -a 256 "${setup}" | awk '{print $1}')"
bytes="$(wc -c < "${setup}" | tr -d ' ')"
{
    echo "run       ${run}"
    echo "url       ${url}"
    echo "event     ${event}, ${created}"
    echo "branch    ${branch}"
    echo "commit    ${sha}"
    echo "artifact  ${artifact}"
    echo "file      $(basename "${setup}")"
    echo "bytes     ${bytes}"
    echo "sha256    ${sum}"
} > "${tmp}/SOURCE.txt"
rm -rf "${out}"
mkdir -p "${out}"
mv "${setup}" "${tmp}/SOURCE.txt" "${out}/"
echo
cat "${out}/SOURCE.txt"
echo "in ${out#"${root}"/}/  (UNSIGNED)"
