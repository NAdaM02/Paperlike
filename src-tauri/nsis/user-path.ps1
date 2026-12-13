# Run by the installer and uninstaller (hooks.nsh): keeps the command line folder, <app>\cli, on
# the user's PATH. The app folder itself comes off, because older versions added it and there
# `paperlike` finds Paperlike.exe, the window (Windows names ignore case).
# Other entries keep their %VARIABLES%, and the value keeps its registry type.
param(
    [Parameter(Mandatory = $true)][string]$App,
    [switch]$Uninstall,
    [string]$Key = 'Environment'
)
$ErrorActionPreference = 'Stop'
$cli = Join-Path $App 'cli'
$reg = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Key, $true)
$old = [string]$reg.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$parts = @($old -split ';' | Where-Object { $_ -and $_.TrimEnd('\') -ne $App -and $_.TrimEnd('\') -ne $cli })
if (-not $Uninstall) { $parts += $cli }
$new = $parts -join ';'
if ($new -cne $old) {
    $kind = if ($reg.GetValueNames() -contains 'Path') { $reg.GetValueKind('Path') } else { 'ExpandString' }
    $reg.SetValue('Path', $new, $kind)
}
$reg.Close()
