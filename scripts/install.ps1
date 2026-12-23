# One-line Windows installer for Extended R (xr) — MIT, 0% libR
# Usage: irm https://alrobles.github.io/xr/install.ps1 | iex
$ErrorActionPreference = "Stop"

$Repo = if ($env:XR_REPO) { $env:XR_REPO } else { "alrobles/xr" }
$Version = if ($env:XR_VERSION) { $env:XR_VERSION } else { "latest" }
$InstallDir = if ($env:XR_INSTALL_DIR) { $env:XR_INSTALL_DIR } else { Join-Path $env:USERPROFILE ".xr\bin" }
$DataDir = if ($env:XR_DATA_DIR) { $env:XR_DATA_DIR } else { Join-Path $env:USERPROFILE ".xr\stubs" }
$ArchiveDir = $env:XR_ARCHIVE_DIR
$Target = "x86_64-pc-windows-msvc"

if ($Version -eq "latest") {
  if ($ArchiveDir) {
    $cand = Get-ChildItem -Path $ArchiveDir -Filter "xr-v*-$Target.zip" | Select-Object -First 1
    if (-not $cand) { throw "No xr-v*-$Target.zip found in $ArchiveDir" }
    $Ver = ($cand.BaseName -replace '^xr-v', '' -replace "-$Target$", '')
  } else {
    $rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest"
    $Ver = ($rel.tag_name -replace '^v', '')
  }
} else {
  $Ver = ($Version -replace '^v', '')
}

$ArchiveName = "xr-v$Ver-$Target.zip"
$PkgDirName = "xr-v$Ver-$Target"
$SumsName = "SHA256SUMS-$Target.txt"

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("xr-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
  $ArchivePath = Join-Path $TmpDir $ArchiveName
  $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"

  if ($ArchiveDir) {
    Copy-Item (Join-Path $ArchiveDir $ArchiveName) $ArchivePath
    $SrcSums = Join-Path $ArchiveDir $SumsName
    if (-not (Test-Path $SrcSums)) { $SrcSums = Join-Path $ArchiveDir "SHA256SUMS.txt" }
    Copy-Item $SrcSums $SumsPath
  } else {
    $BaseUrl = "https://github.com/$Repo/releases/download/v$Ver"
    Write-Host "Downloading $ArchiveName from $BaseUrl..."
    Invoke-WebRequest -Uri "$BaseUrl/$ArchiveName" -OutFile $ArchivePath
    try {
      Invoke-WebRequest -Uri "$BaseUrl/$SumsName" -OutFile $SumsPath
    } catch {
      Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath
    }
  }

  $ExpectedLine = Get-Content $SumsPath | Where-Object { $_ -match "\s+\*?$([regex]::Escape($ArchiveName))$" } | Select-Object -First 1
  if (-not $ExpectedLine) { throw "Checksum entry for $ArchiveName not found in SHA256SUMS" }
  $ExpectedHash = ($ExpectedLine -split '\s+')[0].ToLowerInvariant()
  $ActualHash = (Get-FileHash -Path $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($ExpectedHash -ne $ActualHash) {
    throw "SHA-256 mismatch for ${ArchiveName}: expected $ExpectedHash, got $ActualHash"
  }
  Write-Host "Verified SHA-256 ($ActualHash)"

  Expand-Archive -Path $ArchivePath -DestinationPath $TmpDir -Force
  $ExtractRoot = Join-Path $TmpDir $PkgDirName

  New-Item -ItemType Directory -Force -Path $InstallDir, $DataDir | Out-Null
  Copy-Item (Join-Path $ExtractRoot "bin\xr.exe") (Join-Path $InstallDir "xr.exe") -Force
  Copy-Item (Join-Path $ExtractRoot "bin\xr-worker.exe") (Join-Path $InstallDir "xr-worker.exe") -Force

  $StubsSrc = Join-Path $ExtractRoot "stubs"
  if (Test-Path $StubsSrc) {
    Copy-Item -Path (Join-Path $StubsSrc "*") -Destination $DataDir -Recurse -Force
  }

  if ($env:XR_NO_MODIFY_PATH -ne "1") {
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $UserPath) { $UserPath = "" }
    $Parts = $UserPath -split ';' | Where-Object { $_ -ne "" }
    if ($Parts -notcontains $InstallDir) {
      $NewPath = if ($UserPath) { "$UserPath;$InstallDir" } else { $InstallDir }
      [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
      $env:Path = "$env:Path;$InstallDir"
      Write-Host "Added $InstallDir to user PATH."
    }
  }

  Write-Host "Installed xr.exe and xr-worker.exe to $InstallDir"
  & (Join-Path $InstallDir "xr.exe") --version
} finally {
  Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
