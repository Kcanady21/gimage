#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Remove exactly the files scripts/install.sh recorded. This is the reverse of
# scripts/install.sh; it never runs cargo and never needs sudo.
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"

# All the work, including the manifest safety checks, lives in install.sh.
exec "$script_dir/install.sh" --uninstall "$@"
