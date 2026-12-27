# UE を画面なしで動かし、プロジェクトの全マテリアルを JSON に書き出して、かかった時間を表示する。
# ふだんは ue_export_all.bat に .uproject をドラッグして使う。使い方は README.md を参照。
param(
    [Parameter(Mandatory)][string]$UProject,
    [string]$Engine  # UE のフォルダ。省略すると .uproject の EngineAssociation から探す
)
$ErrorActionPreference = 'Stop'

function Find-Engine([string]$Version) {
    $key = "HKLM:\SOFTWARE\EpicGames\Unreal Engine\$Version"
    $dir = (Get-ItemProperty -Path $key -ErrorAction SilentlyContinue).InstalledDirectory
    if ($dir) { return $dir }
    return "C:\Program Files\Epic Games\UE_$Version"
}

$UProject = (Resolve-Path -LiteralPath $UProject).Path
if ([IO.Path]::GetExtension($UProject) -ne '.uproject') { throw ".uproject を指定してください: $UProject" }
if (-not $Engine) {
    $Engine = Find-Engine (Get-Content -LiteralPath $UProject -Raw -Encoding UTF8 | ConvertFrom-Json).EngineAssociation
}
$exe = [IO.Path]::Combine($Engine, 'Engine', 'Binaries', 'Win64', 'UnrealEditor-Cmd.exe')
if (-not (Test-Path -LiteralPath $exe)) { throw "UE が見つかりません。-Engine で UE のフォルダを指定してください: $exe" }

$out = [IO.Path]::Combine((Split-Path -Parent $UProject), 'Saved', 'Cliotheca', 'all_materials.json')
$log = [IO.Path]::Combine((Split-Path -Parent $out), 'export_all.log')
New-Item -ItemType Directory -Force (Split-Path -Parent $out) | Out-Null
$before = if (Test-Path -LiteralPath $out) { (Get-Item -LiteralPath $out).LastWriteTimeUtc } else { [datetime]::MinValue }

Write-Host "UE を画面なしで動かしています。終わるまで待ってください..."
$script = Join-Path $PSScriptRoot 'ue_export_materials.py'
$env:CLIOTHECA_EXPORT_ALL = '1'
$timer = [Diagnostics.Stopwatch]::StartNew()
try {
    # UE は引数を文字列のまま解釈するので、引用符の位置を Epic のドキュメントの書き方に合わせる
    $ueArgs = '"{0}" -run=pythonscript -script="{1}" -unattended' -f $UProject, $script.Replace('\', '/')
    $process = Start-Process -FilePath $exe -ArgumentList $ueArgs -NoNewWindow -Wait -PassThru -RedirectStandardOutput $log
} finally {
    Remove-Item Env:CLIOTHECA_EXPORT_ALL
}
$total = $timer.Elapsed.TotalSeconds

if (-not (Test-Path -LiteralPath $out) -or (Get-Item -LiteralPath $out).LastWriteTimeUtc -le $before) {
    throw "書き出せませんでした（終了コード $($process.ExitCode)）。ログを確認してください: $log"
}
$data = Get-Content -LiteralPath $out -Raw -Encoding UTF8 | ConvertFrom-Json
$found = @($data.materials | Where-Object { $_.source_info.base_color.first }).Count
$png = @($data.materials | Where-Object { $_.texture_files.base_color }).Count
$solid = @($data.materials | Where-Object { $_.use_texture -eq $false }).Count
Write-Host ("マテリアル {0} 個（BaseColor：元ファイルあり {1} 個、PNG に書き出し {2} 個、単色 {3} 個）" -f @($data.materials).Count, $found, $png, $solid)
Write-Host ("全体 {0:N1} 秒（うち書き出し {1:N1} 秒、残りは UE の起動と終了）" -f $total, $data.seconds)
Write-Host "出力: $out"
