#!/usr/bin/env bash
# Creates the GPG key that release builds sign the RPM with.
#
# Fedora 45's RPM 6 refuses to install an unsigned package by default. With
# the RPM_GPG_PRIVATE_KEY secret set (and RPM_GPG_PASSPHRASE, the key's
# passphrase), scripts/linux-bundles.sh signs the RPM and the release
# publishes the public key as RPM-GPG-KEY-librelog.asc; without them the RPM
# ships unsigned as before.
#
# Usage: scripts/create-rpm-signing-key.sh [output-directory]
# The directory receives the secret key, its passphrase and the public key,
# readable only by you. Back it up: a new key makes users import it again.
set -euo pipefail

out_dir="${1:-$HOME/.librelog-rpm-signing}"
name="${LIBRELOG_RPM_SIGNING_NAME:-Librelog RPM Signing}"
email="${LIBRELOG_RPM_SIGNING_EMAIL:-rpm-signing@librelog.invalid}"
secret="$out_dir/librelog-rpm-signing.secret.asc"
public="$out_dir/RPM-GPG-KEY-librelog.asc"
password_file="$out_dir/librelog-rpm-signing.password"

if [[ -e "$secret" ]]; then
  echo "$secret already exists. Move it away first if you really want a new key." >&2
  exit 1
fi

umask 077
mkdir -p "$out_dir"
GNUPGHOME="$(mktemp -d)"
export GNUPGHOME
trap 'rm -rf "$GNUPGHOME"' EXIT

openssl rand -base64 32 | tr -d '\n' > "$password_file"
gpg --batch --pinentry-mode loopback --passphrase-file "$password_file" \
  --quick-generate-key "$name <$email>" rsa4096 sign 5y
fingerprint="$(gpg --batch --list-secret-keys --with-colons | awk -F: '$1 == "fpr" { print $10; exit }')"
gpg --batch --pinentry-mode loopback --passphrase-file "$password_file" \
  --armor --export-secret-keys "$fingerprint" > "$secret"
gpg --batch --armor --export "$fingerprint" > "$public"

cat <<MSG
Created $secret
Key: $name <$email>
Fingerprint: $fingerprint

Store it as repository secrets without printing it:

  gh secret set RPM_GPG_PRIVATE_KEY -R Arturgrr/librelog < "$secret"
  gh secret set RPM_GPG_PASSPHRASE -R Arturgrr/librelog < "$password_file"

Keep $out_dir backed up and private.
MSG
