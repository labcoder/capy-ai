$ErrorActionPreference = 'Stop'

if ($PSVersionTable.PSVersion.Major -lt 6) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
}

$RepoUrl = 'https://github.com/labcoder/capy-ai'
$ApiUrl = 'https://api.github.com/repos/labcoder/capy-ai'

$Arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if (-not [Environment]::Is64BitOperatingSystem -or $Arch -ne 'AMD64') {
    throw "Unsupported Windows architecture '$Arch'. Prebuilt Windows binaries target x86_64-pc-windows-msvc only. Install via Cargo: cargo install capy-ai"
}
$Target = 'x86_64-pc-windows-msvc'

function Resolve-LatestTag {
    try {
        $resp = Invoke-WebRequest -UseBasicParsing -Method Head -Uri "$RepoUrl/releases/latest"
        $finalUri = if ($resp.BaseResponse.ResponseUri) {
            $resp.BaseResponse.ResponseUri.AbsoluteUri
        } elseif ($resp.BaseResponse.RequestMessage -and $resp.BaseResponse.RequestMessage.RequestUri) {
            $resp.BaseResponse.RequestMessage.RequestUri.AbsoluteUri
        } else {
            ''
        }
        if ($finalUri -match '/releases/tag/([^/?#]+)') {
            return $Matches[1]
        }
    } catch {
        # Fall back to GitHub API below
    }

    try {
        $release = Invoke-RestMethod -Uri "$ApiUrl/releases/latest" -Headers @{
            Accept       = 'application/vnd.github+json'
            'User-Agent' = 'capy-installer'
        }
        if ($release.tag_name) {
            return [string]$release.tag_name
        }
    } catch {
        # Handled below
    }

    throw "Could not determine latest release for labcoder/capy-ai. Set `$env:CAPY_VERSION = 'X.Y.Z' or check $RepoUrl/releases."
}

$RawVersion = if ($env:CAPY_VERSION) { $env:CAPY_VERSION } else { Resolve-LatestTag }
$Version = $RawVersion -replace '^v', ''
if ($Version -notmatch '^\d+\.\d+\.\d+(-[A-Za-z0-9.-]+)?$') {
    throw "Invalid version '$RawVersion' (expected X.Y.Z or vX.Y.Z)."
}

$BaseUrl = if ($env:CAPY_RELEASE_BASE_URL) { $env:CAPY_RELEASE_BASE_URL } else { "$RepoUrl/releases/download/v$Version" }
$BaseUrl = $BaseUrl.TrimEnd('/')

$Archive = "capy-v$Version-$Target.zip"
$InstallDir = if ($env:CAPY_INSTALL_DIR) { $env:CAPY_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'capy\bin' }
$InstallDir = $InstallDir.TrimEnd('\', '/')

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("capy-install-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $TempDir -Force | Out-Null

try {
    $ArchivePath = Join-Path $TempDir $Archive
    $SumsPath = Join-Path $TempDir 'SHA256SUMS.txt'
    $ExtractDir = Join-Path $TempDir 'extract'

    Write-Host "Downloading $Archive..."
    Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/$Archive" -OutFile $ArchivePath
    Invoke-WebRequest -UseBasicParsing -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath

    $ExpectedHash = $null
    foreach ($line in Get-Content -Path $SumsPath -Encoding UTF8) {
        if ($line -match '^\s*([0-9a-fA-F]{64})\s+\*?(.+?)\s*$') {
            if ($Matches[2] -eq $Archive) {
                $ExpectedHash = $Matches[1].ToLowerInvariant()
                break
            }
        }
    }

    if (-not $ExpectedHash) {
        throw "SHA256SUMS.txt does not contain a valid SHA-256 entry for $Archive."
    }

    if (Get-Command Get-FileHash -ErrorAction SilentlyContinue) {
        $ActualHash = (Get-FileHash -Path $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    } else {
        $sha = [System.Security.Cryptography.SHA256]::Create()
        try {
            $stream = [System.IO.File]::OpenRead($ArchivePath)
            try {
                $ActualHash = ([BitConverter]::ToString($sha.ComputeHash($stream)) -replace '-', '').ToLowerInvariant()
            } finally {
                $stream.Dispose()
            }
        } finally {
            $sha.Dispose()
        }
    }
    if ($ActualHash -ne $ExpectedHash) {
        throw "SHA-256 checksum mismatch for $Archive (expected $ExpectedHash, got $ActualHash). Aborting install."
    }

    if (Get-Command Expand-Archive -ErrorAction SilentlyContinue) {
        Expand-Archive -Path $ArchivePath -DestinationPath $ExtractDir -Force
    } else {
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        if (Test-Path -Path $ExtractDir) {
            Remove-Item -Path $ExtractDir -Recurse -Force
        }
        [System.IO.Compression.ZipFile]::ExtractToDirectory($ArchivePath, $ExtractDir)
    }
    $SrcExe = Join-Path $ExtractDir "capy-$Target\capy.exe"
    if (-not (Test-Path -Path $SrcExe -PathType Leaf)) {
        throw "Archive $Archive did not contain expected binary capy-$Target\capy.exe."
    }

    if (-not (Test-Path -Path $InstallDir)) {
        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    }

    $DestExe = Join-Path $InstallDir 'capy.exe'
    $TmpExe = Join-Path $InstallDir (".capy." + [System.Guid]::NewGuid().ToString('N') + ".exe")
    try {
        Copy-Item -Path $SrcExe -Destination $TmpExe -Force
        Move-Item -Path $TmpExe -Destination $DestExe -Force
    } finally {
        if (Test-Path -Path $TmpExe) {
            Remove-Item -Path $TmpExe -Force -ErrorAction SilentlyContinue
        }
    }

    $PathUpdated = $false
    if ($env:CAPY_NO_MODIFY_PATH -ne '1') {
        $UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $Entries = @()
        if ($UserPath) {
            $Entries = $UserPath -split ';' | Where-Object { $_ -ne '' }
        }
        $AlreadyInUserPath = $false
        foreach ($entry in $Entries) {
            if ($entry.TrimEnd('\', '/') -ieq $InstallDir) {
                $AlreadyInUserPath = $true
                break
            }
        }
        if (-not $AlreadyInUserPath) {
            $NewUserPath = if ($UserPath -and $UserPath.Trim() -ne '') {
                "$($UserPath.TrimEnd(';'));$InstallDir"
            } else {
                $InstallDir
            }
            [Environment]::SetEnvironmentVariable('Path', $NewUserPath, 'User')
            $PathUpdated = $true
        }

        $SessionEntries = ($env:Path -split ';') | Where-Object { $_ -ne '' }
        $InSessionPath = $false
        foreach ($entry in $SessionEntries) {
            if ($entry.TrimEnd('\', '/') -ieq $InstallDir) {
                $InSessionPath = $true
                break
            }
        }
        if (-not $InSessionPath) {
            $env:Path = if ($env:Path) { "$($env:Path.TrimEnd(';'));$InstallDir" } else { $InstallDir }
        }
    }

    $InstalledVersion = $null
    try {
        $InstalledVersion = (& $DestExe --version 2>$null | Select-Object -First 1)
    } catch {
        $InstalledVersion = $null
    }
    if (-not $InstalledVersion) {
        $InstalledVersion = "capy $Version"
    }

    Write-Host "Installed $InstalledVersion to $DestExe"
    if ($PathUpdated) {
        Write-Host "Added $InstallDir to your User PATH. Restart your terminal if 'capy' is not found in existing shells."
    }
    Write-Host "Next steps: run 'capy --help' or 'capy auth login'."
} finally {
    if (Test-Path -Path $TempDir) {
        Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
