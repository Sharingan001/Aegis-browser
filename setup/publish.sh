#!/usr/bin/env bash
# Signs the installer in the current folder and publishes it as a preview.
# Needs VERSION, and KEY: the text of the private key. Without KEY it signs with a key
# made on the spot, checks that, publishes nothing and fails.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ -n "${KEY:-}" ]; then
    printf '%s\n' "$KEY" >"$work/key"
    base64 -d "$root/src/update-key.pub" | openssl pkey -pubin -inform DER -out "$work/public"
else
    openssl genpkey -algorithm ed25519 -out "$work/key"
    openssl pkey -in "$work/key" -pubout -out "$work/public"
fi

sha256=$(sha256sum aegis-setup.exe | cut -d ' ' -f 1)
printf 'aegis-update %s %s' "$VERSION" "$sha256" >"$work/text"
openssl pkeyutl -sign -rawin -inkey "$work/key" -in "$work/text" -out "$work/signature"
# With the key inside Aegis: a wrong secret must not reach users.
openssl pkeyutl -verify -rawin -pubin -inkey "$work/public" -in "$work/text" -sigfile "$work/signature"
printf '{"version":"%s","sha256":"%s","signature":"%s"}\n' \
    "$VERSION" "$sha256" "$(base64 -w 0 "$work/signature")" >update.json

if [ -z "${KEY:-}" ]; then
    echo "::error::Aegis $VERSION was not published: the repository has no secret named AEGIS_UPDATE_KEY."
    exit 1
fi
gh release create "v$VERSION" aegis-setup.exe update.json --prerelease --target "$GITHUB_SHA" \
    --title "Aegis $VERSION (preview)" --notes-file "$root/docs/RELEASE_NOTES.md"
