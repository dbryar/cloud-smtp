#!/usr/bin/env bash
# Builds the Internet-Draft from its kramdown-rfc source:
#   docs/draft-bryar-econfri-smtp.md  (edit this)
#   -> docs/<docname>.xml             (xml2rfc v3, what the IETF accepts; committed)
#   -> docs/<docname>.txt             (the readable draft; committed)
#   -> docs/<docname>.html            (gitignored)
# Needs kramdown-rfc2629 1.7.43 (gem) and xml2rfc 3.31.0 (pip); CI pins the same versions.
set -euo pipefail
cd "$(dirname "$0")/../docs"
src=draft-bryar-econfri-smtp.md
name=$(sed -n 's/^docname: *//p' "$src")
# drop the Ruby version from the generator comment so output is the same on every machine
kramdown-rfc "$src" | perl -pe 's/ \(Ruby [0-9.]+\)//' > "$name.xml"
xml2rfc --text --html --path . "$name.xml"
echo "built $name.{xml,txt,html}"
