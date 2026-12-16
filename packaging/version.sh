#!/bin/sh
# Prints the app's version, or with an argument gives the app that version.
set -eu
cd "$(dirname "$0")/.."
now=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
if [ $# -eq 0 ]; then
    echo "$now"
elif [ "$1" != "$now" ]; then
    echo "$1" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+' || { echo "A version is three numbers, such as 0.2.0, not \"$1\"" >&2; exit 1; }
    sed -i "/^\[workspace.package\]/,/^\[/s/^version = .*/version = \"$1\"/" Cargo.toml
    cargo update --quiet --workspace
fi
