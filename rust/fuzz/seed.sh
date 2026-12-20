#!/usr/bin/env bash
# Fills fuzz/corpus/<target>/ with the test fixtures of each format, so libFuzzer starts from real files.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
fx="$here/../core/tests/fixtures"
seed() { # target, then file name patterns
  local t=$1; shift
  mkdir -p "$here/corpus/$t"
  for p in "$@"; do
    find "$fx" "$here/seeds/$t" -type f -iname "$p" -exec cp {} "$here/corpus/$t/" \; 2>/dev/null || true
  done
}
seed docx '*.docx'
seed odt '*.odt' '*.fodt'
seed rtf '*.rtf'
seed pptx '*.pptx'
seed odp '*.odp' '*.fodp'
seed xlsx '*.xlsx'
seed ods '*.ods' '*.fods'
seed ole2 '*.doc' '*.xls' '*.ppt'
seed text '*.csv' '*.md' '*.txt' '*.xml'
seed pdf '*.pdf'
seed cms '*.der'
seed epub '*.epub'
python3 -I "$here/restore.py" "$here"/corpus/{docx,odt,pptx,odp,xlsx,ods,epub}
for d in "$here"/corpus/*; do echo "$(basename "$d"): $(ls "$d" | wc -l) seeds"; done
