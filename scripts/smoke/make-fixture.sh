#!/usr/bin/env bash
# Rebuilds tests/fixtures/smoke-recipe/ from the bundled recipe snapshot: the bootstrap section plus
# the four framework blocks (kora-theme, kora-lib, kora-sql, kora-core), and the snapshot's
# server.cfg, permissions.cfg and kora.sql. Run after scripts/update-recipe-snapshot.sh.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
snap="$root/crates/kora-core/assets/recipe"
out="$root/tests/fixtures/smoke-recipe"
mkdir -p "$out"
python3 -I - "$snap/recipe.yaml" "$out/recipe.yaml" <<'EOF'
import sys
src, dst = sys.argv[1], sys.argv[2]
lines = open(src).read().split('\n')
first_block = next(i for i, l in enumerate(lines) if l.startswith('# @kora id:'))
out = lines[:first_block]
out[1:1] = ['# Smoke-test fixture: the bootstrap section and the four framework blocks of the bundled',
            '# recipe snapshot (crates/kora-core/assets/recipe). Regenerate with scripts/smoke/make-fixture.sh.']
blocks, i = {}, first_block
while i < len(lines):
    if lines[i].startswith('# @kora id:'):
        j = i
        while j < len(lines) and lines[j].strip():
            j += 1
        blocks[lines[i].split(':', 1)[1].strip()] = lines[i:j]
        i = j
    i += 1
for want in ('kora-theme', 'kora-lib', 'kora-sql', 'kora-core'):
    out += blocks[want] + ['']
open(dst, 'w').write('\n'.join(out).rstrip('\n') + '\n')
EOF
cp "$snap/server.cfg" "$snap/permissions.cfg" "$snap/kora.sql" "$out/"
echo "wrote $out"
