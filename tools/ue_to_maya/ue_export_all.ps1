# UE を画面なしで動かし、プロジェクトの全マテリアルを JSON に書き出して、かかった時間を表示する。
# ふだんは ue_export_all.bat に .uproject をドラッグして使う。使い方は README.md を参照。
# -ApplyOnly（apply_settings.bat）は UE を動かさず、前回取った情報に設定を当てはめ直すだけ。
param(
    [Parameter(Mandatory)][string]$UProject,
    [string]$Engine,  # UE のフォルダ。省略すると .uproject の EngineAssociation から探す
    [switch]$ApplyOnly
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
# 2026 年末までの名前のものがあれば、今の名前に変える。変えられなければ、そのまま使う
function Use-Name([string]$Dir, [string]$Name, [string]$Old) {
    $new = Join-Path $Dir $Name
    $was = Join-Path $Dir $Old
    if ((Test-Path -LiteralPath $new) -or -not (Test-Path -LiteralPath $was)) { return $new }
    if ((Get-Item -LiteralPath $was) -is [IO.FileInfo] -and (Get-Item -LiteralPath $was).IsReadOnly) { return $was }
    try { Rename-Item -LiteralPath $was -NewName $Name; return $new } catch { return $was }
}

$out = Join-Path (Use-Name (Join-Path (Split-Path -Parent $UProject) 'Saved') 'Loom' 'Cliotheca') 'all_materials.json'
$log = [IO.Path]::Combine((Split-Path -Parent $out), 'export_all.log')
New-Item -ItemType Directory -Force (Split-Path -Parent $out) | Out-Null
$before = if (Test-Path -LiteralPath $out) { (Get-Item -LiteralPath $out).LastWriteTimeUtc } else { [datetime]::MinValue }

$settings = Use-Name (Split-Path -Parent $UProject) 'loom_materials.json' 'cliotheca_materials.json'
if (Test-Path -LiteralPath $settings) {
    try { Get-Content -LiteralPath $settings -Raw -Encoding UTF8 | ConvertFrom-Json | Out-Null }
    catch { throw "設定ファイルの書き方に間違いがあります: $settings`n$($_.Exception.Message)" }
} else {
    Write-Host "設定ファイルがないので、よくあるパラメータ名から自動で探します: $settings"
}

if ($ApplyOnly) {
    if (-not (Test-Path -LiteralPath ($out -replace '\.json$', '_raw.json'))) { throw "先に ue_export_all.bat で UE から書き出してください" }
    $python = [IO.Path]::Combine($Engine, 'Engine', 'Binaries', 'ThirdParty', 'Python3', 'Win64', 'python.exe')
    if (-not (Test-Path -LiteralPath $python)) { throw "UE の Python が見つかりません。-Engine で UE のフォルダを指定してください: $python" }
    $env:PYTHONIOENCODING = 'utf-8'
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    & $python (Join-Path $PSScriptRoot 'resolve_materials.py') $out $settings
    if ($LASTEXITCODE -ne 0) { throw "設定を当てはめられませんでした。上のメッセージを確認してください" }
} else {
    $exe = [IO.Path]::Combine($Engine, 'Engine', 'Binaries', 'Win64', 'UnrealEditor-Cmd.exe')
    if (-not (Test-Path -LiteralPath $exe)) { throw "UE が見つかりません。-Engine で UE のフォルダを指定してください: $exe" }

    Write-Host "UE を画面なしで動かしています。終わるまで待ってください..."
    $script = Join-Path $PSScriptRoot 'ue_export_materials.py'
    $env:LOOM_EXPORT_ALL = '1'
    $env:LOOM_TOOL_DIR = $PSScriptRoot
    $timer = [Diagnostics.Stopwatch]::StartNew()
    try {
        # UE は引数を文字列のまま解釈するので、引用符の位置を Epic のドキュメントの書き方に合わせる
        $ueArgs = '"{0}" -run=pythonscript -script="{1}" -unattended' -f $UProject, $script.Replace('\', '/')
        $process = Start-Process -FilePath $exe -ArgumentList $ueArgs -NoNewWindow -Wait -PassThru -RedirectStandardOutput $log
    } finally {
        Remove-Item Env:LOOM_EXPORT_ALL, Env:LOOM_TOOL_DIR
    }
    $total = $timer.Elapsed.TotalSeconds

    if (-not (Test-Path -LiteralPath $out) -or (Get-Item -LiteralPath $out).LastWriteTimeUtc -le $before) {
        throw "書き出せませんでした（終了コード $($process.ExitCode)）。ログを確認してください: $log"
    }
}
$data = Get-Content -LiteralPath $out -Raw -Encoding UTF8 | ConvertFrom-Json
$found = @($data.materials | Where-Object { $_.source_info.base_color.first }).Count
$png = @($data.materials | Where-Object { $_.texture_files.base_color }).Count
$solid = @($data.materials | Where-Object { $_.use_texture -eq $false }).Count
Write-Host ("マテリアル {0} 個（BaseColor：元ファイルあり {1} 個、PNG に書き出し {2} 個、単色 {3} 個）" -f @($data.materials).Count, $found, $png, $solid)
if (-not $ApplyOnly) { Write-Host ("全体 {0:N1} 秒（うちマテリアルとメッシュの書き出し {1:N1} 秒、残りは UE の起動と終了）" -f $total, $data.seconds) }
if ($null -ne $data.ue_meshes) { Write-Host ("メッシュ {0} 個（読み込み {1:N1} 秒）" -f @($data.ue_meshes.PSObject.Properties).Count, $data.mesh_seconds) }
foreach ($warning in $data.warnings) { Write-Host "注意：$warning" -ForegroundColor Yellow }
Write-Host "出力: $out"
Write-Host "親マテリアルとパラメータ名の一覧: $(Join-Path (Split-Path -Parent $out) 'parents.txt')"
