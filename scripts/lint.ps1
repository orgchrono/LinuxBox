#!/usr/bin/env pwsh
[CmdletBinding()]
param(
    [switch]$UxLint,
    [switch]$UxLintOnly,
    [switch]$SkipSchemaCheck,
    [string]$BaseUrl = ""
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

function Invoke-UxLintAudit {
    param([string]$Url)
    $work = Join-Path $RepoRoot ".linuxbox\uxlint-work"
    if (Test-Path $work) { Remove-Item $work -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $work | Out-Null

    $cfgText = (Get-Content -Raw (Join-Path $RepoRoot ".uxlintrc.yml")) -replace "http://127\.0\.0\.1:8080", $Url.TrimEnd("/")
    $browserCandidates = @(
        "C:\Program Files\Google\Chrome\Application\chrome.exe",
        "C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        "$env:LOCALAPPDATA\Google\Chrome\Application\chrome.exe",
        "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        "C:\Program Files\Microsoft\Edge\Application\msedge.exe"
    )
    $browser = $browserCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($browser) {
        $normBrowser = $browser.Replace("\", "/")
        $cfgText += "`nbrowser:`n  executablePath: `"$normBrowser`"`n"
    }
    [System.IO.File]::WriteAllText((Join-Path $work ".uxlintrc.yml"), $cfgText.Replace("`r`n", "`n"))

    $proc = $null
    try {
        if (-not $BaseUrl) {
            Invoke-Step "BUILD HOST WEB-HUB (uxlint)" { & $CargoCmd build -p linuxbox-daemon }
            $daemonExe = Join-Path $RepoRoot "target\debug\linuxbox-daemon.exe"
            $proc = Start-Process -FilePath $daemonExe -ArgumentList @("web-hub", "--port", "18080") -PassThru -WindowStyle Hidden
            $ready = $false
            for ($i = 0; $i -lt 40; $i++) {
                try {
                    $res = Invoke-WebRequest -Uri "$Url/api/auth/status" -UseBasicParsing -TimeoutSec 2
                    if ($res.StatusCode -eq 200) { $ready = $true; break }
                } catch {}
                Start-Sleep -Milliseconds 200
            }
            if (-not $ready) { throw "Ephemeral web-hub did not become ready at $Url" }
        }

        Push-Location $work
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        try {
            for ($attempt = 1; $attempt -le 2; $attempt++) {
                $capRaw = & npx --yes @gyeonghokim/uxlint delegate capture 2>&1 | Out-String
                if ($LASTEXITCODE -ne 0) {
                    Write-Host $capRaw
                    throw "uxlint delegate capture failed with exit code $LASTEXITCODE"
                }
                $jsonStart = $capRaw.IndexOf("{")
                if ($jsonStart -lt 0) { throw "Unexpected uxlint capture output: $capRaw" }
                $capJson = $capRaw.Substring($jsonStart) | ConvertFrom-Json
                $runId = $capJson.run
                $evRaw = & npx --yes @gyeonghokim/uxlint delegate evidence --run $runId 2>&1 | Out-String
                if ($LASTEXITCODE -ne 0) {
                    Write-Host $evRaw
                    throw "uxlint delegate evidence failed with exit code $LASTEXITCODE"
                }
                $evJson = $evRaw.Substring($evRaw.IndexOf("{")) | ConvertFrom-Json
                & npx --yes @gyeonghokim/uxlint delegate discard --run $runId 2>&1 | Out-Null

                $failures = @()
                $timeoutOnly = $true
                foreach ($p in $evJson.pages) {
                    $digest = [string]$p.measurementDigest
                    $reason = [string]$p.captureFailureReason
                    Write-Host "[uxlint] $($p.pageUrl)"
                    if ($digest -match '(Accessibility score:\s*\d+/100)') { Write-Host "         $($matches[1])" }
                    $hasFailRule = ($digest -match 'These accessibility rules were verified as failing')
                    if (($digest -notmatch 'Accessibility score:\s*\d+/100') -and [string]::IsNullOrWhiteSpace($digest)) {
                        $detail = if (-not [string]::IsNullOrWhiteSpace($reason)) { $reason } else { "empty measurementDigest (timeout)" }
                        $failures += "$($p.pageUrl): $detail"
                    } elseif (($digest -notmatch 'Accessibility score:\s*100/100') -or $hasFailRule) {
                        $timeoutOnly = $false
                        $failures += "$($p.pageUrl): $reason`n$digest".Trim()
                    }
                }
                if ($failures.Count -eq 0) {
                    break
                }
                if ($timeoutOnly -and ($attempt -lt 2)) {
                    Write-Warning "[uxlint] Transient empty measurementDigest timeout on attempt $attempt; retrying once..."
                    continue
                }
                throw "uxlint accessibility check must score 100/100 with zero failing rules:`n$($failures -join "`n")"
            }
        } finally {
            $ErrorActionPreference = $prevEap
            Pop-Location
        }
    } finally {
        if ($proc -and -not $proc.HasExited) {
            Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path $work) { Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue }
    }
}

$targetUrl = if ($BaseUrl) { $BaseUrl } else { "http://127.0.0.1:18080" }
if ($UxLintOnly) {
    Invoke-Step "UXLINT WEB HUB AUDIT" { Invoke-UxLintAudit -Url $targetUrl }
    exit 0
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
Invoke-Step "OXLINT (.oxlintrc.json)" { & npx --yes oxlint -c .oxlintrc.json assets/web }
Invoke-Step "HTML-VALIDATE" { & npx --yes html-validate assets/web/*.html }
Invoke-Step "JSCPD ZERO-CLONE" { & npx --yes jscpd --threshold 0 --ignore "target/**,.linuxbox/**,schemas/**,docs/**,i18n/**,boards/**,**/*.json,**/*.toml,**/*.md,**/*.xml" crates assets builder scripts tests }
Invoke-Step "LF & HYGIENE CHECK" {
    & python -B -c "
import pathlib
dirs = ['.agents', '.github', 'assets', 'boards', 'builder', 'catalog', 'crates', 'docs', 'editions', 'i18n', 'profiles', 'remotes', 'schemas', 'scripts', 'tests']
root = ['README.md', 'CONTRIBUTING.md', 'AGENTS.md', 'ABOUT.md', 'RELEASE.md', 'WHATSNEXT.md', 'sources.toml', 'linuxbox.example.toml', '.oxlintrc.json', '.uxlintrc.yml', 'pyproject.toml']
bad = [str(p) for d in dirs if pathlib.Path(d).exists() for p in pathlib.Path(d).rglob('*') if p.is_file() and p.suffix.lower() not in ('.png','.jpg','.jpeg','.ico','.bin','.so','.img','.ttf','.webp') and b'\r\n' in p.read_bytes()]
bad += [f for f in root if pathlib.Path(f).is_file() and b'\r\n' in pathlib.Path(f).read_bytes()]
assert not bad, f'CRLF found: {bad}'
py = [str(p) for p in pathlib.Path('.').rglob('__pycache__') if 'target' not in p.parts]
assert not py, f'__pycache__ found: {py}'
print('LF + __pycache__ hygiene: OK')
"
}

if ($UxLint) {
    Invoke-Step "UXLINT WEB HUB AUDIT" { Invoke-UxLintAudit -Url $targetUrl }
}
Write-Host "[lint.ps1] ALL CHECKS PASSED"
