<#
.SYNOPSIS
Builds an Arke release into the arke-portable folder, leaving the settings there alone.

.DESCRIPTION
The folder always has the same name, so a shortcut to its arke.exe keeps working. Only arke.exe,
arke.previous.exe (the last version) and README.md (from packaging/portable/README.md) change; the
files "portable" and "windows-integration" are created when missing (see -NoWindowsIntegration).
The data folder with the settings is neither read nor changed. If the Arke in that folder is
running, the script asks to close it and waits.

.PARAMETER OutDir
Where the arke-portable folder is. The repository's dist by default.

.PARAMETER NoWindowsIntegration
Doesn't create "windows-integration", the file that lets this portable copy change Windows (Start
menu, startup, opening folders, Win+E). A file that is already there stays.

.EXAMPLE
.\tools\build-portable.ps1
#>
[CmdletBinding()]
param([string] $OutDir, [switch] $NoWindowsIntegration)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) { $OutDir = Join-Path $root 'dist' }
$OutDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
$folder = Join-Path $OutDir 'arke-portable'
$exe = Join-Path $folder 'arke.exe'
$previous = Join-Path $folder 'arke.previous.exe'
$new = Join-Path $folder 'arke.exe.new'
$utf8 = New-Object System.Text.UTF8Encoding $false

# Windows doesn't let a running exe be opened for writing.
function Test-InUse([string] $Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return $false }
    try {
        [IO.File]::Open($Path, 'Open', 'ReadWrite', 'None').Dispose()
        return $false
    } catch [IO.IOException] {
        return $true
    }
}

# Not Get-FileHash: Windows PowerShell 5.1 started from PowerShell 7 may not find it.
function Get-Sha256([string] $Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($Path)
    try {
        return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '').ToLowerInvariant()
    } finally {
        $stream.Dispose()
        $sha.Dispose()
    }
}

function Get-GitText([string[]] $Arguments) {
    $text = & git -C $root @Arguments
    if ($LASTEXITCODE -ne 0) { throw "git $Arguments failed" }
    return ($text -join "`n").Trim()
}

# 1. Build. The arke-portable folder doesn't change until this has succeeded.
$commit = Get-GitText 'rev-parse', '--short=8', 'HEAD'
$branch = Get-GitText 'rev-parse', '--abbrev-ref', 'HEAD'
# Documentation and tools don't end up in the exe.
$changed = Get-GitText 'status', '--porcelain', '--', '.', ':!CLAUDE.md', ':!SECURITY_AUDIT.md', ':!tools', ':!packaging'
Write-Host "Building Arke: branch $branch, commit $commit. This can take about 20 minutes."
if ($changed) { Write-Warning 'The repository has uncommitted changes; they go into this build too.' }

# The terminal's console, which goes into the exe. Downloads it only when it isn't there.
& (Join-Path $PSScriptRoot 'get-console.ps1')

$target = Join-Path $root 'target'
Push-Location $root
try {
    & cargo build --release --locked -p arke-app --bin arke --target-dir $target
    if ($LASTEXITCODE -ne 0) { throw 'The build failed. The arke-portable folder was not changed.' }
} finally {
    Pop-Location
}

# 2. Is it the right build? `arke --version` answers "arke 0.15.1 (1a2b3c4d)".
$built = Join-Path $target 'release\arke.exe'
$answer = (& $built --version | Out-String).Trim()
if ($answer -notmatch '^arke (\S+) \((\w+)\)$') { throw "The new build gave an unexpected version: '$answer'" }
$version = $Matches[1]
if ($Matches[2] -ne $commit) { throw "Built commit $($Matches[2]) instead of $commit. Run the script again." }
$hash = Get-Sha256 $built

# 3. Replace the exe.
New-Item -ItemType Directory -Force $folder | Out-Null
if (-not (Test-Path -LiteralPath $exe)) {
    Copy-Item -LiteralPath $built -Destination $exe
    $result = 'Done'
} elseif ((Get-Sha256 $exe) -eq $hash) {
    # Replacing it with itself would only push out the real previous version.
    $result = 'This build is already there, exe unchanged'
} else {
    try {
        Copy-Item -LiteralPath $built -Destination $new
        if ((Test-InUse $exe) -or (Test-InUse $previous)) {
            Write-Host ''
            Write-Host 'The new version is built, but the Arke in this folder is running.' -ForegroundColor Yellow
            Write-Host 'Close it (its icon near the clock too: right-click, "Quit Arke"); the script then goes on by itself.'
            Write-Host 'Ctrl+C cancels the update and keeps the current version.'
            while ((Test-InUse $exe) -or (Test-InUse $previous)) { Start-Sleep -Seconds 1 }
        }
        # In one step: the old exe becomes arke.previous.exe and the new one takes its place.
        [IO.File]::Replace($new, $exe, $previous)
    } finally {
        if (Test-Path -LiteralPath $new) { Remove-Item -LiteralPath $new }
    }
    $result = 'Updated, the last version is kept as arke.previous.exe'
}

$markers = @('portable')
if (-not $NoWindowsIntegration) { $markers += 'windows-integration' }
foreach ($name in $markers) {
    $marker = Join-Path $folder $name
    if (-not (Test-Path -LiteralPath $marker)) { New-Item -ItemType File $marker | Out-Null }
}

# 4. The README about this very build.
$readme = [IO.File]::ReadAllText((Join-Path $root 'packaging\portable\README.md'), $utf8)
$values = @{
    version = $version
    commit  = if ($changed) { "$commit plus uncommitted changes" } else { $commit }
    branch  = $branch
    date    = (Get-Item -LiteralPath $built).LastWriteTime.ToString('yyyy-MM-dd HH:mm')
    sha256  = $hash
}
foreach ($name in $values.Keys) { $readme = $readme.Replace("{$name}", $values[$name]) }
[IO.File]::WriteAllText((Join-Path $folder 'README.md'), $readme, $utf8)

Write-Host ''
Write-Host "${result}: Arke $version ($commit)" -ForegroundColor Green
Write-Host $exe
