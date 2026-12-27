# Thin PowerShell wrapper around scripts/build.sh (Git Bash).
# All build logic and version pins live solely in scripts/build.sh.
$ErrorActionPreference = 'Stop'

$candidates = @()
$fallbacks = @()
$gitCmd = Get-Command git.exe -ErrorAction SilentlyContinue
if ($gitCmd) {
    $gitRoot = Split-Path -Parent (Split-Path -Parent $gitCmd.Source)
    $candidates += Join-Path $gitRoot 'bin\bash.exe'
    $fallbacks += Join-Path $gitRoot 'usr\bin\bash.exe'
}
foreach ($base in @($env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:LOCALAPPDATA)) {
    if ($base) {
        $candidates += Join-Path $base 'Git\bin\bash.exe'
        $candidates += Join-Path $base 'Programs\Git\bin\bash.exe'
    }
}
$candidates += $fallbacks

$bashExe = $candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (-not $bashExe) {
    Write-Error 'build.ps1: Git Bash (bash.exe) not found. Install Git for Windows and retry.'
    exit 1
}

$scriptSh = (Join-Path $PSScriptRoot 'build.sh') -replace '\\', '/'
$savedPath = $env:PATH
try {
    if ($bashExe -like '*\usr\bin\bash.exe') {
        $env:PATH = "$(Split-Path -Parent $bashExe);$env:PATH"
    }
    # Windows PowerShell 5.1 turns redirected native stderr into a terminating
    # NativeCommandError when ErrorActionPreference is Stop.
    $ErrorActionPreference = 'Continue'
    & $bashExe --noprofile --norc $scriptSh @args
    $rc = $LASTEXITCODE
} finally {
    $env:PATH = $savedPath
}
exit $rc
