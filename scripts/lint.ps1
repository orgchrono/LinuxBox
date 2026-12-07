#!/usr/bin/env pwsh
[CmdletBinding()]
param(
    [switch]$SkipSchemaCheck
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if ((Test-Path $CargoBin) -and ($env:PATH -notlike "*$CargoBin*")) {
    $env:PATH = "$CargoBin;" + $env:PATH
}
$env:PYTHONDONTWRITEBYTECODE = "1"
$CargoCmd = if (Get-Command cargo.exe -ErrorAction SilentlyContinue) { "cargo.exe" } else { "cargo" }

function Invoke-Step {
    param([string]$Title, [scriptblock]$Action)
    Write-Host "=== $Title ==="
    $global:LASTEXITCODE = 0
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "Step '$Title' failed with exit code $LASTEXITCODE"
    }
}

foreach ($lang in @("en-US", "pt-BR", "es-ES")) {
    Invoke-Step "SSOT VALIDATE ($lang)" { & $CargoCmd run -p linuxbox-cli -- --lang $lang --config linuxbox.example.toml validate }
}
if (-not $SkipSchemaCheck) {
    Invoke-Step "SCHEMA EXPORT & DRIFT CHECK" {
        $tmpSchemas = Join-Path $RepoRoot ".linuxbox\tmp-schemas"
        if (Test-Path $tmpSchemas) { Remove-Item $tmpSchemas -Recurse -Force }
        try {
            & $CargoCmd run -p linuxbox-cli -- --config linuxbox.example.toml schema export --out $tmpSchemas
            if ($LASTEXITCODE -ne 0) { return }
            & python -B -c "
import pathlib, sys
repo = pathlib.Path('schemas')
tmp = pathlib.Path(sys.argv[1])
exp = sorted(p.name for p in tmp.glob('*.json'))
cur = sorted(p.name for p in repo.glob('*.json'))
assert exp == cur, f'Schema file mismatch: {cur} vs {exp}'
for name in exp:
    a, b = (repo / name).read_bytes(), (tmp / name).read_bytes().replace(b'\r\n', b'\n')
    assert a == b, f'Schema drift in schemas/{name}; run cargo run -p linuxbox-cli -- schema export --out schemas'
print(f'Schemas up to date ({len(exp)} files)')
" $tmpSchemas
        } finally {
            if (Test-Path $tmpSchemas) { Remove-Item $tmpSchemas -Recurse -Force -ErrorAction SilentlyContinue }
        }
    }
}
Invoke-Step "CLIPPY HOST PEDANTIC" { & $CargoCmd clippy --workspace --all-targets -- -W clippy::pedantic -D warnings }
Invoke-Step "CLIPPY ARMV7 PEDANTIC" { & $CargoCmd clippy --target armv7-unknown-linux-musleabihf -p linuxbox-daemon -- -W clippy::pedantic -D warnings }
Invoke-Step "CARGO TEST WORKSPACE" { & $CargoCmd test --workspace }
Invoke-Step "PYTHON UNITTEST" { & python -B -m unittest discover -s tests/python -v }
Invoke-Step "RUFF CHECK" { & python -B -m ruff check . }
$pyTargets = @("assets/kodi/addons/service.linuxbox.accounts", "assets/kodi/addons/plugin.video.linuxbox.ytfree", "tests/python")
Invoke-Step "MYPY CHECK" { & python -B -m mypy @pyTargets }
Invoke-Step "TY CHECK" { & python -B -m ty check @pyTargets }

$shellcheck = if (Get-Command shellcheck -ErrorAction SilentlyContinue) { "shellcheck" } else { Join-Path $env:USERPROFILE ".local\bin\shellcheck.exe" }
if (-not (Test-Path $shellcheck) -and -not (Get-Command $shellcheck -ErrorAction SilentlyContinue)) {
    throw "shellcheck not found on PATH or $shellcheck"
}
$gitBash = if (Get-Command bash -ErrorAction SilentlyContinue) { (Get-Command bash).Source } else { "C:\Program Files\Git\bin\bash.exe" }
if (Test-Path "C:\Program Files\Git\bin\bash.exe") { $gitBash = "C:\Program Files\Git\bin\bash.exe" }

$shFiles = @()
$shFiles += Get-ChildItem -Path "scripts\*.sh", "builder\*.sh", "crates\linuxbox-cli\src\ota\apply_ota.sh", "assets\desktop\xinitrc", "assets\etc\profile.d\linuxbox-env.sh" -File
$shFiles += Get-ChildItem -Path "assets\init.d", "assets\usr-local-bin" -File | Where-Object {
    (Get-Content $_.FullName -TotalCount 1 -ErrorAction SilentlyContinue) -match '^#!.*\b(sh|bash)\b'
}
Invoke-Step "BASH -N SYNTAX" {
    foreach ($f in $shFiles) {
        $rel = $f.FullName.Substring($RepoRoot.Length + 1).Replace("\", "/")
        & $gitBash -n $rel
        if ($LASTEXITCODE -ne 0) { return }
    }
}
Invoke-Step "POWERSHELL AST SYNTAX" {
    foreach ($psFile in Get-ChildItem -Path "scripts\*.ps1" -File) {
        $tokens = $null
        $parseErrors = $null
        [void][System.Management.Automation.Language.Parser]::ParseFile($psFile.FullName, [ref]$tokens, [ref]$parseErrors)
        if ($parseErrors.Count -gt 0) {
            throw "PowerShell syntax error in $($psFile.Name): $($parseErrors[0].Message)"
        }
    }
    Write-Host "PowerShell AST syntax: OK"
}
Invoke-Step "SHELLCHECK (-S warning)" { & $shellcheck -S warning ($shFiles | ForEach-Object { $_.FullName }) }
Invoke-Step "JSCPD ZERO-CLONE" { & npx --yes jscpd --threshold 0 --ignore "target/**,.linuxbox/**,schemas/**,docs/**,i18n/**,boards/**,**/*.json,**/*.toml,**/*.md,**/*.xml" crates assets builder scripts tests }
Invoke-Step "LF & HYGIENE CHECK" {
    & python -B -c "
import pathlib
dirs = ['.agents', '.github', 'assets', 'boards', 'builder', 'catalog', 'crates', 'docs', 'editions', 'i18n', 'profiles', 'remotes', 'schemas', 'scripts', 'tests']
root = ['README.md', 'CONTRIBUTING.md', 'AGENTS.md', 'ABOUT.md', 'RELEASE.md', 'WHATSNEXT.md', 'sources.toml', 'linuxbox.example.toml', 'pyproject.toml']
bad = [str(p) for d in dirs if pathlib.Path(d).exists() for p in pathlib.Path(d).rglob('*') if p.is_file() and p.suffix.lower() not in ('.png','.jpg','.jpeg','.ico','.bin','.so','.img','.ttf','.webp') and b'\r\n' in p.read_bytes()]
bad += [f for f in root if pathlib.Path(f).is_file() and b'\r\n' in pathlib.Path(f).read_bytes()]
assert not bad, f'CRLF found: {bad}'
py = [str(p) for p in pathlib.Path('.').rglob('__pycache__') if 'target' not in p.parts]
assert not py, f'__pycache__ found: {py}'
print('LF + __pycache__ hygiene: OK')
"
}

Write-Host "[lint.ps1] ALL CHECKS PASSED"
