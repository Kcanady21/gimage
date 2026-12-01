#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Generate a folder of small, visibly different images for the filmstrip check.
# Each image has a colour and a diagonal mark derived from its index, so a
# person can tell which thumbnail is which.
#
# Usage: scripts/make-test-images.sh [count] [directory]
set -euo pipefail

count="${1:-2000}"
directory="${2:-/tmp/gimage-filmstrip-test-$$}"

mkdir -p -- "${directory}"

awk -v count="${count}" -v directory="${directory}" 'BEGIN {
    size = 32
    for (i = 0; i < count; i++) {
        name = sprintf("%s/image-%05d.ppm", directory, i)

        # A different base colour for every index.
        r = (i * 67) % 206 + 30
        g = (i * 113) % 206 + 30
        b = (i * 157) % 206 + 30

        print "P3" > name
        print size " " size > name
        print "255" > name

        for (y = 0; y < size; y++) {
            line = ""
            for (x = 0; x < size; x++) {
                rr = (r + x * 4) % 256
                gg = (g + y * 4) % 256
                bb = (b + (x + y) * 3) % 256

                # A white diagonal mark whose position depends on the index.
                if (((x * 3 + y * 5 + i * 7) % 37) < 5) {
                    rr = 255
                    gg = 255
                    bb = 255
                }

                line = line sprintf("%d %d %d ", rr, gg, bb)
            }
            print line > name
        }
        close(name)
    }
}'

printf '%s\n' "${directory}"
