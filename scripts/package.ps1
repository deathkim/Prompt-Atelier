# 배포 파일 두 가지를 dist\에 만든다: 압축 파일과 설치 파일(Inno Setup 6 필요).
#   .\scripts\package.ps1 [-NoBuild]
param([switch] $NoBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"

$iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6이 없습니다: winget install JRSoftware.InnoSetup' }

Push-Location $root
try {
    if (-not $NoBuild) {
        & $cargo build --release --offline
        if ($LASTEXITCODE -ne 0) { throw '빌드 실패' }
    }
    $meta = & $cargo metadata --offline --no-deps --format-version 1 | ConvertFrom-Json
} finally { Pop-Location }
$version = ($meta.packages | Where-Object name -eq 'atelier-gui').version

$dist = Join-Path $root 'dist'
$stage = Join-Path $dist 'stage'
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
# 담는 파일은 배포 스크립트와 똑같게 한다
& "$PSScriptRoot\deploy.ps1" -NoBuild -Target $stage
Copy-Item "$root\CHANGELOG.md" "$stage\resources\doc\CHANGELOG.ko.md"
Copy-Item "$root\CHANGELOG.en.md" "$stage\resources\doc\CHANGELOG.en.md"

$zip = Join-Path $dist "Prompt-Atelier-$version-windows-x64.zip"
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip }
# Windows PowerShell 5.1의 Compress-Archive는 경로를 \로 적으므로 항목 이름을 직접 만든다
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$base = (Resolve-Path -LiteralPath $stage).Path.Length + 1
$archive = [IO.Compression.ZipFile]::Open($zip, 'Create')
try {
    foreach ($file in Get-ChildItem -LiteralPath $stage -Recurse -File) {
        $entry = $file.FullName.Substring($base).Replace('\', '/')
        $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file.FullName, $entry, 'Optimal')
    }
} finally { $archive.Dispose() }

& $iscc /Qp "/DAppVersion=$version" "/DStage=$stage" "/DDist=$dist" "$PSScriptRoot\installer.iss"
if ($LASTEXITCODE -ne 0) { throw '설치 파일 만들기 실패' }

Get-ChildItem $dist -File | Where-Object Name -like "Prompt-Atelier-$version-*" | ForEach-Object {
    '{0}  {1:N1} MB  SHA256 {2}' -f $_.Name, ($_.Length / 1MB), (Get-FileHash -LiteralPath $_.FullName).Hash
}
exit 0
