#!/bin/sh
# Print the version as people see it: 5.2.0-alpha.1 in Cargo.toml is
# 5.02-alpha.1.
sed -n 's/^version = "\(.*\)"/\1/p' "$(dirname "$0")/../Cargo.toml" |
    head -1 | sed -e 's/^\([0-9]*\.[0-9]*\)\.0/\1/' \
    -e 's/^\([0-9]*\)\.\([0-9]\)$/\1.0\2/' \
    -e 's/^\([0-9]*\)\.\([0-9]\)\([^0-9]\)/\1.0\2\3/'
