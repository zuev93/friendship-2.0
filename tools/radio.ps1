<#
.SYNOPSIS
  Druzhba-M radio bench CLI (PowerShell 7, no dependencies).

.DESCRIPTION
  radio.ps1 port                         print the CLI COM port (VID_1209 MI_02) or exit 1 "not on USB"
  radio.ps1 wait-usb [-Timeout 30]       wait until the CLI port enumerates and opens
  radio.ps1 run <cmd> [<cmd>...] [-Json] one serial session, print "> cmd" + reply lines
  radio.ps1 snap                         run fwinfo, frontinfo, mode, presel, status, errors, cpu
  radio.ps1 watch <cmd> [-Every 4] [-For 60]   poll, timestamped; summary OK/empty/unknown
  radio.ps1 mode-wait <Mode> [-Timeout 20]     wait for "mode: <Mode>" (Rx, StandBy, ...)
  radio.ps1 cycle [-Count 3] [-RxSeconds 60]   power -> Rx -> watch -> power -> StandBy; PASS/FAIL per cycle
  radio.ps1 flash-main [-Bin path | -Build]    fw_flash.ps1 -Activate, wait-usb, fwinfo
  radio.ps1 flash-front                        fw_flash_front.ps1 -Profile release, then frontinfo

  Reply end rule (cli_task.rs): the CLI is strictly sequential, one line per '\n', and has no
  prompt or terminator. After each command we send `echo <unique token>`; the reply is complete
  when the token line comes back (everything before it is the reply). Bounded by -CmdTimeout.

  Safety: Invoke-Cli refuses TX/PTT/CAT-keying command names (tx, ptt, key, cat, ...) before
  anything is written to the port. Nothing here enables the PA or touches SWD.
#>
param(
    [Parameter(Position = 0)][string]$Command = "help",
    [Parameter(Position = 1, ValueFromRemainingArguments = $true)][string[]]$Rest,
    [switch]$Json,
    [int]$Timeout = 0,
    [int]$Every = 4,
    [int]$For = 60,
    [int]$Count = 3,
    [int]$RxSeconds = 60,
    [int]$CmdTimeout = 5,
    [string]$Bin = "",
    [switch]$Build
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$Denied = '^(tx|ptt|key|keyup|keydown|cat|cattx|xmit|transmit|send|ptton|txon|tune|carrier)$|ptt|^tx'

function Get-CliPort {
    $dev = Get-PnpDevice -Class Ports -Status OK -ErrorAction SilentlyContinue |
        Where-Object { $_.InstanceId -match 'VID_1209.*MI_02' } | Select-Object -First 1
    if ($dev -and $dev.FriendlyName -match '(COM\d+)') { return $Matches[1] }
    return $null
}

function Open-Cli {
    $p = Get-CliPort
    if (-not $p) { throw "not on USB" }
    $sp = New-Object System.IO.Ports.SerialPort $p, 115200, None, 8, One
    $sp.NewLine = "`r`n"
    $sp.DtrEnable = $true
    $sp.RtsEnable = $true
    $sp.ReadTimeout = 200
    $sp.Open()
    $sp.DiscardInBuffer()
    return $sp
}

function Test-Denied([string]$cmd) {
    $first = ($cmd.Trim() -split '\s+')[0].ToLowerInvariant()
    return $first -match $Denied
}

# Send one command, return reply lines (token-terminated). $null if no end token before timeout.
function Invoke-Cli($sp, [string]$cmd, [int]$timeoutSec = $CmdTimeout) {
    if (Test-Denied $cmd) { throw "refused: '$cmd' is a TX/PTT command" }
    $token = "__end_" + [guid]::NewGuid().ToString('N').Substring(0, 8)
    $sp.DiscardInBuffer()
    $sp.Write("$cmd`r`n")
    $sp.Write("echo $token`r`n")
    $acc = New-Object System.Text.StringBuilder
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $timeoutSec) {
        $chunk = $sp.ReadExisting()
        if ($chunk) {
            [void]$acc.Append($chunk)
            $lines = $acc.ToString() -split "\r?\n"
            $idx = [array]::IndexOf($lines, $token)
            if ($idx -ge 0) {
                return @($lines[0..($idx - 1)] | Where-Object { $_ -ne "" })
            }
        } else {
            Start-Sleep -Milliseconds 10
        }
    }
    return $null
}

function Get-ModeName($sp) {
    $r = Invoke-Cli $sp "mode"
    if ($r -and ($r -join "`n") -match 'mode:\s*(\w+|\?)') { return $Matches[1] }
    return $null
}

function Wait-Mode($sp, [string[]]$want, [int]$sec) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $m = $null
    do {
        $m = Get-ModeName $sp
        if ($m -and ($want -contains $m)) { return $m }
        Start-Sleep -Milliseconds 500
    } while ($sw.Elapsed.TotalSeconds -lt $sec)
    return $null
}

function Invoke-Run([string[]]$cmds) {
    $sp = Open-Cli
    try {
        $out = foreach ($c in $cmds) {
            $r = Invoke-Cli $sp $c
            [pscustomobject]@{ cmd = $c; ok = ($null -ne $r); lines = @($r) }
        }
    } finally { $sp.Dispose() }
    if ($Json) { $out | ConvertTo-Json -Depth 4 -AsArray }
    else {
        foreach ($o in $out) {
            "> $($o.cmd)"
            if ($o.ok) { $o.lines } else { "(no end-of-reply within ${CmdTimeout}s)" }
        }
    }
    if ($out | Where-Object { -not $_.ok }) { exit 2 }
}

function Wait-Usb([int]$sec) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    do {
        if (Get-CliPort) {
            try { $sp = Open-Cli; $sp.Dispose(); return $true } catch { }
        }
        Start-Sleep -Milliseconds 500
    } while ($sw.Elapsed.TotalSeconds -lt $sec)
    return $false
}

function Get-Stamp { (Get-Date).ToString("HH:mm:ss") }

switch ($Command) {
    "port" {
        $p = Get-CliPort
        if (-not $p) { Write-Output "not on USB"; exit 1 }
        $p
    }
    "wait-usb" {
        $t = if ($Timeout -gt 0) { $Timeout } else { 30 }
        if (Wait-Usb $t) { Get-CliPort } else { Write-Output "not on USB"; exit 1 }
    }
    "run" {
        if (-not $Rest) { throw "usage: radio.ps1 run <cmd> [<cmd>...]" }
        foreach ($c in $Rest) { if (Test-Denied $c) { throw "refused: '$c' is a TX/PTT command" } }
        Invoke-Run $Rest
    }
    "snap" { Invoke-Run @("fwinfo", "frontinfo", "mode", "presel", "status", "errors", "cpu") }
    "watch" {
        if (-not $Rest) { throw "usage: radio.ps1 watch <cmd> [-Every 4] [-For 60]" }
        $cmd = $Rest -join " "
        $ok = 0; $empty = 0; $unknown = 0
        $sp = Open-Cli
        try {
            $sw = [Diagnostics.Stopwatch]::StartNew()
            while ($true) {
                $r = Invoke-Cli $sp $cmd
                $text = if ($r) { $r -join " | " } else { "" }
                if (-not $r) { $empty++; $text = "(empty)" }
                elseif ($text -match 'unknown|^\?$') { $unknown++ }
                else { $ok++ }
                "[$(Get-Stamp)] $text"
                if ($sw.Elapsed.TotalSeconds + $Every -gt $For) { break }
                Start-Sleep -Seconds $Every
            }
        } finally { $sp.Dispose() }
        "summary: $cmd ok=$ok empty=$empty unknown=$unknown total=$($ok + $empty + $unknown)"
    }
    "mode-wait" {
        if (-not $Rest) { throw "usage: radio.ps1 mode-wait <Mode> [-Timeout 20]" }
        $t = if ($Timeout -gt 0) { $Timeout } else { 20 }
        $sp = Open-Cli
        try { $m = Wait-Mode $sp @($Rest[0]) $t } finally { $sp.Dispose() }
        if ($m) { "mode: $m" } else { Write-Output "timeout waiting for mode $($Rest[0])"; exit 1 }
    }
    "cycle" {
        $sp = Open-Cli
        $fails = 0
        try {
            for ($i = 1; $i -le $Count; $i++) {
                $why = @()
                Invoke-Cli $sp "power" | Out-Null
                $m = Wait-Mode $sp @("Rx", "Degraded") 20
                if (-not $m) { $why += "no Rx" } elseif ($m -eq "Degraded") { $why += "Degraded" }
                $sw = [Diagnostics.Stopwatch]::StartNew()
                $probes = 0; $bad = 0
                while ($sw.Elapsed.TotalSeconds -lt $RxSeconds) {
                    foreach ($c in "frontinfo", "cpu", "errors") {
                        $r = Invoke-Cli $sp $c
                        $probes++
                        if (-not $r -or ($r -join " ") -match 'front_version: unknown') { $bad++ }
                        "[$(Get-Stamp)] $c : $(if ($r) { $r -join ' | ' } else { '(empty)' })"
                    }
                    Start-Sleep -Seconds 4
                }
                if ($bad) { $why += "$bad/$probes bad replies" }
                Invoke-Cli $sp "power" | Out-Null
                if (-not (Wait-Mode $sp @("StandBy") 30)) { $why += "no StandBy" }
                $e = Invoke-Cli $sp "errors"
                "[$(Get-Stamp)] errors : $(if ($e) { $e -join ' | ' } else { '(empty)' })"
                if ($why) { $fails++; "cycle ${i}: FAIL ($($why -join ', '))" } else { "cycle ${i}: PASS" }
            }
        } finally { $sp.Dispose() }
        if ($fails) { exit 1 }
    }
    "flash-main" {
        if ($Build) {
            $vc = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
            Push-Location $root
            try {
                cmd /c "`"$vc`" >nul && cargo build --release -p druzhba-main-controller"
                if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
                $elf = Join-Path $root "target/thumbv8m.main-none-eabihf/release/druzhba-main-controller"
                $Bin = Join-Path ([IO.Path]::GetTempPath()) "druzhba-main-controller.bin"
                & rust-objcopy -O binary --only-section=.vector_table --only-section=.text --only-section=.rodata --only-section=.data $elf $Bin
                if ($LASTEXITCODE -ne 0) { throw "rust-objcopy failed" }
            } finally { Pop-Location }
        }
        if (-not $Bin) { throw "usage: radio.ps1 flash-main -Bin path | -Build" }
        & "$PSScriptRoot\fw_flash.ps1" -BinPath $Bin -Activate
        if ($LASTEXITCODE) { throw "fw_flash.ps1 failed ($LASTEXITCODE)" }
        if (-not (Wait-Usb 90)) { Write-Output "not on USB after activate"; exit 1 }
        Invoke-Run @("fwinfo")
    }
    "flash-front" {
        & "$PSScriptRoot\fw_flash_front.ps1" -Profile release
        $flashExit = $LASTEXITCODE
        if ($flashExit) { [Console]::Error.WriteLine("fw_flash_front.ps1 failed (exit " + $flashExit + "); reason is the FAILED line above"); exit $flashExit }
        if (-not (Wait-Usb 30)) { Write-Output "not on USB"; exit 1 }
        Invoke-Run @("frontinfo")
    }
    default {
        Get-Help $PSCommandPath | Out-String -Width 120 | Write-Output
    }
}
