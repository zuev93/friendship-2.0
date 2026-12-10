function Get-NewestSubdir([string]$dir) {
    if (-not (Test-Path -LiteralPath $dir -PathType Container)) { return $null }
    Get-ChildItem -LiteralPath $dir -Directory |
        Sort-Object { [version](($_.Name -split '\.' | ForEach-Object { [int]("0$_" -replace '\D', '') }) -join '.') } |
        Select-Object -Last 1 -ExpandProperty FullName
}

function Set-MsvcLib {
    if (-not $IsWindows -or $env:LIB) { return }
    $libs = @()
    $kit = Get-NewestSubdir "C:/Program Files (x86)/Windows Kits/10/Lib"
    if ($kit) { $libs += (Join-Path $kit "um/x64"), (Join-Path $kit "ucrt/x64") }
    $roots = @()
    $vswhere = "C:/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe"
    if (Test-Path -LiteralPath $vswhere) {
        $p = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if ($p) { $roots += $p.Trim() }
    }
    $roots += "C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools"
    foreach ($r in $roots) {
        $msvc = Get-NewestSubdir (Join-Path $r "VC/Tools/MSVC")
        if ($msvc) { $libs += Join-Path $msvc "lib/x64"; break }
    }
    $libs = @($libs | Where-Object { Test-Path -LiteralPath $_ -PathType Container })
    if (-not $libs) {
        Write-Warning "no Windows SDK / MSVC lib directories found; LIB left unset"
        return
    }
    $env:LIB = $libs -join ';'
    Write-Host "LIB auto-set: $env:LIB"
}
