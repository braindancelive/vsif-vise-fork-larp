param(
    [string]$OutputDirectory = "",
    [string]$CargoTargetDirectory = "",
    [string]$CargoHome = "",
    [switch]$Offline
)

$ErrorActionPreference = "Stop"
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$version = "0.1.25-native.5"
$packageName = "VISF-Native-VISE-$version"
if (-not $OutputDirectory) { $OutputDirectory = Join-Path $repo "dist" }
if (-not $CargoTargetDirectory) { $CargoTargetDirectory = Join-Path $repo "target-release" }
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
$CargoTargetDirectory = [IO.Path]::GetFullPath($CargoTargetDirectory)
New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null

$env:CARGO_TARGET_DIR = $CargoTargetDirectory
if ($CargoHome) { $env:CARGO_HOME = (Resolve-Path -LiteralPath $CargoHome).Path }
$cargoFlags = "--release --locked"
if ($Offline) { $cargoFlags += " --offline" }
$vcvars = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
if ($env:VISF_VCVARS) { $vcvars = $env:VISF_VCVARS }
$hasVcvars = Test-Path -LiteralPath $vcvars

function Invoke-Cargo([string]$arguments) {
    $payload = Join-Path $repo "payload"
    if ($hasVcvars) {
        Push-Location -LiteralPath $payload
        try {
            cmd.exe /d /s /c "call `"$vcvars`" >nul && cargo $arguments"
            if ($LASTEXITCODE -ne 0) { throw "cargo $arguments failed ($LASTEXITCODE)" }
        } finally { Pop-Location }
    } else {
        Push-Location -LiteralPath $payload
        try {
            & cargo @($arguments -split " ")
            if ($LASTEXITCODE -ne 0) { throw "cargo $arguments failed ($LASTEXITCODE)" }
        } finally { Pop-Location }
    }
}

Invoke-Cargo "test --lib $cargoFlags -- --test-threads=1"
Invoke-Cargo "build $cargoFlags"
$dll = Join-Path $CargoTargetDirectory "release\visf_payload.dll"
if (-not (Test-Path -LiteralPath $dll -PathType Leaf)) { throw "Build did not produce $dll" }
$automodeBuild = Join-Path $repo "plugins\visf-automode\build.cmd"
cmd.exe /d /s /c "call `"$automodeBuild`""
if ($LASTEXITCODE -ne 0) { throw "Auto Mode companion build failed" }
$automodeDll = Join-Path $repo "plugins\visf-automode\build\visf-automode.asi"
if (-not (Test-Path -LiteralPath $automodeDll -PathType Leaf)) { throw "Auto Mode companion output is missing" }

$viseRoot = Join-Path $repo "reference\vise-0.9.10"
if ($hasVcvars -and (Test-Path -LiteralPath (Join-Path $viseRoot "sdk\include\vise.h"))) {
    $coreInc = Join-Path $viseRoot "core\include"
    $sdkInc = Join-Path $viseRoot "sdk\include"
    $abiExe = Join-Path $CargoTargetDirectory "abi-check.exe"
    $harnessExe = Join-Path $CargoTargetDirectory "vise-handshake-harness.exe"
    $valHarnessExe = Join-Path $CargoTargetDirectory "vise-valtarget-harness.exe"
    $abiObj = Join-Path $CargoTargetDirectory "abi-check.obj"
    $harnessObj = Join-Path $CargoTargetDirectory "vise-handshake-harness.obj"
    $valHarnessObj = Join-Path $CargoTargetDirectory "vise-valtarget-harness.obj"
    cmd.exe /d /s /c "call `"$vcvars`" >nul && cl /nologo /std:c++20 /EHsc /W4 /I `"$coreInc`" /I `"$sdkInc`" `"$repo\tools\check_vise_abi.cpp`" /Fe:`"$abiExe`" /Fo:`"$abiObj`""
    if ($LASTEXITCODE -ne 0) { throw "VISE ABI guard build failed" }
    & $abiExe
    if ($LASTEXITCODE -ne 0) { throw "VISE ABI layout check failed" }
    cmd.exe /d /s /c "call `"$vcvars`" >nul && cl /nologo /std:c++20 /EHsc /W4 /I `"$sdkInc`" `"$repo\tools\vise_handshake_harness.cpp`" /Fe:`"$harnessExe`" /Fo:`"$harnessObj`""
    if ($LASTEXITCODE -ne 0) { throw "VISE handshake harness build failed" }
    & $harnessExe $dll
    if ($LASTEXITCODE -ne 0) { throw "VISE offline handshake failed" }
    cmd.exe /d /s /c "call `"$vcvars`" >nul && cl /nologo /std:c++20 /EHsc /W4 /I `"$sdkInc`" `"$repo\tools\vise_valtarget_harness.cpp`" /Fe:`"$valHarnessExe`" /Fo:`"$valHarnessObj`""
    if ($LASTEXITCODE -ne 0) { throw "VISE valid-target harness build failed" }
    & $valHarnessExe $dll dormant
    if ($LASTEXITCODE -ne 0) { throw "VISE dormant initialization harness failed" }
    & $valHarnessExe $dll enabled
    if ($LASTEXITCODE -ne 0) { throw "VISE enabled refusal harness failed" }
    $autoHarnessExe = Join-Path $CargoTargetDirectory "automode-harness.exe"
    $autoHarnessObj = Join-Path $CargoTargetDirectory "automode-harness.obj"
    $visfAsi = Join-Path $CargoTargetDirectory "release\visf.asi"
    Copy-Item -LiteralPath $dll -Destination $visfAsi -Force
    cmd.exe /d /s /c "call `"$vcvars`" >nul && cl /nologo /std:c++20 /EHsc /W4 /I `"$sdkInc`" `"$repo\tools\automode_harness.cpp`" /Fe:`"$autoHarnessExe`" /Fo:`"$autoHarnessObj`""
    if ($LASTEXITCODE -ne 0) { throw "Auto Mode harness build failed" }
    & $autoHarnessExe $visfAsi $automodeDll
    if ($LASTEXITCODE -ne 0) { throw "Auto Mode offline contract failed" }
}

$stageRoot = Join-Path $OutputDirectory $packageName
if (Test-Path -LiteralPath $stageRoot) {
    $resolvedOut = (Resolve-Path -LiteralPath $OutputDirectory).Path.TrimEnd('\')
    $resolvedStage = (Resolve-Path -LiteralPath $stageRoot).Path
    if (-not $resolvedStage.StartsWith($resolvedOut + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to clear unexpected staging path: $resolvedStage"
    }
    Remove-Item -LiteralPath $resolvedStage -Recurse -Force
}
New-Item -ItemType Directory -Path (Join-Path $stageRoot "config"), (Join-Path $stageRoot "plugins"), (Join-Path $stageRoot "docs") -Force | Out-Null
# aVIary's GitHub-source importer guesses VISE plugins into {exe}/plugins
# only when the .asi is under a plugins/ directory in the archive.
Copy-Item -LiteralPath $dll -Destination (Join-Path $stageRoot "plugins\visf.asi")
Copy-Item -LiteralPath $automodeDll -Destination (Join-Path $stageRoot "plugins\visf-automode.asi")
foreach ($name in @("README.md", "LICENSE", "CHANGELOG.md", "THIRD-PARTY-NOTICES.md", "THIRD-PARTY-LICENSES.txt")) {
    Copy-Item -LiteralPath (Join-Path $repo $name) -Destination (Join-Path $stageRoot $name)
}
Copy-Item -LiteralPath (Join-Path $repo "config\mods.ini.fragment") -Destination (Join-Path $stageRoot "config\mods.ini.fragment")
Copy-Item -LiteralPath (Join-Path $repo "config\visf-automode.ini.fragment") -Destination (Join-Path $stageRoot "config\visf-automode.ini.fragment")
Copy-Item -LiteralPath (Join-Path $repo "docs\AUTOMODE.md") -Destination (Join-Path $stageRoot "docs\AUTOMODE.md")

$hashLines = foreach ($file in Get-ChildItem -LiteralPath $stageRoot -Recurse -File | Sort-Object FullName) {
    $relative = $file.FullName.Substring($stageRoot.Length + 1).Replace('\', '/')
    $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $relative"
}
Set-Content -LiteralPath (Join-Path $stageRoot "SHA256SUMS.txt") -Value $hashLines -Encoding ascii

$zip = Join-Path $OutputDirectory "$packageName.zip"
Compress-Archive -LiteralPath $stageRoot -DestinationPath $zip -CompressionLevel Optimal -Force
Write-Host "Built $zip"
Write-Host "Release files: plugins/visf.asi, plugins/visf-automode.asi, docs, config fragments, checksums."
