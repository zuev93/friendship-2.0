param(
    [string]$ElfPath = "D:\dev\friendship-2.0\target\thumbv8m.main-none-eabihf\debug\druzhba-main-controller.elf",
    [string]$BinPath = "D:\dev\friendship-2.0\target\thumbv8m.main-none-eabihf\debug\druzhba-main-controller.bin",
    [ValidateSet("soft", "hard", "por")]
    [string]$ResetMode = "hard",
    [int]$UsbWaitSec = 8
)

$ErrorActionPreference = "Stop"
$cli = "C:\Program Files\STMicroelectronics\STM32Cube\STM32CubeProgrammer\bin\STM32_Programmer_CLI.exe"
if (-not (Test-Path $cli)) { throw "Cube CLI missing: $cli" }
if (-not (Test-Path $ElfPath)) {
    $bare = $ElfPath -replace '\.elf$', ''
    if (Test-Path $bare) { Copy-Item $bare $ElfPath -Force } else { throw "ELF missing: $ElfPath" }
}
if (-not (Test-Path $BinPath)) { throw "BIN missing: $BinPath — build flash image first" }

function Invoke-Cube([string[]]$Args) {
    Write-Host ("CUBE: " + ($Args -join ' '))
    & $cli @Args
    if ($LASTEXITCODE -ne 0) { throw "cube exit $LASTEXITCODE" }
}

function Get-Swap {
    $out = & $cli -c port=SWD mode=UR freq=100 -ob displ 2>&1 | Out-String
    if ($out -match 'SWAP_BANK\s*:\s*0x([01])') { return [int]$Matches[1] }
    return -1
}

function Wait-UsbCli([int]$sec) {
    for ($i = 0; $i -lt $sec; $i++) {
        $dev = Get-PnpDevice -Class Ports -Status OK -ErrorAction SilentlyContinue |
            Where-Object { $_.InstanceId -match 'VID_1209&PID_0001&MI_02' } |
            Select-Object -First 1
        if ($dev -and $dev.FriendlyName -match '(COM\d+)') {
            return $Matches[1]
        }
        Start-Sleep -Seconds 1
    }
    return $null
}

function Test-Cli([string]$port) {
    $p = New-Object System.IO.Ports.SerialPort $port, 115200, None, 8, One
    $p.ReadTimeout = 1000
    $p.WriteTimeout = 1000
    $p.DtrEnable = $true
    $p.RtsEnable = $true
    $p.NewLine = "`r`n"
    try {
        $p.Open()
        Start-Sleep -Milliseconds 200
        if ($p.BytesToRead -gt 0) { $null = $p.ReadExisting() }
        $p.WriteLine("fwinfo")
        Start-Sleep -Milliseconds 400
        $r = $p.ReadExisting()
        return $r
    } catch {
        return "ERR:$($_.Exception.Message)"
    } finally {
        if ($p.IsOpen) { $p.Close() }
        $p.Dispose()
    }
}

function Do-Reset {
    switch ($ResetMode) {
        "soft" { Invoke-Cube @("-c","port=SWD","mode=UR","freq=100","-rst") }
        "hard" { Invoke-Cube @("-c","port=SWD","mode=UR","freq=100","-hardRst") }
        "por" {
            Write-Host "POR: unplug board power 3s then press Enter"
            Read-Host | Out-Null
        }
    }
}

Write-Host "=== PREP: SWAP=0, flash bank1 ELF, flash bank2 BIN identical ==="
Invoke-Cube @("-c","port=SWD","mode=UR","freq=100","reset=HWrst","-ob","SWAP_BANK=0")
Invoke-Cube @("-c","port=SWD","mode=UR","freq=4000","-d",$ElfPath,"-v")
Invoke-Cube @("-c","port=SWD","mode=UR","freq=4000","-d",$BinPath,"0x08100000","-v")
Do-Reset
$port = Wait-UsbCli $UsbWaitSec
Write-Host "SWAP0 USB port=$port swap=$(Get-Swap)"
if ($port) { Write-Host (Test-Cli $port) } else { Write-Host "FAIL: no USB at SWAP=0" }

Write-Host "=== SET SWAP=1 ==="
Invoke-Cube @("-c","port=SWD","mode=UR","freq=100","reset=HWrst","-ob","SWAP_BANK=1")
Write-Host "swap now=$(Get-Swap)"
Do-Reset
$port = Wait-UsbCli $UsbWaitSec
Write-Host "SWAP1 USB port=$port"
if ($port) {
    Write-Host (Test-Cli $port)
    Write-Host "PASS: USB alive after SWAP=1 ($ResetMode reset)"
} else {
    Write-Host "FAIL: no USB after SWAP=1 ($ResetMode reset)"
}

Write-Host "=== RECOVER SWAP=0 + reflash ELF ==="
Invoke-Cube @("-c","port=SWD","mode=UR","freq=100","reset=HWrst","-ob","SWAP_BANK=0")
Invoke-Cube @("-c","port=SWD","mode=UR","freq=4000","-d",$ElfPath,"-v","-rst")
$port = Wait-UsbCli $UsbWaitSec
Write-Host "recover port=$port"
if ($port) { Write-Host (Test-Cli $port) }
