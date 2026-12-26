#!/usr/bin/env bash
# Compares the exports of the DLL with the list of the original.
# Usage: ci/check-exports.sh <oxivr.dll>
set -euo pipefail
export LC_ALL=C

dll=${1:?usage: $0 <oxivr.dll>}
wanted=$(dirname "$0")/../docs/eksporty-libovr.txt

dump=$(x86_64-w64-mingw32-objdump -p "$dll")
# Name lines look like "	[   0] +base[   1]  0001 ovr_Create"; the last word is the name.
found=$(sed -n '/^\[Ordinal\/Name Pointer\] Table/,/^$/p' <<<"$dump" | awk '/^[[:space:]]*\[/ && NR > 1 { print $NF }' | sort -u)

missing=$(comm -23 <(tr -d '\r' <"$wanted" | sort -u) <(echo "$found"))
extra=$(comm -13 <({ tr -d '\r' <"$wanted"; echo DllMain; } | sort -u) <(echo "$found"))

[[ -z $missing ]] || printf 'missing exports:\n%s\n' "$missing" >&2
[[ -z $extra ]] || printf 'unexpected exports:\n%s\n' "$extra" >&2
[[ -z $missing && -z $extra ]] || exit 1
echo "all $(tr -d '\r' <"$wanted" | sort -u | grep -c .) exports are there"
