param(
    [string]$BinPath = "",
    [string]$Port = "",
    [ValidateSet("debug", "release")]
    [string]$Profile = "debug",
    [ValidateRange(1, 240)]
    [int]$Chunk = 240,
    [int]$VersionWaitSec = 60
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

$FrontErrors = @{
    2  = "BadSize"
    3  = "BadState"
    4  = "BadOffset"
    5  = "FlashErase"
    6  = "FlashWrite"
    7  = "CrcMismatch"
    8  = "FlashEcc (staged image has an uncorrectable ECC line)"
    9  = "Busy"
    10 = "Timeout (main gave up waiting for front)"
    11 = "SpiLinkError (front not answering over SPI)"
}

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

function Read-Response($sp, [int]$timeoutMs) {
    $deadline = (Get-Date).AddMilliseconds($timeoutMs)
    $buf = New-Object System.Collections.Generic.List[byte]
    while ((Get-Date) -lt $deadline) {
        while ($sp.BytesToRead -gt 0) {
            $b = $sp.ReadByte()
            if ($buf.Count -eq 0 -and $b -ne 0x7E) { continue }
            $buf.Add([byte]$b) | Out-Null
            if ($buf.Count -ge 8) {
                $len = [int]$buf[2] + ([int]$buf[3] -shl 8)
                $total = 1 + 1 + 2 + $len + 4
                if ($buf.Count -ge $total) {
                    $arr = $buf.ToArray()
                    $status = $arr[4]
                    if ($status -ne 0) {
                        $code = if ($len -ge 2) { [int]$arr[5] } else { 0 }
                        $name = if ($FrontErrors.ContainsKey($code)) { $FrontErrors[$code] } else { "unknown" }
                        $detail = ""
                        if ($len -ge 8) {
                            $off = [BitConverter]::ToUInt32($arr, 8)
                            $detail = " last front state=$($arr[6]) error=$($arr[7]) offset=$off"
                        }
                        throw "FW error status=$status code=$code ($name)$detail"
                    }
                    return $arr
                }
            }
        }
        Start-Sleep -Milliseconds 5
    }
    throw "timeout waiting FW response (${timeoutMs}ms)"
}

function Send-Cmd($sp, [byte]$cmd, [byte[]]$payload, [int]$timeoutMs) {
    $frame = New-Frame $cmd $payload
    $sp.Write($frame, 0, $frame.Length)
    return Read-Response $sp $timeoutMs
}

function Find-CliPort {
    $dev = Get-PnpDevice -Class Ports -Status OK -ErrorAction SilentlyContinue |
        Where-Object { $_.InstanceId -match 'VID_1209&PID_0001&MI_02' } |
        Select-Object -First 1
    if (-not $dev) { return "" }
    if ($dev.FriendlyName -match '(COM\d+)') { return $Matches[1] }
    return ""
}

function Open-Cli([string]$name) {
    $sp = New-Object System.IO.Ports.SerialPort $name, 115200, None, 8, One
    $sp.ReadTimeout = 1000
    $sp.WriteTimeout = 5000
    $sp.DtrEnable = $true
    $sp.RtsEnable = $true
    $sp.NewLine = "`r`n"
    $sp.Open()
    return $sp
}

function Get-FrontInfo([string]$name) {
    $sp = $null
    try {
        $sp = Open-Cli $name
        Start-Sleep -Milliseconds 200
        if ($sp.BytesToRead -gt 0) { $null = $sp.ReadExisting() }
        $sp.WriteLine("frontinfo")
        $text = ""
        $deadline = (Get-Date).AddMilliseconds(2500)
        while ((Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 100
            if ($sp.BytesToRead -gt 0) { $text += $sp.ReadExisting() }
            if ($text -match 'front_fw_state: [^\r\n]+\r?\n' -or $text -match 'front_version: unknown') { break }
        }
        $info = @{ Raw = $text; Version = ""; State = ""; Swap = "" }
        if ($text -match 'front_version: ([^\r\n]+)') { $info.Version = $Matches[1].Trim() }
        if ($text -match 'front_fw_state: ([^\r\n]+)') { $info.State = $Matches[1].Trim() }
        if ($text -match 'front_swap: ([^\r\n]+)') { $info.Swap = $Matches[1].Trim() }
        return $info
    } catch {
        return @{ Raw = "$_"; Version = ""; State = ""; Swap = "" }
    } finally {
        if ($sp -and $sp.IsOpen) { $sp.Close() }
        if ($sp) { $sp.Dispose() }
    }
}

$sp = $null
$sessionOpen = $false
try {
    if ([string]::IsNullOrEmpty($BinPath)) {
        Write-Host "Building druzhba-front-panel-controller ($Profile)..."
        . "$PSScriptRoot\msvc_lib.ps1"
        Set-MsvcLib
        Push-Location $root
        try {
            $buildArgs = @("build", "-p", "druzhba-front-panel-controller")
            if ($Profile -eq "release") { $buildArgs += "--release" }
            & cargo @buildArgs
            if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
        } finally {
            Pop-Location
        }
        $elf = Join-Path $root "target/thumbv8m.main-none-eabihf/$Profile/druzhba-front-panel-controller"
        if (-not (Test-Path -LiteralPath $elf)) { throw "ELF not found: $elf" }
        $BinPath = Join-Path $root "target/thumbv8m.main-none-eabihf/$Profile/druzhba-front-panel-controller.bin"
        if (Test-Path -LiteralPath $BinPath) { Remove-Item -LiteralPath $BinPath -Force }
        & rust-objcopy -O binary --only-section=.vector_table --only-section=.text --only-section=.rodata --only-section=.data $elf $BinPath
        if ($LASTEXITCODE -ne 0) { throw "rust-objcopy failed" }
    }
    if ($BinPath -match '\.elf$') { throw "refusing .elf; pass a .bin" }
    if (-not (Test-Path -LiteralPath $BinPath)) { throw "bin not found: $BinPath" }

    $bytes = [System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $BinPath))
    if ($bytes.Length -lt 8) { throw "bin too small: $($bytes.Length)" }
    if ($bytes.Length -gt 1MB) { throw "image too large for 1MB bank: $($bytes.Length)" }
    $initSp = [BitConverter]::ToUInt32($bytes, 0)
    $resetVec = [BitConverter]::ToUInt32($bytes, 4)
    if ($initSp -lt 0x20000000 -or $initSp -gt 0x200A0000 -or
        $resetVec -lt 0x08000000 -or $resetVec -gt 0x080FFFFF -or ($resetVec -band 1) -eq 0) {
        throw ("not a front image: SP=0x{0:X8} reset=0x{1:X8}" -f $initSp, $resetVec)
    }

    $text = [System.Text.Encoding]::GetEncoding(28591).GetString($bytes)
    $found = @([regex]::Matches($text, '\d+\.\d+\.\d+\+[0-9a-f]{7}(?:-dirty)?|\d+\.\d+\.\d+\+nogit') | ForEach-Object { $_.Value } | Sort-Object -Unique)
    if ($found.Count -ne 1) { throw "cannot determine build version from image (found: $($found -join ', '))" }
    $expected = $found[0]

    $userPort = $Port
    if ([string]::IsNullOrEmpty($Port)) {
        $Port = Find-CliPort
        if ([string]::IsNullOrEmpty($Port)) { throw "CLI COM (VID_1209 MI_02) not found" }
    }

    $crc = Get-Crc32Ieee $bytes
    Write-Host "Port=$Port target=front size=$($bytes.Length) crc=0x$($crc.ToString('X8')) chunk=$Chunk expected=$expected"

    $sp = Open-Cli $Port
    Start-Sleep -Milliseconds 200
    if ($sp.BytesToRead -gt 0) { $null = $sp.ReadExisting() }

    $null = Send-Cmd $sp 0x01 @() 3000
    Write-Host "FW_INFO ok"

    $begin = New-Object byte[] 9
    $begin[0] = 2
    [BitConverter]::GetBytes([uint32]$bytes.Length).CopyTo($begin, 1)
    [BitConverter]::GetBytes([uint32]$crc).CopyTo($begin, 5)
    Write-Host "FW_BEGIN..."
    $sessionOpen = $true
    $null = Send-Cmd $sp 0x02 $begin 50000
    Write-Host "FW_BEGIN ok"

    $offset = 0
    $t0 = Get-Date
    while ($offset -lt $bytes.Length) {
        $n = [Math]::Min($Chunk, $bytes.Length - $offset)
        $payload = New-Object byte[] (4 + $n)
        [BitConverter]::GetBytes([uint32]$offset).CopyTo($payload, 0)
        [Array]::Copy($bytes, $offset, $payload, 4, $n)
        $timeout = if ($offset -eq 0) { 50000 } else { 30000 }
        $null = Send-Cmd $sp 0x03 $payload $timeout
        $offset += $n
        if (($offset % (32 * 1024)) -lt $Chunk -or $offset -eq $bytes.Length) {
            $sec = [int]((Get-Date) - $t0).TotalSeconds
            Write-Host ("  wrote {0}/{1} ({2}s)" -f $offset, $bytes.Length, $sec)
        }
        if (((Get-Date) - $t0).TotalSeconds -gt 600) { throw "flash exceeded 600s overall budget" }
    }

    Write-Host "FW_COMMIT (front verifies, swaps banks and resets)..."
    $null = Send-Cmd $sp 0x04 @() 45000
    $sessionOpen = $false
    Write-Host "COMMIT ok - main saw front commit and answer after reboot"
    $sp.Close()
    $sp.Dispose()
    $sp = $null

    $deadline = (Get-Date).AddSeconds($VersionWaitSec)
    $info = $null
    while ((Get-Date) -lt $deadline) {
        $cur = if ($userPort) { $userPort } else { Find-CliPort }
        if ($cur) {
            $Port = $cur
            $info = Get-FrontInfo $Port
            if ($info.Version -and $info.Version -ne "unknown") { break }
        }
        Start-Sleep -Seconds 1
    }
    if ($null -eq $info -or -not $info.Version -or $info.Version -eq "unknown") {
        throw "front version not readable via CLI within ${VersionWaitSec}s"
    }
    Write-Host "front_version=$($info.Version) state=$($info.State) swap=$($info.Swap)"
    if ($info.Version -ne $expected) {
        throw "VERSION MISMATCH: front reports '$($info.Version)', built image is '$expected' (front likely rolled back)"
    }
    Write-Host "OK front is running $expected"
    exit 0
} catch {
    Write-Host "FAILED: $_"
    if ($sp -and $sp.IsOpen -and $sessionOpen) {
        try {
            Start-Sleep -Milliseconds 200
            if ($sp.BytesToRead -gt 0) { $null = $sp.ReadExisting() }
            $null = Send-Cmd $sp 0x05 @() 10000
            Write-Host "FW_ABORT sent"
        } catch {
            Write-Host "FW_ABORT failed: $_"
        }
    }
    exit 1
} finally {
    if ($sp) {
        if ($sp.IsOpen) { $sp.Close() }
        $sp.Dispose()
    }
}
