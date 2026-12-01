param(
  [string]$InstallDir = $PSScriptRoot
)

$ErrorActionPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

function Test-VcRedistX64 {
  $regPaths = @(
    'HKLM:\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64',
    'HKLM:\SOFTWARE\WOW6432Node\Microsoft\VisualStudio\14.0\VC\Runtimes\x64'
  )
  foreach ($rp in $regPaths) {
    try {
      $val = (Get-ItemProperty -Path $rp -Name Installed -ErrorAction Stop).Installed
      if ($val -eq 1) { return $true }
    } catch {}
  }
  if ((Test-Path "$env:WINDIR\System32\vcruntime140.dll") -and (Test-Path "$env:WINDIR\System32\vcruntime140_1.dll")) {
    return $true
  }
  return $false
}

function Find-NodeExe {
  param([string]$Root)
  $candidates = @(
    (Join-Path $Root 'tools\node.exe'),
    (Join-Path $env:ProgramFiles 'nodejs\node.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'nodejs\node.exe'),
    (Join-Path $env:LOCALAPPDATA 'Programs\nodejs\node.exe'),
    (Join-Path $env:LOCALAPPDATA 'app.ytmdesk.desktop.next\runtime\node.exe')
  )
  foreach ($c in $candidates) {
    if ($c -and (Test-Path $c)) { return $c }
  }
  $cmd = Get-Command node.exe -ErrorAction SilentlyContinue
  if ($cmd -and $cmd.Source -and (Test-Path $cmd.Source)) { return $cmd.Source }
  return $null
}

# 1. Visual C++ 2015-2022 Redistributable (x64)
if (-not (Test-VcRedistX64)) {
  try {
    Write-Output "VC++ x64 runtime missing; downloading official installer..."
    $vcExe = Join-Path $env:TEMP 'ytm-vc_redist.x64.exe'
    Invoke-WebRequest -Uri 'https://aka.ms/vs/17/release/vc_redist.x64.exe' -OutFile $vcExe -UseBasicParsing -TimeoutSec 90
    if (Test-Path $vcExe) {
      Write-Output "Installing Microsoft Visual C++ Redistributable (x64)..."
      Start-Process -FilePath $vcExe -ArgumentList '/install', '/passive', '/norestart' -Wait
      Remove-Item $vcExe -Force -ErrorAction SilentlyContinue
    }
  } catch {
    Write-Output "VC++ auto-install skipped: $($_.Exception.Message)"
  }
} else {
  Write-Output "VC++ x64 runtime already present."
}

# 2. Node.js portable runtime (for Phone Connect & Listen Together)
if (-not (Find-NodeExe -Root $InstallDir)) {
  try {
    Write-Output "Node.js runtime missing; downloading official LTS portable node.exe..."
    $ver = 'v22.14.0'
    try {
      $index = Invoke-RestMethod -Uri 'https://nodejs.org/dist/index.json' -TimeoutSec 20
      $lts = $index | Where-Object { $_.lts -and ($_.files -contains 'win-x64-zip') } | Select-Object -First 1
      if ($lts -and $lts.version) { $ver = [string]$lts.version }
    } catch {}

    $zipName = "node-$ver-win-x64.zip"
    $zipUrl = "https://nodejs.org/dist/$ver/$zipName"
    $tmpZip = Join-Path $env:TEMP "ytm-$zipName"
    $tmpDir = Join-Path $env:TEMP "ytm-node-extract-$([guid]::NewGuid().ToString('N'))"
    Invoke-WebRequest -Uri $zipUrl -OutFile $tmpZip -UseBasicParsing -TimeoutSec 180
    if (Test-Path $tmpZip) {
      New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null
      Expand-Archive -Path $tmpZip -DestinationPath $tmpDir -Force
      $extractedNode = Get-ChildItem -Path $tmpDir -Filter 'node.exe' -Recurse -File | Select-Object -First 1
      if ($extractedNode) {
        $toolsDir = Join-Path $InstallDir 'tools'
        if (-not (Test-Path $toolsDir)) { New-Item -ItemType Directory -Path $toolsDir -Force | Out-Null }
        Copy-Item -Path $extractedNode.FullName -Destination (Join-Path $toolsDir 'node.exe') -Force
        Write-Output "Node.js ($ver) installed to $toolsDir\node.exe"
      }
      Remove-Item $tmpZip -Force -ErrorAction SilentlyContinue
      Remove-Item $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
  } catch {
    Write-Output "Node.js auto-install skipped: $($_.Exception.Message)"
  }
} else {
  Write-Output "Node.js runtime already present."
}

exit 0
