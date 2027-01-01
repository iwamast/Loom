# Installs, updates over a Loom that runs and over one that waits beside the clock, and uninstalls. For GitHub Actions:
# it uses the real folders of the user who runs it. pwsh tools/release/test_installer.ps1
$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'Only for GitHub Actions: it would install and uninstall the Loom of this user.' }
$root = Resolve-Path "$PSScriptRoot/../.."
$setup = (Get-ChildItem "$root/target/installer/*-setup.exe").FullName
$app = "$env:LOCALAPPDATA\Programs\Loom"
$data = "$env:APPDATA\Loom"
$menu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Loom.lnk"

function Check($what, $ok) { if (-not $ok) { throw "Failed: $what" }; Write-Host "ok: $what" }
function Run($exe, $wanted = 0) {
    $p = Start-Process $exe '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$env:RUNNER_TEMP\setup.log" -PassThru
    if (-not $p.WaitForExit(120000)) { Get-Content "$env:RUNNER_TEMP\setup.log" -Tail 40; throw "$exe does not end" }
    if (($p.ExitCode -eq 0) -ne ($wanted -eq 0)) { Get-Content "$env:RUNNER_TEMP\setup.log" -Tail 40; throw "$exe ended with $($p.ExitCode)" }
}
function Start-Loom {
    $p = Start-Process "$app\loom.exe" -PassThru
    Start-Sleep 12
    $p.Refresh()
    Check 'Loom runs' (-not $p.HasExited)
    $p
}
# Something else than the program, to see that it is replaced.
function Mark { Add-Content "$app\LICENSE.txt" 'old' }
function Is-New { (Get-FileHash "$app\LICENSE.txt").Hash -eq (Get-FileHash "$root/LICENSE.txt").Hash }

Run $setup
Check 'all files are there' ((Get-ChildItem $app -Name | Where-Object { $_ -notlike 'unins*' }).Count -eq 7)
Check 'it is in the start menu' (Test-Path $menu)

New-Item -ItemType Directory -Force $data | Out-Null
'{"closing":"hide"}' | Set-Content "$data\settings.json"
'mine' | Set-Content "$data\kept.txt"

$p = Start-Loom
Check 'its window is there' ($p.MainWindowHandle -ne 0)
Mark
Run $setup
Check 'an update ends a Loom that runs' $p.HasExited
Check 'and replaces the files' (Is-New)

$p = Start-Loom
$null = $p.CloseMainWindow()
Start-Sleep 5
$p.Refresh()
Check 'closed, Loom waits without a window' (-not $p.HasExited -and $p.MainWindowHandle -eq 0)
Run "$app\unins000.exe" 1
Check 'it is not uninstalled while it waits' (-not $p.HasExited -and (Test-Path "$app\loom.exe"))
Mark
Run $setup
Check 'an update ends a Loom that waits' $p.HasExited
Check 'and replaces the files' (Is-New)

Run "$app\unins000.exe"
Start-Sleep 3
Check 'the programs are gone' (-not (Test-Path "$app\loom.exe") -and -not (Test-Path $menu))
Check 'the data of the user is still there' ((Get-Content "$data\kept.txt") -eq 'mine' -and (Test-Path "$data\settings.json"))
