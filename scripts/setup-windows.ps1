[CmdletBinding()]
param(
    [switch]$SkipCheck
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

function Test-Tool {
    param([Parameter(Mandatory)][string]$Name)

    return $null -ne (Get-Command $Name -ErrorAction SilentlyContinue)
}

function Invoke-WingetInstall {
    param(
        [Parameter(Mandatory)][string]$Id,
        [string[]]$ExtraArguments = @()
    )

    & winget install --id $Id -e --silent --accept-package-agreements `
        --accept-source-agreements @ExtraArguments
    if ($LASTEXITCODE -ne 0) {
        throw "winget could not install $Id (exit code $LASTEXITCODE)"
    }
}

function Invoke-Rustup {
    param([Parameter(Mandatory)][string[]]$Arguments)

    for ($attempt = 0; $attempt -lt 40; $attempt++) {
        if (Test-Path -LiteralPath $script:RustupPath) {
            & $script:RustupPath @Arguments
            if ($LASTEXITCODE -ne 0) {
                throw "rustup $($Arguments -join ' ') failed (exit code $LASTEXITCODE)"
            }
            return
        }
        Start-Sleep -Milliseconds 250
    }
    throw "rustup did not finish replacing $script:RustupPath"
}

if (-not (Test-Tool "winget")) {
    throw "winget is required. Install or update App Installer from Microsoft Store."
}

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
$wingetLinks = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Links"
$env:Path = "$cargoBin;$wingetLinks;$env:Path"

if (-not (Test-Tool "rustup")) {
    Write-Host "Installing rustup..."
    Invoke-WingetInstall -Id "Rustlang.Rustup"
}
$script:RustupPath = (Get-Command "rustup" -ErrorAction Stop).Source

if (-not (Test-Tool "cmake")) {
    Write-Host "Installing CMake for the current user..."
    Invoke-WingetInstall -Id "Kitware.CMake" -ExtraArguments @("--scope", "user")
}

$arm64 = $env:PROCESSOR_ARCHITECTURE -eq "ARM64"
if (-not $arm64) {
    # The x64 build decodes on the GPU through ggml's Vulkan backend.
    $vulkanSdk = [Environment]::GetEnvironmentVariable("VULKAN_SDK", "Machine")
    if ([string]::IsNullOrWhiteSpace($vulkanSdk)) {
        Write-Host "Installing the Vulkan SDK..."
        Invoke-WingetInstall -Id "KhronosGroup.VulkanSDK"
        $vulkanSdk = [Environment]::GetEnvironmentVariable("VULKAN_SDK", "Machine")
    }
    if ([string]::IsNullOrWhiteSpace($vulkanSdk)) {
        throw "The Vulkan SDK installed but VULKAN_SDK is not set; open a new terminal and rerun."
    }
    $env:VULKAN_SDK = $vulkanSdk
    Write-Host "Using Vulkan SDK: $vulkanSdk"
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
$hasCppTools = $false
if (Test-Path -LiteralPath $vswhere) {
    $cppInstallation = & $vswhere -latest -products * `
        -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
        -property installationPath
    $hasCppTools = -not [string]::IsNullOrWhiteSpace(($cppInstallation -join ""))
}

if (-not $hasCppTools) {
    Write-Host "Installing Visual Studio Build Tools with the C++ workload..."
    Invoke-WingetInstall -Id "Microsoft.VisualStudio.2022.BuildTools" -ExtraArguments @(
        "--override",
        "--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --add Microsoft.VisualStudio.Component.VC.Llvm.Clang --includeRecommended"
    )
}
if ($arm64) {
    # ggml's ARM CPU backend refuses MSVC; build the native core with clang-cl.
    $env:CC = "clang-cl"
    $env:CXX = "clang-cl"
    $env:CMAKE_GENERATOR = "Ninja"
    $env:TRANSCRIBE_CMAKE_ARGS = "-DGGML_NATIVE=OFF -DGGML_OPENMP=OFF"
    Write-Host "ARM64: building with clang-cl and Ninja from a Developer PowerShell for VS."
}

Invoke-Rustup -Arguments @("toolchain", "install", "stable", "--profile", "minimal")
Invoke-Rustup -Arguments @("default", "stable")
$rustTarget = if ($arm64) { "aarch64-pc-windows-msvc" } else { "x86_64-pc-windows-msvc" }
Invoke-Rustup -Arguments @("target", "add", $rustTarget)
Invoke-Rustup -Arguments @("component", "add", "rustfmt", "clippy", "rust-analyzer")

$repository = Split-Path -Parent $PSScriptRoot
Push-Location $repository
try {
    cargo fetch --target $rustTarget
    if (-not $SkipCheck) {
        cargo check --all-targets
    }
}
finally {
    Pop-Location
}

Write-Host "Windows Rust environment is ready."
Write-Host "Next: cargo run -- devices"
