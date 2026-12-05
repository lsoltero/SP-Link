#!/bin/bash
# check-backdrop-alias.sh -- the disk image's backdrop is recorded where a user
# will mount it. SPKeyGen's (packaging/macos/check-backdrop-alias.sh, SPKeyGen
# BENCH #281), for the same fault: Luis, 30 Nov 2026, "the banner is not
# showing at times".
#
#     packaging/macos/check-backdrop-alias.sh <.DS_Store> <volume name>
#
# Finder names the window's backdrop in the volume's .DS_Store by an alias and a
# bookmark, and both record the mount the picture was at when it was set.
# create-dmg sets it on its scratch mount, /Volumes/dmg.XXXXXX (create-dmg
# 1.3.0 attaches with -mountrandom /Volumes), so on a user's Mac, where the
# image mounts as /Volumes/<volume name>, Finder has to find the picture another
# way, and sometimes paints the window plain instead. make-dmg.sh sets the
# backdrop again with the image mounted at /Volumes/<volume name>; this refuses
# an image where that did not happen.
#
# Ok only if the file names the mount /Volumes/<volume name> and nowhere names a
# /Volumes/dmg.* scratch mount. It reads bytes; it never opens a window.
set -eu
ds="${1:?a .DS_Store}"; vol="${2:?the volume name}"
[ -f "${ds}" ] || { echo "  FAIL no ${ds}: the window has no layout" >&2; exit 1; }
VOL="${vol}" perl -e '
    my ($ds) = @ARGV; my $vol = $ENV{VOL};
    open my $f, "<:raw", $ds or die "  FAIL cannot read $ds: $!\n";
    local $/; my $d = <$f>;
    # the name of a scratch mount, as a path or as a bare bookmark component
    my @scratch = $d =~ m{(?<![A-Za-z0-9.])(dmg\.[A-Za-z0-9]{6})(?![A-Za-z0-9])}g;
    # the final mount, ended by a NUL or a slash, so "/Volumes/<name> 1" does not count
    my $at = () = $d =~ m{\Q/Volumes/$vol\E(?=[\0/])}g;
    my $bad = 0;
    if (@scratch) { my %u = map { $_ => 1 } @scratch;
        print STDERR "  FAIL the backdrop is recorded at create-dmg\x27s scratch mount: ", join(", ", map { "/Volumes/$_" } sort keys %u), "\n"; $bad = 1 }
    unless ($at)  { print STDERR "  FAIL the backdrop is not recorded at /Volumes/$vol\n"; $bad = 1 }
    exit 1 if $bad;
    print "  ok   the backdrop is recorded at /Volumes/$vol ($at), no scratch mount\n";
' "${ds}"
