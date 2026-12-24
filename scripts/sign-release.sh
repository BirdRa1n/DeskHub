#!/usr/bin/env bash
# Signs a release. Writes update.signed and notes.md beside the installer.
#   scripts/sign-release.sh <version> <folder of the installer> < private-key.pem
# The private key comes only through standard input, so no list of processes shows it.
set -euo pipefail
umask 077

version=$1
folder=$2
# Another folder is only for trying updates with a test key, see docs/releases.md.
keys=${HUB_KEYS:-crates/hub-update/keys}
changelog=${HUB_CHANGELOG:-CHANGELOG.md}
file="DeskHub-$version-setup.exe"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "$1" >&2; exit 1; }

[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "$version is not a version"
[[ -f $folder/$file ]] || fail "$file is missing. Is the version in Cargo.toml $version?"
cat > "$work/private.pem"

# Installed copies would refuse any other key, so nothing is published with it.
openssl pkey -in "$work/private.pem" -pubout -out "$work/public.pem"
known=
for key in "$keys"/*.pem; do
    if diff -q --strip-trailing-cr "$key" "$work/public.pem" > /dev/null; then known=$key; fi
done
[[ $known ]] || fail "The app does not know this key. See docs/releases.md."

# What the section of this version says in the changelog.
awk -v title="## $version" '
    { sub(/\r$/, "") }
    /^## / { inside = ($0 == title); next }
    inside && (NF || text) { text = text $0 "\n" }
    END { sub(/\n+$/, "\n", text); printf "%s", text }
' "$changelog" > "$folder/notes.md"
[[ -s $folder/notes.md ]] || fail "$changelog says nothing about $version"

node -e '
    const fs = require("fs");
    const [version, file, folder] = process.argv.slice(1);
    const installer = fs.readFileSync(`${folder}/${file}`);
    const sha256 = require("crypto").createHash("sha256").update(installer).digest("hex");
    const notes = fs.readFileSync(`${folder}/notes.md`, "utf8");
    console.log(JSON.stringify({ version, file, size: installer.length, sha256, notes }));
' "$version" "$file" "$folder" > "$work/manifest"
openssl pkeyutl -sign -rawin -inkey "$work/private.pem" -in "$work/manifest" -out "$work/signature"
openssl pkeyutl -verify -rawin -pubin -inkey "$known" -in "$work/manifest" -sigfile "$work/signature"
{ openssl base64 -A -in "$work/signature"; echo; cat "$work/manifest"; } > "$folder/update.signed"
# The app takes no larger one.
[[ $(wc -c < "$folder/update.signed") -le 32768 ]] || fail "The notes are too long."
