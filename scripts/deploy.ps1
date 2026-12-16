# 릴리스 빌드를 설치 폴더에 배포한다.
#   .\scripts\deploy.ps1 [-NoBuild]
# 켜져 있는 실행 파일은 덮어쓰지 않고 이름 뒤에 -new를 붙여 둔다. 설치 폴더의 data\는 손대지 않는다.
# Claude 데스크톱 앱의 셸에서 돌리면 %LOCALAPPDATA% 사본에 쓰이므로 일반 터미널에서 실행한다.
param(
    [string] $Target = "$env:LOCALAPPDATA\Programs\Prompt Atelier",
    [switch] $NoBuild
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"

# .cargo\config.toml은 현재 폴더를 기준으로 읽히므로 프로젝트 폴더에서 부른다
Push-Location $root
try {
    if (-not $NoBuild) {
        & $cargo build --release --offline
        if ($LASTEXITCODE -ne 0) { throw '빌드 실패' }
    }
    $meta = & $cargo metadata --offline --no-deps --format-version 1 | ConvertFrom-Json
} finally { Pop-Location }

New-Item -ItemType Directory -Force $Target | Out-Null
$running = @(Get-Process | Where-Object { $_.Path } | ForEach-Object { $_.Path })

# 빌드 이름(빈칸을 쓸 수 없다) → 설치 이름
$programs = [ordered]@{ 'PromptAtelier' = 'Prompt Atelier'; 'PromptAtelier-cli' = 'Prompt Atelier-cli' }
foreach ($built in $programs.Keys) {
    $source = Join-Path $meta.target_directory "release\$built.exe"
    $name = $programs[$built]
    $normal = Join-Path $Target "$name.exe"
    $new = Join-Path $Target "$name-new.exe"
    if ($running -contains $normal) {
        $out = $new
    } else {
        $out = $normal
        if ((Test-Path $new) -and $running -notcontains $new) { Remove-Item -LiteralPath $new }
    }
    Copy-Item -LiteralPath $source -Destination $out -Force
    if ((Get-FileHash -LiteralPath $source).Hash -ne (Get-FileHash -LiteralPath $out).Hash) { throw "해시 불일치: $out" }
    "복사함: $out"
}

# 읽기 전용 자료는 원본과 똑같이 맞춘다(없어진 파일은 지운다). 설치 폴더 맨 위에는 /MIR을 쓰지 않는다
$null = robocopy "$root\resources" "$Target\resources" /MIR /XD "$Target\resources\doc" /NFL /NDL /NJH /NJS /NP
if ($LASTEXITCODE -ge 8) { throw 'resources 복사 실패' }

$doc = "$Target\resources\doc"
New-Item -ItemType Directory -Force $doc | Out-Null
Copy-Item "$root\LICENSE", "$root\THIRD-PARTY-NOTICES.txt" $doc -Force
# 설치본에서는 한국어 설명 파일 이름이 README.ko.md라 언어 링크를 맞춘다
foreach ($pair in @(@('README.md', 'README.ko.md'), @('README.en.md', 'README.en.md'))) {
    $text = Get-Content -LiteralPath "$root\$($pair[0])" -Raw -Encoding UTF8
    [IO.File]::WriteAllText("$doc\$($pair[1])", $text.Replace('(README.md)', '(README.ko.md)'), [Text.UTF8Encoding]::new($false))
}
"resources, resources\doc 맞춤: $Target"

exit 0
