#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Check that the desktop entry's MimeType= line is exactly data/mime-types.txt.
# The NixOS module reads the same file, so this test also proves the module's
# default-application list matches the installed desktop file.

import sys


def list_types(path):
    types = []
    with open(path, encoding="utf-8") as handle:
        for raw in handle:
            line = raw.strip()
            if line and not line.startswith("#"):
                types.append(line)
    return types


def desktop_types(path):
    with open(path, encoding="utf-8") as handle:
        for raw in handle:
            if raw.startswith("MimeType="):
                value = raw.split("=", 1)[1].strip()
                return [entry for entry in value.split(";") if entry]
    raise SystemExit(f"{path}: no MimeType= line")


def main():
    expected_path, desktop_path = sys.argv[1:3]
    expected = list_types(expected_path)
    actual = desktop_types(desktop_path)

    duplicates = sorted({entry for entry in expected if expected.count(entry) > 1})
    if duplicates:
        raise SystemExit(f"{expected_path}: duplicate MIME types: {duplicates}")

    if actual != expected:
        missing = [entry for entry in expected if entry not in actual]
        extra = [entry for entry in actual if entry not in expected]
        raise SystemExit(
            f"{desktop_path}: MimeType= does not match {expected_path}\n"
            f"  missing: {missing}\n"
            f"  extra:   {extra}\n"
            f"  order differs: {not missing and not extra}"
        )

    print(f"MIME list matches the desktop file: {len(expected)} types")


if __name__ == "__main__":
    main()
