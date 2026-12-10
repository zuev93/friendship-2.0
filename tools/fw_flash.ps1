param(
    [Parameter(Mandatory = $true)]
    [string]$BinPath,
    [string]$Port = "",
    [ValidateSet("main", "front")]
    [string]$Target = "main",
    [int]$Chunk = 256,
    [switch]$Activate
)

if ($Activate) {
    Write-Host "Activate sets SWAP_BANK and resets. The running bank is not erased."
}

$ErrorActionPreference = "Stop"

function Get-Crc32Ieee([byte[]]$data) {
    $mask = [uint64]4294967295
    $poly = [uint64]3988292384
    $crc = $mask
    foreach ($b in $data) {
        $crc = ($crc -bxor [uint64]([byte]$b)) -band $mask
        for ($i = 0; $i -lt 8; $i++) {
            if (($crc -band 1) -ne 0) {
                $crc = (($crc -shr 1) -bxor $poly) -band $mask
            } else {
                $crc = ($crc -shr 1) -band $mask
            }
        }
    }
    return [uint32](($crc -bxor $mask) -band $mask)
}

function New-Frame([byte]$cmd, [byte[]]$payload) {
    if ($null -eq $payload) { $payload = [byte[]]@() }
    $len = [uint16]$payload.Length
    $crcInput = New-Object byte[] (3 + $payload.Length)
    $crcInput[0] = $cmd
    $crcInput[1] = [byte]($len -band 0xFF)
    $crcInput[2] = [byte](($len -shr 8) -band 0xFF)
    if ($payload.Length -gt 0) {
        [Array]::Copy($payload, 0, $crcInput, 3, $payload.Length)
    }
    $crc = Get-Crc32Ieee $crcInput
    $frame = New-Object byte[] (1 + 1 + 2 + $payload.Length + 4)
    $frame[0] = 0x7E
    $frame[1] = $cmd
    $frame[2] = $crcInput[1]
    $frame[3] = $crcInput[2]
    if ($payload.Length -gt 0) {
        [Array]::Copy($payload, 0, $frame, 4, $payload.Length)
    }
    $off = 4 + $payload.Length
    $frame[$off] = [byte]($crc -band 0xFF)
    $frame[$off + 1] = [byte](($crc -shr 8) -band 0xFF)
    $frame[$off + 2] = [byte](($crc -shr 16) -band 0xFF)
    $frame[$off + 3] = [byte](($crc -shr 24) -band 0xFF)
    return $frame
}

function Read-Response($port, [int]$timeoutMs = 10000) {
    $deadline = (Get-Date).AddMilliseconds($timeoutMs)
    $buf = New-Object System.Collections.Generic.List[byte]
    while ((Get-Date) -lt $deadline) {
        while ($port.BytesToRead -gt 0) {
            $b = $port.ReadByte()
            if ($buf.Count -eq 0 -and $b -ne 0x7E) { continue }
            $buf.Add([byte]$b) | Out-Null
            if ($buf.Count -ge 8) {
                $len = [int]$buf[2] + ([int]$buf[3] -shl 8)
                $total = 1 + 1 + 2 + $len + 4
                if ($buf.Count -ge $total) {
                    $arr = $buf.ToArray()
                    $status = $arr[4]
                    if ($status -ne 0) {
                        $code = if ($len -ge 2) { $arr[5] } else { 0 }
                        throw "FW error status=$status code=$code"
                    }
                    return $arr
                }
            }
        }
        Start-Sleep -Milliseconds 5
    }
    throw "timeout waiting FW response (${timeoutMs}ms)"
}

if (-not (Test-Path -LiteralPath $BinPath)) {
    throw "bin not found: $BinPath"
}

if ([string]::IsNullOrEmpty($Port)) {
    $dev = Get-PnpDevice -Class Ports -Status OK -ErrorAction SilentlyContinue |
        Where-Object { $_.InstanceId -match 'VID_1209&PID_0001&MI_02' } |
        Select-Object -First 1
    if (-not $dev) { throw "CLI COM (VID_1209 MI_02) not found" }
    if ($dev.FriendlyName -match '(COM\d+)') { $Port = $Matches[1] }
    else { throw "cannot parse COM from $($dev.FriendlyName)" }
}

$bytes = [System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $BinPath))
if ($bytes.Length -eq 0) { throw "empty bin" }
if ($bytes.Length -gt 1MB) { throw "image too large for 1MB bank: $($bytes.Length)" }

$crc = Get-Crc32Ieee $bytes
$targetId = if ($Target -eq "front") { 2 } else { 1 }
if ($Target -eq "front" -and $Chunk -gt 240) {
    $Chunk = 240
}
Write-Host "Port=$Port target=$Target size=$($bytes.Length) crc=0x$($crc.ToString('X8')) chunk=$Chunk"

$sp = New-Object System.IO.Ports.SerialPort $Port, 115200, None, 8, One
$sp.ReadTimeout = 1000
$sp.WriteTimeout = 5000
$sp.DtrEnable = $true
$sp.RtsEnable = $true
$sp.Open()
try {
    Start-Sleep -Milliseconds 200
    if ($sp.BytesToRead -gt 0) { $null = $sp.ReadExisting() }

    $sp.Write((New-Frame 0x01 @()), 0, 8)
    $info = Read-Response $sp 3000
    Write-Host ("FW_INFO ok len={0}" -f $info.Length)

    $begin = New-Object byte[] 9
    $begin[0] = [byte]$targetId
    [BitConverter]::GetBytes([uint32]$bytes.Length).CopyTo($begin, 1)
    [BitConverter]::GetBytes([uint32]$crc).CopyTo($begin, 5)
    Write-Host "FW_BEGIN..."
    $frame = New-Frame 0x02 $begin
    $sp.Write($frame, 0, $frame.Length)
    $beginTimeout = if ($Target -eq "main") { 25000 } else { 5000 }
    $null = Read-Response $sp $beginTimeout
    Write-Host "FW_BEGIN ok"

    $offset = 0
    $t0 = Get-Date
    while ($offset -lt $bytes.Length) {
        $n = [Math]::Min($Chunk, $bytes.Length - $offset)
        $payload = New-Object byte[] (4 + $n)
        [BitConverter]::GetBytes([uint32]$offset).CopyTo($payload, 0)
        [Array]::Copy($bytes, $offset, $payload, 4, $n)
        $frame = New-Frame 0x03 $payload
        $sp.Write($frame, 0, $frame.Length)
        $dataTimeout = if ($offset -eq 0 -and $Target -eq "front") { 25000 } else { 8000 }
        $null = Read-Response $sp $dataTimeout
        $offset += $n
        if (($offset % (32 * 1024)) -eq 0 -or $offset -eq $bytes.Length) {
            $sec = [int]((Get-Date) - $t0).TotalSeconds
            Write-Host ("  wrote {0}/{1} ({2}s)" -f $offset, $bytes.Length, $sec)
        }
        if (((Get-Date) - $t0).TotalSeconds -gt 180) {
            throw "flash exceeded 180s overall budget"
        }
    }

    Write-Host "FW_COMMIT (verify only, no swap)..."
    $sp.Write((New-Frame 0x04 @()), 0, 8)
    $null = Read-Response $sp 15000
    Write-Host "COMMIT ok — image verified in inactive bank"

    if ($Activate -and $Target -eq "main") {
        Write-Host "FW_ACTIVATE (swap+reset)..."
        $sp.NewLine = "`r`n"
        $sp.WriteLine("fwactivate")
        Start-Sleep -Milliseconds 500
        if ($sp.BytesToRead -gt 0) {
            Write-Host $sp.ReadExisting()
        }
        Write-Host "device should reset if inactive bank bootable"
    } else {
        Write-Host "Image staged. To boot it: open CLI and send: fwactivate"
        Write-Host "Or re-run with -Activate (main only)"
    }
} finally {
    if ($sp.IsOpen) { $sp.Close() }
    $sp.Dispose()
}

if ($Activate -and $Target -eq "main") {
    Start-Sleep -Seconds 3
    $usbDeadline = (Get-Date).AddSeconds(90)
    do {
        $cli = Get-PnpDevice -Class Ports -Status OK -ErrorAction SilentlyContinue |
            Where-Object { $_.InstanceId -match 'VID_1209&PID_0001&MI_02' } |
            Select-Object -First 1
        if ($cli) { break }
        Start-Sleep -Seconds 1
    } while ((Get-Date) -lt $usbDeadline)
    if ($cli -and $cli.FriendlyName -match '(COM\d+)') {
        $checkPort = $Matches[1]
        Write-Host "Re-check $checkPort..."
        $sp2 = New-Object System.IO.Ports.SerialPort $checkPort, 115200, None, 8, One
        $sp2.DtrEnable = $true; $sp2.RtsEnable = $true; $sp2.NewLine = "`r`n"
        try {
            $sp2.Open()
            Start-Sleep -Milliseconds 400
            if ($sp2.BytesToRead -gt 0) { $null = $sp2.ReadExisting() }
            $sp2.WriteLine('fwinfo')
            Start-Sleep -Milliseconds 400
            Write-Host $sp2.ReadExisting()
        } catch {
            Write-Host "Post-activate CLI failed: $_"
            Write-Host "Recovery: tools/fw_recover_main.ps1 (ST-Link, SWAP_BANK=0 + reflash)"
            exit 1
        } finally {
            if ($sp2.IsOpen) { $sp2.Close() }
            $sp2.Dispose()
        }
    } else {
        Write-Host "Device not back on USB after 90 s — run tools/fw_recover_main.ps1"
        exit 1
    }
}
