#!/bin/sh
set -eu

REPO_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$REPO_ROOT"

UXLINT=0
UXLINT_ONLY=0
SKIP_SCHEMA=0
BASE_URL=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --uxlint) UXLINT=1 ;;
    --uxlint-only) UXLINT_ONLY=1 ;;
    --skip-schema-check) SKIP_SCHEMA=1 ;;
    --base-url)
      shift
      [ "$#" -gt 0 ] || { echo "ERR: --base-url requires a value" >&2; exit 2; }
      BASE_URL="$1"
      ;;
    *)
      echo "Usage: $0 [--uxlint] [--uxlint-only] [--skip-schema-check] [--base-url URL]" >&2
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

run_uxlint_audit() {
  target_url="$1"
  work="$REPO_ROOT/.linuxbox/uxlint-work"
  rm -rf "$work"
  mkdir -p "$work"
  server_pid=""

  cleanup_uxlint() {
    if [ -n "$server_pid" ]; then
      kill "$server_pid" 2>/dev/null || true
      wait "$server_pid" 2>/dev/null || true
    fi
    rm -rf "$work"
  }
  trap cleanup_uxlint EXIT INT TERM

  "$PY" -B - "$REPO_ROOT/.uxlintrc.yml" "$work/.uxlintrc.yml" "${target_url%/}" <<'EOF_CFG'
import pathlib, shutil, sys
src, dst, url = sys.argv[1:]
txt = pathlib.Path(src).read_text(encoding="utf-8").replace("http://127.0.0.1:8080", url)
for cand in ("/usr/bin/google-chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"):
    if pathlib.Path(cand).is_file():
        txt += f'\nbrowser:\n  executablePath: "{cand}"\n'
        break
else:
    found = shutil.which("google-chrome") or shutil.which("chromium")
    if found:
        txt += f'\nbrowser:\n  executablePath: "{found}"\n'
pathlib.Path(dst).write_text(txt, encoding="utf-8", newline="\n")
EOF_CFG

  if [ -z "$BASE_URL" ]; then
    cargo build -p linuxbox-daemon
    "$REPO_ROOT/target/debug/linuxbox-daemon" web-hub --port 18080 >/dev/null 2>&1 &
    server_pid=$!
    ready=0
    i=0
    while [ "$i" -lt 40 ]; do
      if curl -sf "${target_url%/}/api/auth/status" >/dev/null 2>&1; then
        ready=1
        break
      fi
      i=$((i + 1))
      sleep 0.2
    done
    [ "$ready" = "1" ] || { echo "ERR: ephemeral web-hub failed at $target_url" >&2; return 1; }
  fi

  attempt=1
  while [ "$attempt" -le 2 ]; do
    cap_file="$work/capture.json"
    ev_file="$work/evidence.json"
    (cd "$work" && npx --yes @gyeonghokim/uxlint delegate capture >"$cap_file")
    run_id=$("$PY" -B - "$cap_file" <<'EOF_ID'
import json, pathlib, sys
raw = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
print(json.loads(raw[raw.find("{"):])["run"])
EOF_ID
)
    (cd "$work" && npx --yes @gyeonghokim/uxlint delegate evidence --run "$run_id" >"$ev_file")
    (cd "$work" && npx --yes @gyeonghokim/uxlint delegate discard --run "$run_id" >/dev/null 2>&1 || true)

    rc=0
    "$PY" -B - "$ev_file" <<'EOF_EV' || rc=$?
import json, pathlib, re, sys
raw = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
doc = json.loads(raw[raw.find("{"):])
bad, timeout_only = [], True
for p in doc.get("pages", []):
    dig = str(p.get("measurementDigest", ""))
    reason = str(p.get("captureFailureReason", "") or "")
    score = re.search(r"Accessibility score:\s*(\d+)/100", dig)
    print(f"[uxlint] {p.get('pageUrl')} | {score.group(0) if score else 'no-score'}")
    fail_rule = "These accessibility rules were verified as failing" in dig
    if not score and not dig.strip():
        bad.append(f"{p.get('pageUrl')}: {reason or 'empty measurementDigest (timeout)'}")
    elif (not score or score.group(1) != "100") or fail_rule:
        timeout_only = False
        bad.append(f"{p.get('pageUrl')}: {reason}\n{dig}".strip())
if bad:
    print("uxlint accessibility check must score 100/100 with zero failing rules:\n" + "\n".join(bad), file=sys.stderr)
    raise SystemExit(42 if timeout_only else 1)
EOF_EV
    if [ "$rc" -eq 0 ]; then
      break
    elif [ "$rc" -eq 42 ] && [ "$attempt" -lt 2 ]; then
      echo "[uxlint] Transient empty measurementDigest timeout on attempt $attempt; retrying once..." >&2
      attempt=$((attempt + 1))
      continue
    else
      return 1
    fi
  done

  trap - EXIT INT TERM
  cleanup_uxlint
}

target_url="${BASE_URL:-http://127.0.0.1:18080}"
if [ "$UXLINT_ONLY" = "1" ]; then
  run_uxlint_audit "$target_url"
  exit 0
fi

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

npx --yes oxlint -c .oxlintrc.json assets/web
npx --yes html-validate assets/web/*.html
npx --yes jscpd --threshold 0 --ignore "target/**,.linuxbox/**,schemas/**,docs/**,i18n/**,boards/**,**/*.json,**/*.toml,**/*.md,**/*.xml" crates assets builder scripts tests

"$PY" -B - <<'EOF_LF'
import pathlib
dirs = [".agents", ".github", "assets", "boards", "builder", "catalog", "crates", "docs", "editions", "i18n", "profiles", "remotes", "schemas", "scripts", "tests"]
root = ["README.md", "CONTRIBUTING.md", "AGENTS.md", "ABOUT.md", "RELEASE.md", "WHATSNEXT.md", "sources.toml", "linuxbox.example.toml", ".oxlintrc.json", ".uxlintrc.yml", "pyproject.toml"]
bad = [str(p) for d in dirs if pathlib.Path(d).exists() for p in pathlib.Path(d).rglob("*") if p.is_file() and p.suffix.lower() not in (".png",".jpg",".jpeg",".ico",".bin",".so",".img",".ttf",".webp") and b"\r\n" in p.read_bytes()]
bad += [f for f in root if pathlib.Path(f).is_file() and b"\r\n" in pathlib.Path(f).read_bytes()]
assert not bad, f"CRLF found: {bad}"
py = [str(p) for p in pathlib.Path(".").rglob("__pycache__") if "target" not in p.parts]
assert not py, f"__pycache__ found: {py}"
EOF_LF

if [ "$UXLINT" = "1" ]; then
  run_uxlint_audit "$target_url"
fi
echo "[lint.sh] ALL CHECKS PASSED"
