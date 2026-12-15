# The desktop shortcut through a real installation, update and removal
# (DSK-03o). For a disposable Windows CI machine only: it installs Better Code
# for the current user and moves their desktop to a folder like OneDrive's.
param([Parameter(Mandatory)][string]$Tool)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'This test changes the user profile. Run it in CI only.' }

$root = Join-Path $env:LOCALAPPDATA 'better-code'
$updater = Join-Path $root 'Update.exe'
$exe = Join-Path $root 'current\better-code.exe'
$programs = [Environment]::GetFolderPath('Programs')
$original = Join-Path $programs 'Better Code.lnk'
$trial = Join-Path $env:RUNNER_TEMP 'desktop trial'
# A space and Polish letters, as in a translated OneDrive.
$desktop = Join-Path $trial ('OneDrive\Pulpit ' + [char]0x0142 + [char]0x00f3)
$link = Join-Path $desktop 'Better Code.lnk'
$folders = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders'
$before = (Get-Item $folders).GetValue('Desktop', $null, 'DoNotExpandEnvironmentNames')

function Check($condition, $message) {
    if (-not $condition) { throw "FAILED: $message" }
    Write-Host "ok: $message"
}
function Run($program, $arguments) {
    $process = Start-Process $program -ArgumentList $arguments -PassThru
    if (-not $process.WaitForExit(180000)) { $process.Kill(); throw "$program did not finish" }
    if ($process.ExitCode -ne 0) { throw "$program ended with $($process.ExitCode)" }
}
function Shortcut($action) {
    $state = & $Tool $action
    if ($LASTEXITCODE -ne 0) { throw "desktop_shortcut $action failed" }
    $state
}
function Check-Link($when) {
    Check (Test-Path -LiteralPath $link) "the shortcut is on the desktop $when"
    # A copy under a plain name: WScript.Shell reads paths in the ANSI code page.
    $copy = Join-Path $env:RUNNER_TEMP 'copy.lnk'
    Copy-Item -LiteralPath $link $copy -Force
    $shown = (New-Object -ComObject WScript.Shell).CreateShortcut($copy)
    Check ($shown.TargetPath -eq $exe) "it starts $($shown.TargetPath)"
    Check (Test-Path -LiteralPath $shown.TargetPath) 'its target exists'
    Check ($shown.IconLocation -like "$exe,*") "its icon is $($shown.IconLocation)"
    Check ((Shortcut state) -eq 'true') 'the application sees it'
}
# Starts the installed application on its own data until it has read settings.
function Saved-Question($name, $first) {
    $data = Join-Path $trial $name
    $env:BETTER_CODE_DATA_DIR = $data
    if ($first) { $env:VELOPACK_FIRSTRUN = 'true' }
    try {
        Start-Process $exe
        $log = Join-Path $data 'config\settings.json'
        for ($i = 0; $i -lt 30 -and -not (Test-Path -LiteralPath $log); $i++) { Start-Sleep 1 }
        Check (Test-Path -LiteralPath $data) 'the application started'
        if (Test-Path -LiteralPath $log) { Get-Content -Raw -LiteralPath $log } else { '' }
    } finally {
        Remove-Item Env:BETTER_CODE_DATA_DIR, Env:VELOPACK_FIRSTRUN -ErrorAction SilentlyContinue
        Get-Process better-code, better-code-ui -ErrorAction SilentlyContinue | Stop-Process -Force
        Start-Sleep 1
    }
}

New-Item -ItemType Directory -Force $desktop | Out-Null
try {
    Set-ItemProperty $folders Desktop $desktop -Type ExpandString
    $setup = @(Get-ChildItem dist\*-Setup.exe)
    $package = @(Get-ChildItem dist\*-full.nupkg)
    Check ($setup.Count -eq 1 -and $package.Count -eq 1) 'one installer and one package'

    Run $setup[0].FullName '--silent'
    Check (Test-Path -LiteralPath $original) 'the installer made the Start menu shortcut'
    Check (-not (Test-Path -LiteralPath $link)) 'and nothing on the desktop'
    Check ((Shortcut state) -eq 'false') 'the application sees no shortcut'

    Check ((Saved-Question 'updated' $false) -notmatch 'desktop_shortcut') 'an ordinary start does not ask'
    Check ((Saved-Question 'installed' $true) -match '"desktop_shortcut":\s*"ask"') 'the first start after the installer asks'
    Check (-not (Test-Path -LiteralPath $link)) 'the question alone adds nothing'

    Check ((Shortcut add) -eq 'true') 'adding works on a redirected desktop'
    Check-Link 'after adding'
    Check ((Shortcut remove) -eq 'false') 'removing works'
    Check (-not (Test-Path -LiteralPath $link)) 'it is gone'
    Check (Test-Path -LiteralPath $original) 'the Start menu shortcut stays'
    Shortcut add | Out-Null

    # The same package over an older version, as the application applies it.
    $manifest = Join-Path $root 'current\sq.version'
    $text = [IO.File]::ReadAllText($manifest) -replace '<version>.*?</version>', '<version>0.0.1</version>'
    [IO.File]::WriteAllText($manifest, $text)
    Run $updater "apply --silent --norestart --package `"$($package[0].FullName)`""
    Check ([IO.File]::ReadAllText($manifest) -notmatch '<version>0\.0\.1</version>') 'the update was installed'
    Check-Link 'after an update'

    Run $updater '--uninstall --silent'
    Check (-not (Test-Path -LiteralPath $link)) 'uninstalling removes the desktop shortcut'
    Check (-not (Test-Path -LiteralPath $original)) 'and the Start menu shortcut'
} finally {
    if ($null -ne $before) { Set-ItemProperty $folders Desktop $before -Type ExpandString }
}
