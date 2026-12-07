#!/bin/sh
set -eu

REPO_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$REPO_ROOT"

SKIP_SCHEMA=0
SKIP_RUST=0
SKIP_EXTRAS=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --skip-schema-check) SKIP_SCHEMA=1 ;;
    --skip-rust) SKIP_RUST=1 ;;
    --skip-extras) SKIP_EXTRAS=1 ;;
    *)
      echo "Usage: $0 [--skip-schema-check] [--skip-rust] [--skip-extras]" >&2
      exit 2
      ;;
  esac
  shift
done

export PYTHONDONTWRITEBYTECODE=1
PY=$(command -v python3 2>/dev/null || command -v python)

run_py_mod() {
  mod="$1"
  shift
  if command -v "$mod" >/dev/null 2>&1; then
    "$mod" "$@"
  else
    "$PY" -B -m "$mod" "$@"
  fi
}

if [ "$SKIP_RUST" != "1" ]; then
  for lang in en-US pt-BR es-ES; do
    cargo run -p linuxbox-cli -- --lang "$lang" --config linuxbox.example.toml validate
  done
  if [ "$SKIP_SCHEMA" != "1" ]; then
    TMP_SCHEMAS="$REPO_ROOT/.linuxbox/tmp-schemas"
    rm -rf "$TMP_SCHEMAS"
    cargo run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out "$TMP_SCHEMAS"
    "$PY" -B - "$TMP_SCHEMAS" <<'EOF_SCH'
import pathlib, sys
repo = pathlib.Path("schemas")
tmp = pathlib.Path(sys.argv[1])
exp = sorted(p.name for p in tmp.glob("*.json"))
cur = sorted(p.name for p in repo.glob("*.json"))
assert exp == cur, f"Schema file mismatch: {cur} vs {exp}"
for name in exp:
    assert (repo / name).read_bytes() == (tmp / name).read_bytes(), f"Schema drift in schemas/{name}"
EOF_SCH
    rm -rf "$TMP_SCHEMAS"
  fi
  cargo clippy --workspace --all-targets -- -W clippy::pedantic -D warnings
  cargo clippy --target armv7-unknown-linux-musleabihf -p linuxbox-daemon -- -W clippy::pedantic -D warnings
  cargo test --workspace
fi

if [ "$SKIP_EXTRAS" != "1" ]; then
  "$PY" -B -m unittest discover -s tests/python -v
  run_py_mod ruff check .
  run_py_mod mypy assets/kodi/addons/service.linuxbox.accounts assets/kodi/addons/plugin.video.linuxbox.ytfree tests/python
  run_py_mod ty check assets/kodi/addons/service.linuxbox.accounts assets/kodi/addons/plugin.video.linuxbox.ytfree tests/python

  set -- scripts/*.sh builder/*.sh crates/linuxbox-cli/src/ota/apply_ota.sh assets/desktop/xinitrc assets/etc/profile.d/linuxbox-env.sh
  for cand in assets/init.d/* assets/usr-local-bin/*; do
    [ -f "$cand" ] || continue
    if head -n 1 "$cand" | grep -qE '^#!.*\b(sh|bash)\b'; then
      set -- "$@" "$cand"
    fi
  done
  for f in "$@"; do
    bash -n "$f"
  done
  shellcheck -S warning "$@"

  if command -v gcc >/dev/null 2>&1; then
    for csrc in assets/c/*.c; do
      case "$csrc" in
        *linuxbox-wvcheck.c|*linuxbox-kodi-db.c|*linuxbox-cursor.c|*linuxbox-perf-hud.c|*linuxbox-control.c) libs="-ldl" ;;
        *) libs="" ;;
      esac
      gcc -std=c11 -O2 -Wall -Wextra -Werror -fstack-protector-strong -D_FORTIFY_SOURCE=2 -pthread -Iassets/c "$csrc" -o "/tmp/$(basename "$csrc" .c).out" $libs
    done
    rm -f /tmp/*.out
  fi

  npx --yes jscpd --threshold 0 --ignore "target/**,.linuxbox/**,schemas/**,docs/**,i18n/**,boards/**,**/*.json,**/*.toml,**/*.md,**/*.xml" crates assets builder scripts tests

  "$PY" -B - <<'EOF_LF'
import pathlib
dirs = [".agents", ".github", "assets", "boards", "builder", "catalog", "crates", "docs", "editions", "i18n", "profiles", "remotes", "schemas", "scripts", "tests"]
root = ["README.md", "CONTRIBUTING.md", "AGENTS.md", "ABOUT.md", "RELEASE.md", "WHATSNEXT.md", "sources.toml", "linuxbox.example.toml", "pyproject.toml"]
bad = [str(p) for d in dirs if pathlib.Path(d).exists() for p in pathlib.Path(d).rglob("*") if p.is_file() and p.suffix.lower() not in (".png",".jpg",".jpeg",".ico",".bin",".so",".img",".ttf",".webp") and b"\r\n" in p.read_bytes()]
bad += [f for f in root if pathlib.Path(f).is_file() and b"\r\n" in pathlib.Path(f).read_bytes()]
assert not bad, f"CRLF found: {bad}"
py = [str(p) for p in pathlib.Path(".").rglob("__pycache__") if "target" not in p.parts]
assert not py, f"__pycache__ found: {py}"
EOF_LF
fi

echo "[lint.sh] ALL CHECKS PASSED"
