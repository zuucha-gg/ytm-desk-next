$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) {
    throw 'Run this script from an x64 Visual Studio Developer PowerShell.'
}
$tools = (New-Item -Force -ItemType Directory -Path (Join-Path $root 'src-tauri/tools')).FullName
$build = (New-Item -Force -ItemType Directory -Path (Join-Path $root 'src-tauri/target/audio-host')).FullName
& cl.exe /nologo /std:c++20 /utf-8 /EHsc /O2 /MT (Join-Path $PSScriptRoot 'AudioHost.cpp') "/Fo:$build/AudioHost.obj" "/Fe:$tools/YtmAudio.exe" /link mfplat.lib mf.lib mfreadwrite.lib mfuuid.lib ole32.lib
if ($LASTEXITCODE) { throw 'Windows audio helper build failed.' }
& cl.exe /nologo /std:c++20 /utf-8 /EHsc /O2 /MT (Join-Path $PSScriptRoot 'MediaHost.cpp') "/Fo:$build/MediaHost.obj" "/Fe:$tools/YtmMedia.exe" /link windowsapp.lib user32.lib
if ($LASTEXITCODE) { throw 'Windows media controls helper build failed.' }
& cl.exe /nologo /std:c++20 /utf-8 /EHsc /O2 /MT (Join-Path $PSScriptRoot 'MpvHost.cpp') "/Fo:$build/MpvHost.obj" "/Fe:$tools/YtmMpv.exe"
if ($LASTEXITCODE) { throw 'libmpv audio helper build failed.' }
