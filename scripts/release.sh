#!/bin/sh
set -eu
exec node "$(dirname "$0")/release/cut-release.mjs" "$@"
