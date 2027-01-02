# An example plugin for Arke (docs/plugins.md). Works in Windows PowerShell 5.1 and PowerShell 7.
# It reads the request from standard input and answers with one JSON object per line.

$ErrorActionPreference = 'Stop'
# Answers are UTF-8. The request is ASCII, so it needs nothing.
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false

function Send-Answer([hashtable] $Answer) {
    [Console]::Out.WriteLine((ConvertTo-Json $Answer -Compress))
}

try {
    $request = [Console]::In.ReadToEnd() | ConvertFrom-Json
    $files = @($request.items)
    Send-Answer @{ notice = "Reading $($files.Count) file(s)..." }

    $sha = [Security.Cryptography.SHA256]::Create()
    $lines = foreach ($file in $files) {
        $stream = [IO.File]::OpenRead($file)
        try { $hash = [BitConverter]::ToString($sha.ComputeHash($stream)) } finally { $stream.Dispose() }
        '{0}  {1}' -f $hash.Replace('-', '').ToLowerInvariant(), [IO.Path]::GetFileName($file)
    }

    # Never over a file that is already there.
    $name = 'SHA256SUMS.txt'
    for ($n = 2; Test-Path -LiteralPath (Join-Path $request.folder $name); $n++) { $name = "SHA256SUMS ($n).txt" }
    [IO.File]::WriteAllLines((Join-Path $request.folder $name), [string[]] $lines)

    Send-Answer @{ notice = "Wrote $name"; select = @($name) }
} catch {
    Send-Answer @{ error = $_.Exception.Message }
    exit 1
}
