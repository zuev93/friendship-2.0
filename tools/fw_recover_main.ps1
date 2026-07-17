param(
    [string]$ElfPath = "D:\dev\friendship-2.0\target\thumbv8m.main-none-eabihf\debug\druzhba-main-controller.elf"
)

$ErrorActionPreference = "Stop"
$cli = "C:\Program Files\STMicroelectronics\STM32Cube\STM32CubeProgrammer\bin\STM32_Programmer_CLI.exe"
if (-not (Test-Path $cli)) {
    throw "STM32_Programmer_CLI not found: $cli"
}

if (-not (Test-Path $ElfPath)) {
    $bare = $ElfPath -replace '\.elf$', ''
    if (Test-Path $bare) {
        Copy-Item $bare $ElfPath -Force
    } else {
        throw "ELF not found: $ElfPath — build first: cargo build -p druzhba-main-controller"
    }
}

Write-Host "Connecting under reset, clearing SWAP_BANK..."
& $cli -c port=SWD mode=UR freq=100 reset=HWrst -ob SWAP_BANK=0
if ($LASTEXITCODE -ne 0) { throw "option byte program failed" }

Write-Host "Flashing $ElfPath ..."
& $cli -c port=SWD mode=UR freq=4000 reset=HWrst -d $ElfPath -v -rst
if ($LASTEXITCODE -ne 0) { throw "flash failed" }

Write-Host "Done. Main should boot with SWAP_BANK=0."
