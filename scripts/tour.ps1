# 화면 시험: tour 기능으로 빌드하고, 실사용 폴더를 복사한 시험 폴더에서 대본을 실행한다.
# 컴퓨터 제어 없이 앱이 스스로 누르고 찍는다. 실제 마우스·키보드 입력은 버린다(tour.rs).
#   .\tour.ps1 -Script 대본.txt [-Out 결과폴더] [-KeepOut] [-Name 이름] [-Keep] [-Data 데이터폴더] [-SlowImages 밀리초]
# -Data: 설치 폴더의 data 대신 이 폴더의 data를 시험 폴더에 복사한다(README 스크린샷용 샘플: private\screenshots\sample\data). 이때 LoRA Manager 예시 그림은 가져오지 않는다.
# -KeepOut: 결과 폴더의 지난 캡처를 지우지 않는다(같은 이름의 shot은 덮어쓴다).
# -Name: 시험 폴더(tour-root-이름)와 기본 결과 폴더(tour-out-이름)를 따로 둔다. 동시에 찍을 때 서로 다른 이름을 준다.
# 대본 명령은 tour.rs 맨 위 설명을 본다. 마지막 줄에 close가 없으면 끝에 넣는다.
param(
    [Parameter(Mandatory)] [string] $Script,
    [string] $Out,
    [switch] $Keep,
    [switch] $KeepOut,
    [string] $Data = '',
    # 폴더 이름의 꼬리말만 받는다. 경로를 받으면 시험 폴더를 새로 만들 때 엉뚱한 곳을 지울 수 있다
    [ValidatePattern('^[A-Za-z0-9_-]*$')] [string] $Name = '',
    [int] $Timeout = 180,
    [int] $SlowImages = 0
)
$ErrorActionPreference = 'Stop'
# Windows PowerShell은 매개변수 기본값에서 $PSScriptRoot를 비워 둔다
$tail = if ($Name) { "-$Name" } else { '' }
if (-not $Out) { $Out = "$(Split-Path $PSScriptRoot -Parent)\target\tour-out$tail" }
$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"
$app = Split-Path $PSScriptRoot -Parent
$installed = "$env:LOCALAPPDATA\Programs\Prompt Atelier"
$sandbox = "$app\target\tour-root$tail"

$env:CARGO_TARGET_DIR = "$app\target\tourcheck"
# .cargo\config.toml은 현재 폴더를 기준으로 읽힌다
Push-Location $app
# cargo는 진행 글을 stderr로 쓴다. Windows PowerShell은 그것을 오류로 여기므로 이 줄만 멈추지 않게 한다
$ErrorActionPreference = 'Continue'
& $cargo build --offline --release -p atelier-gui --features tour 2>&1 |
    ForEach-Object { "$_" } | Where-Object { $_ -match '^(error|warning)' }
$built = $LASTEXITCODE
Pop-Location
$ErrorActionPreference = 'Stop'
if ($built -ne 0) { throw '빌드 실패' }
Remove-Item Env:CARGO_TARGET_DIR

# 시험 폴더는 매번 개발 폴더의 resources와 설치 폴더의 data로 새로 만든다(-Keep이면 지난 상태를 이어 쓴다)
if (-not $Keep -or -not (Test-Path $sandbox)) {
    if (Test-Path $sandbox) { Remove-Item $sandbox -Recurse -Force }
    $null = robocopy "$app\resources" "$sandbox\resources" /E /NFL /NDL /NJH /NJS /NP
    $source = if ($Data) { $Data } else { "$installed\data" }
    if (Test-Path $source) {
        $null = robocopy $source "$sandbox\data" /E /NFL /NDL /NJH /NJS /NP
    }
    # 시험 빌드는 LoRA Manager를 쓰지 않으므로, LM이 가진 예시 그림을 앱 자신의 예시 폴더로 옮겨 둔다
    $lm = "$env:LOCALAPPDATA\ComfyUI-LoRA-Manager\settings.json"
    if (-not $Data -and (Test-Path $lm)) {
        $examples = (Get-Content $lm -Raw -Encoding UTF8 | ConvertFrom-Json).example_images_path
        if ($examples -and (Test-Path $examples)) {
            $null = robocopy $examples "$sandbox\data\examples" /E /NFL /NDL /NJH /NJS /NP
        }
    }
}
# -SlowImages 밀리초: 그림 한 장 읽기를 그만큼 늦춰 읽는 동안의 화면을 찍는다
if ($SlowImages) { $env:PA_SLOW_IMAGES = "$SlowImages" } else { Remove-Item Env:PA_SLOW_IMAGES -ErrorAction SilentlyContinue }
# 폴더째 지우면 그 안을 보고 있는 셸 때문에 실패한다. 안만 비운다
New-Item -ItemType Directory $Out -Force | Out-Null
if ($KeepOut) {
    # 대본을 읽고 끝을 알리는 두 파일만 비운다
    Remove-Item "$Out\commands.txt", "$Out\done.txt" -ErrorAction SilentlyContinue
} else {
    Get-ChildItem $Out | Remove-Item -Recurse -Force
}

$lines = Get-Content $Script -Encoding UTF8
if (-not ($lines | Where-Object { $_.Trim() -eq 'close' })) { $lines += 'close' }

$exe = "$app\target\tourcheck\release\PromptAtelier.exe"
$process = Start-Process $exe -ArgumentList '--root', "`"$sandbox`"", '--tour', "`"$Out`"" -PassThru
# 대본은 창이 뜬 뒤 한꺼번에 넣는다(줄바꿈까지 쓴 줄만 읽힌다)
Start-Sleep -Milliseconds 1500
[IO.File]::WriteAllText("$Out\commands.txt", ($lines -join "`n") + "`n", [Text.UTF8Encoding]::new($false))
if (-not $process.WaitForExit($Timeout * 1000)) {
    Stop-Process -Id $process.Id -Force
    Write-Output "시간 초과: $Timeout 초"
}
$done = if (Test-Path "$Out\done.txt") { Get-Content "$Out\done.txt" } else { 0 }
Write-Output "처리한 줄: $done / $($lines.Count)"
Get-ChildItem $Out -Filter *.png | ForEach-Object { $_.FullName }
