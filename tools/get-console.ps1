<#
.SYNOPSIS
Gets Microsoft's console for the built-in terminal, if it isn't there yet.

.DESCRIPTION
Arke has the console inside (docs/terminal.md), and its two files are not in the repository. This
puts them into crates/terminal/console, where the build takes them from: the version in VERSION, as
listed in SHA256SUMS. When they are there already, nothing is downloaded.

They come from Microsoft's package Microsoft.Windows.Console.ConPTY on NuGet, and are only taken
when they are signed by Microsoft. tools/build-portable.ps1 runs this before each build. Arke itself
never downloads anything.

.PARAMETER Update
Takes the newest stable version instead, and writes it to VERSION and SHA256SUMS. Afterwards run the
tests: cargo test -p arke-terminal

.PARAMETER Version
Takes this version instead, newer or older, and writes it down in the same way.

.EXAMPLE
.\tools\get-console.ps1

.EXAMPLE
.\tools\get-console.ps1 -Update
#>
[CmdletBinding()]
param([switch] $Update, [string] $Version)

$ErrorActionPreference = 'Stop'
# Windows PowerShell's progress bar makes the download very slow.
$ProgressPreference = 'SilentlyContinue'

$folder = Join-Path (Split-Path -Parent $PSScriptRoot) 'crates\terminal\console'
$feed = 'https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty'
$utf8 = New-Object System.Text.UTF8Encoding $false
# The files, and where they are in the package.
$files = [ordered] @{
    'conpty.dll'      = 'runtimes/win-x64/native/conpty.dll'
    'OpenConsole.exe' = 'build/native/runtimes/x64/OpenConsole.exe'
}

# The line of SHA256SUMS for a file. Not Get-FileHash: Windows PowerShell 5.1 started from
# PowerShell 7 may not find it.
function Get-SumLine([string] $Path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $hash = [BitConverter]::ToString($sha.ComputeHash([IO.File]::ReadAllBytes($Path)))
    } finally {
        $sha.Dispose()
    }
    return "$($hash.Replace('-', '').ToLowerInvariant())  $(Split-Path -Leaf $Path)"
}

$listedVersion = [IO.File]::ReadAllText((Join-Path $folder 'VERSION')).Trim()
$listed = [IO.File]::ReadAllText((Join-Path $folder 'SHA256SUMS')) -split '\r?\n' | Where-Object { $_ }

if ($Update) {
    if ($Version) { throw 'Give -Update or -Version, not both.' }
    $Version = (Invoke-RestMethod -UseBasicParsing "$feed/index.json").versions |
        Where-Object { $_ -match '^[\d.]+$' } | Sort-Object { [version] $_ } | Select-Object -Last 1
}
if (-not $Version) { $Version = $listedVersion }
if ($Version -notmatch '^\d+(\.\d+)+$') { throw "'$Version' isn't a stable version." }

if ($Version -eq $listedVersion) {
    $missing = $files.Keys | Where-Object {
        $file = Join-Path $folder $_
        -not (Test-Path -LiteralPath $file) -or $listed -notcontains (Get-SumLine $file)
    }
    if (-not $missing) {
        Write-Host "The terminal's console $Version is there already."
        return
    }
}

Write-Host "Downloading the terminal's console $Version from NuGet."
$temp = Join-Path ([IO.Path]::GetTempPath()) "arke-console-$([guid]::NewGuid())"
New-Item -ItemType Directory $temp | Out-Null
try {
    $package = Join-Path $temp 'package.zip'
    try {
        Invoke-WebRequest -UseBasicParsing "$feed/$Version/microsoft.windows.console.conpty.$Version.nupkg" -OutFile $package
    } catch {
        throw "The console $Version can't be downloaded: $($_.Exception.Message)"
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($package)
    $sums = @()
    try {
        foreach ($name in $files.Keys) {
            $entry = $zip.GetEntry($files[$name])
            if (-not $entry) { throw "The package has no $($files[$name]) any more." }
            $file = Join-Path $temp $name
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $file)
            $signature = Get-AuthenticodeSignature -LiteralPath $file
            if ($signature.Status -ne 'Valid' -or
                $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)') {
                throw "$name isn't signed by Microsoft: $($signature.Status), $($signature.SignerCertificate.Subject)"
            }
            $sum = Get-SumLine $file
            if ($Version -eq $listedVersion -and $listed -notcontains $sum) {
                throw "$name of $Version isn't the file SHA256SUMS lists."
            }
            $sums += $sum
        }
    } finally {
        $zip.Dispose()
    }

    # Nothing in the repository changes until both files were checked.
    foreach ($name in $files.Keys) {
        $to = Join-Path $folder $name
        Copy-Item -Force -LiteralPath (Join-Path $temp $name) -Destination $to
        # Else it has the package's date, and cargo may not see that it changed.
        (Get-Item -LiteralPath $to).LastWriteTime = Get-Date
    }
    if ($Version -ne $listedVersion) {
        [IO.File]::WriteAllText((Join-Path $folder 'SHA256SUMS'), (($sums -join "`n") + "`n"), $utf8)
        [IO.File]::WriteAllText((Join-Path $folder 'VERSION'), $Version, $utf8)
    }
} finally {
    Remove-Item -Recurse -Force -LiteralPath $temp
}

if ($Version -eq $listedVersion) {
    Write-Host "The terminal's console $Version is in place." -ForegroundColor Green
} else {
    Write-Host "The terminal's console is $Version now (it was $listedVersion). Next: cargo test -p arke-terminal" -ForegroundColor Green
}
