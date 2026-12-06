param(
    [string]$Version = "latest",
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "LinuxBox\bin"),
    [switch]$AddToPath
)

$ErrorActionPreference = "Stop"

$arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
if ($arch -ne "X64") {
    throw "Unsupported Windows architecture '$arch'. Build from source with: cargo build --release -p linuxbox-cli"
}

$asset = "linuxbox-windows-x86_64.exe"
$repoUrl = "https://github.com/orgchrono/LinuxBox/releases"
$baseUrl = if ($Version -eq "latest") { "$repoUrl/latest/download" } else { "$repoUrl/download/$Version" }

$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("linuxbox-install-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null

try {
    $binTmp = Join-Path $tmpDir $asset
    $shaTmp = Join-Path $tmpDir "$asset.sha256"

    Write-Host "Downloading $baseUrl/$asset..."
    Invoke-WebRequest -Uri "$baseUrl/$asset" -OutFile $binTmp -UseBasicParsing
    Invoke-WebRequest -Uri "$baseUrl/$asset.sha256" -OutFile $shaTmp -UseBasicParsing

    $expectedSha = ((Get-Content -Path $shaTmp -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
    $actualSha = (Get-FileHash -Path $binTmp -Algorithm SHA256).Hash.ToLowerInvariant()
    if ([string]::IsNullOrWhiteSpace($expectedSha) -or $expectedSha -ne $actualSha) {
        throw "SHA-256 mismatch for $asset (expected=$expectedSha actual=$actualSha)"
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $dstPath = Join-Path $InstallDir "linuxbox.exe"
    Move-Item -Path $binTmp -Destination $dstPath -Force
    Write-Host "Installed $asset -> $dstPath"

    if ($AddToPath) {
        $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
        $entries = if ($userPath) { $userPath -split ';' | Where-Object { $_ } } else { @() }
        if ($entries -notcontains $InstallDir) {
            $newPath = (($entries + $InstallDir) -join ';')
            [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
            Write-Host "Added '$InstallDir' to User PATH (open a new shell to pick it up)."
        }
    }
}
finally {
    Remove-Item -Path $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
