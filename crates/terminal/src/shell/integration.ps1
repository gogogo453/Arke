# Runs in the shell of Arke's terminal after the user's profile (`shell.rs`, which leaves the
# comments out). It tells Arke when a command starts, when the prompt is shown again and in which
# folder (`marks.rs` reads that), and takes the shell to a folder when Arke asks for it.
#
# Nothing here may get in the way of the prompt: what fails, fails without a word.

$global:__arke = @{
    Token = $env:ARKE_TERMINAL_TOKEN
    Go = $env:ARKE_TERMINAL_GO
    Kind = 'bare'
    Read = $function:PSConsoleHostReadLine
    Shown = $function:prompt
    Reading = $false
    Watching = $false
}
$global:__arke.Letters = "$env:ARKE_TERMINAL_LETTERS"
# The programs started from here don't get the token.
Remove-Item -Path Env:ARKE_TERMINAL_* -ErrorAction Ignore

# What the cursor's place being kept and put back is for: Windows 10's console holds a mark back until
# something else is drawn.
$global:__arke.Say = {
    param($what)
    try {
        $esc = [string][char]27
        [Console]::Write($esc + ']7717;' + $global:__arke.Token + ';' + $what + [char]7 + $esc + '7' + $esc + '8')
    } catch { }
}

# The prompt is shown, in this folder.
$global:__arke.Prompt = {
    try {
        $at = $global:ExecutionContext.SessionState.Path.CurrentLocation
        $dir = ''
        if ($at.Provider.Name -eq 'FileSystem') {
            $dir = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($at.ProviderPath))
        }
        & $global:__arke.Say ($global:__arke.Kind + ';' + $dir)
    } catch { }
}

if ($global:__arke.Read) {
    # With PSReadLine the host reads each command through this function: the prompt was just shown,
    # and a command starts once it returns. The prompt itself stays as the profile made it.
    $global:__arke.Kind = 'prompt'
    function global:PSConsoleHostReadLine {
        [Diagnostics.DebuggerHidden()]
        param()
        $ok = $?
        & $global:__arke.Prompt
        $global:__arke.Reading = $true
        try {
            # PSReadLine asks how the last command went: `$?` is as it was again.
            if (-not $ok) { Write-Error -Message 'failed' -ErrorAction Ignore }
            $line = & $global:__arke.Read
        } finally {
            $global:__arke.Reading = $false
        }
        if ("$line".Trim()) { & $global:__arke.Say 'run' }
        $line
    }

    # A key that changes the folder while a command is typed (fzf's, say). PowerShell 7 only.
    try {
        $command = $ExecutionContext.SessionState.InvokeCommand
        if ($command.PSObject.Properties['LocationChangedAction']) {
            $changed = [EventHandler[Management.Automation.LocationChangedEventArgs]] {
                if ($global:__arke.Reading) { & $global:__arke.Prompt }
            }
            $command.LocationChangedAction = [Delegate]::Combine($command.LocationChangedAction, $changed)
            $global:__arke.Watching = $true
        }
    } catch { }

    # Keys whose way here is not what PSReadLine expects get the functions of the ones meant, where
    # nothing else is bound to them.
    try {
        $bound = @{}
        foreach ($handler in Get-PSReadLineKeyHandler) { $bound[$handler.Key] = $handler.Function }
        $also = {
            param($chord, $function)
            if ($function -and -not $bound.ContainsKey($chord)) {
                try { Set-PSReadLineKeyHandler -Chord $chord -Function $function } catch { }
            }
        }
        # These come as keys nobody presses (`prompt_key` in `shell.rs`).
        & $also 'Ctrl+Alt+Shift+F9' $bound['Shift+Enter']
        & $also 'Ctrl+Alt+Shift+F10' $bound['Ctrl+Backspace']
        $space = $bound['Ctrl+Spacebar']
        if (-not $space) { $space = $bound['Ctrl+Space'] }
        & $also 'Ctrl+Alt+Shift+F11' $space
        # PSReadLine reads Ctrl with a letter by the keyboard layout in use: in a Russian one Ctrl+C
        # is the key of another letter, and types it. The layouts' letters come as pairs, the
        # layout's first. Keys bound to a script can't be copied.
        foreach ($pair in $global:__arke.Letters.Split(' ')) {
            if ($pair.Length -eq 2) {
                & $also ('Ctrl+' + $pair[0]) $bound['Ctrl+' + $pair[1]]
                & $also ('Alt+' + $pair[0]) $bound['Alt+' + $pair[1]]
            }
        }
    } catch { }

    # Arke's "Go to this folder" sends this key. It is pressed by nobody, and without the file Arke
    # has just written it does nothing. What is typed at the prompt stays.
    $global:__arke.Visit = {
        try {
            $file = $global:__arke.Go
            if (-not [IO.File]::Exists($file)) { return }
            $to = [IO.File]::ReadAllText($file)
            [IO.File]::Delete($file)
            # From the registry and the like a share's path alone would be looked for there.
            if ($global:ExecutionContext.SessionState.Path.CurrentLocation.Provider.Name -ne 'FileSystem') {
                $to = 'Microsoft.PowerShell.Core\FileSystem::' + $to
            }
            Microsoft.PowerShell.Management\Set-Location -LiteralPath $to -ErrorAction Stop
            [Microsoft.PowerShell.PSConsoleReadLine]::InvokePrompt()
            if (-not $global:__arke.Watching) { & $global:__arke.Prompt }
        } catch { }
    }
    try {
        Set-PSReadLineKeyHandler -Chord 'Ctrl+Alt+Shift+F12' -ScriptBlock $global:__arke.Visit -BriefDescription 'ArkeGoToFolder' -Description 'Goes to the folder open in Arke'
        if ((Get-PSReadLineOption).EditMode -eq 'Vi') {
            Set-PSReadLineKeyHandler -ViMode Command -Chord 'Ctrl+Alt+Shift+F12' -ScriptBlock $global:__arke.Visit
        }
    } catch { }
} else {
    # Without it only the prompt can say something. `$?` stays as the command left it.
    function global:prompt {
        [Diagnostics.DebuggerHidden()]
        param()
        $ok = $?
        & $global:__arke.Prompt
        if (-not $ok) { Write-Error -Message 'failed' -ErrorAction Ignore }
        & $global:__arke.Shown
    }
}
