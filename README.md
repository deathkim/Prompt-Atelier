# Prompt Atelier

**한국어** | [English](README.en.md)

하나의 화면에서 모든 프롬프트를 확인하면서 그림을 글로 그리는 Windows 앱입니다.
작품마다 프롬프트와 생성 설정, 결과 그림을 함께 보관합니다. 그림 생성은 내 PC의 [ComfyUI](https://github.com/comfyanonymous/ComfyUI)가, 이미지 분석과 번역은 [Ollama](https://ollama.com) 같은 로컬 도구나 직접 고른 외부 서비스가 맡습니다.

![편집 화면](images/editor-ko.png)

- [내려받기와 설치](#내려받기와-설치)
- [필요한 것](#필요한-것)
- [처음 실행](#처음-실행)
- [생성 모델 준비](#생성-모델-준비)
- [작품과 테이크](#작품과-테이크)
- [화면 둘러보기](#화면-둘러보기)
- [이미지 분석과 번역](#이미지-분석과-번역)
- [단축키](#단축키)
- [데이터, 백업, 제거](#데이터-백업-제거)
- [밖으로 나가는 정보](#밖으로-나가는-정보)
- [문제 해결](#문제-해결)
- [명령줄 도구](#명령줄-도구)
- [직접 빌드](#직접-빌드)

## 내려받기와 설치

[Releases](../../releases/latest)에서 둘 중 하나를 내려받습니다.

- **설치 파일** `Prompt-Atelier-<버전>-setup-x64.exe`: 실행하면 `%LOCALAPPDATA%\Programs\Prompt Atelier`에 설치합니다. 관리자 권한은 필요 없습니다. 설치 화면은 한국어, English, 日本語입니다.
- **압축 파일** `Prompt-Atelier-<버전>-windows-x64.zip`: 쓰기가 가능한 폴더에 압축을 풀고 `Prompt Atelier.exe`를 실행합니다.

작품과 설정이 실행 파일 옆의 `data\`에 저장되므로 `C:\Program Files` 아래는 피하세요. 실행 파일은 `resources\` 폴더와 같은 위치에 있어야 합니다. C 런타임은 실행 파일에 들어 있습니다.

실행 파일에는 코드 서명이 없습니다. 「Windows의 PC 보호」 창이 뜨면 「추가 정보」를 누른 뒤 「실행」을 누르세요.

## 필요한 것

| 항목 | 필수 | 설명 |
|---|---|---|
| Windows (x64) | 예 | OpenGL을 지원하는 그래픽 드라이버 |
| ComfyUI | 그림 생성에 필요 | 최신 버전을 따로 설치합니다. 커스텀 노드는 필요 없습니다 |
| 생성 모델 | 그림 생성에 필요 | [생성 모델 준비](#생성-모델-준비) 참고 |
| Ollama | 아니요 | 내 PC에서 이미지 분석·번역을 할 때 |

ComfyUI는 직접 설치한 폴더를 지정해 씁니다. ComfyUI Desktop은 앱에서 켜고 끌 수 없고, Desktop을 켠 뒤 서버 주소를 맞추면 「외부에서 실행 중」으로 쓸 수 있습니다.

## 처음 실행

1. 「ComfyUI 위치 설정」 창이 열립니다. 실행 중인 ComfyUI는 자동으로 찾고, 찾지 못하면 `main.py`와 `comfy` 폴더가 있는 폴더를 고릅니다.
2. 「저장하고 시작」을 누릅니다. 모델 폴더와 출력 폴더는 ComfyUI 위치에 맞춰 채워집니다.
3. 「모델」 탭의 「다운로드」에서 쓸 베이스 모델의 파일을 받습니다.
4. 「갤러리」에서 「새 작품 만들기」를 누릅니다.
5. 「편집」 탭에서 베이스 모델을 고르고 프롬프트를 적은 뒤 「생성」을 누릅니다.

화면 언어는 한국어, English, 日本語, 简体中文, 繁體中文 중에서 설정의 「화면」에서 바꿉니다.

## 생성 모델 준비

모델은 앱에 들어 있지 않습니다. 「모델」 탭의 「다운로드」를 누르면 크기와 해시를 확인해 알맞은 폴더에 받습니다. 받기 전에 확인을 거치며, 각 모델의 라이선스를 따라야 합니다.

직접 받아 둘 때의 위치는 ComfyUI `models` 폴더 기준입니다.

### Krea 2

| 파일 | 폴더 | 크기 | 라이선스 |
|---|---|---|---|
| `krea2_turbo_fp8_scaled.safetensors` | `diffusion_models\Krea 2` | 13.1 GB | Krea 2 Community License |
| `qwen3vl_4b_fp8_scaled.safetensors` | `text_encoders\Krea 2` | 5.2 GB | Krea 2 Community License |
| `qwen_image_vae.safetensors` | `vae` | 0.25 GB | Apache-2.0 |

`int8`(13.5 GB)과 `nvfp4`(7.7 GB) 판을 대신 고를 수 있습니다.

### Anima

> **Anima 모델은 비상업 라이선스(CircleStone Labs Non-Commercial License)입니다.**

| 파일 | 폴더 | 크기 |
|---|---|---|
| `anima-base-v1.0.safetensors` | `diffusion_models\Anima` | 4.2 GB |
| `qwen_3_06b_base.safetensors` | `text_encoders\Anima` | 1.2 GB |
| `qwen_image_vae.safetensors` (Krea 2와 공용) | `vae` | 0.25 GB |

`aesthetic`과 `turbo` 판도 받을 수 있습니다.

### SDXL

| 파일 | 폴더 | 크기 | 라이선스 |
|---|---|---|---|
| `sd_xl_base_1.0.safetensors` | `checkpoints\SDXL` | 6.9 GB | CreativeML Open RAIL++-M |

다른 SDXL 체크포인트도 같은 폴더에 넣어 쓸 수 있습니다.

### 업스케일과 미리보기 (선택)

| 쓰는 곳 | 파일 | 폴더 | 크기 |
|---|---|---|---|
| 업스케일 「빠른 확대」 | `RealESRGAN_x4plus.safetensors` | `upscale_models` | 67 MB |
| 업스케일 「디테일 복원」 | `seedvr2_3b_int8_convrot.safetensors` | `diffusion_models\SeedVR2` | 3.5 GB |
| 업스케일 「디테일 복원」 | `seedvr2_ema_vae_fp16.safetensors` | `vae\SeedVR2` | 0.5 GB |
| 생성 미리보기 (Krea 2·Anima) | `lighttaew2_1.safetensors` | `vae_approx` | 45 MB |
| 생성 미리보기 (SDXL) | `taesdxl_decoder.safetensors` | `vae_approx` | 5 MB |

## 작품과 테이크

- **작품**은 그림 하나를 만들어 가는 단위입니다. 이름, 태그, 메모, 프롬프트, 결과 그림이 함께 담깁니다.
- **테이크**는 작품 안의 한 번의 시도입니다. 결과가 있는 테이크의 프롬프트나 설정을 고쳐 저장하거나 생성하면 새 테이크가 생기고, 앞의 것은 그대로 남습니다.
- 프롬프트와 생성 설정은 「저장」을 눌러야 저장됩니다. 이름, 메모, 태그, 별점, 앱 설정은 바로 저장됩니다.

## 화면 둘러보기

### 편집

테이크 목록, 큰 그림, 프롬프트, 생성 설정이 한 화면에 있습니다.

- 프롬프트를 주제·행동, 배경·분위기, 구도·카메라, 조명·색감, 스타일·매체 블록으로 나눠 쓰거나 「전체 편집」으로 한 번에 씁니다.
- 스타일 프리셋, LoRA와 트리거, 레시피를 골라 넣습니다.
- 결과 그림의 메뉴에서 업스케일, 「생성 설정 가져오기」, 「프롬프트 추출」, 「레시피로 저장」을 합니다.
- ComfyUI에서 만든 그림을 놓으면 그 안의 생성 정보를 읽어 옵니다.

### 갤러리

![갤러리](images/gallery-ko.png)

작품을 검색, 태그, 즐겨찾기로 찾고 최근 수정·만든 날짜·이름·별점으로 정렬합니다. 그림을 끌어 놓거나 붙여 넣으면 그 그림으로 새 작품이 열립니다.

### 모델

![모델](images/models-ko.png)

- 체크포인트와 LoRA를 카드로 보고 옮기기, 이름 바꾸기, 삭제, 태그를 관리합니다.
- CivitAI나 Hugging Face 주소를 붙여 넣으면 받습니다. 실행 코드를 담을 수 없는 `.safetensors`만 받고 해시를 확인합니다.
- CivitAI의 모델 정보, 예시 그림, 새 버전 여부를 확인합니다.
- 레시피(LoRA 조합과 선택한 설정)를 모아 둡니다.

### 비교

![비교](images/compare-ko.png)

「편집」 탭에서 결과 그림의 메뉴 「이미지 비교」를 열어 A, B 칸에 그림을 하나씩 넣으면 「비교」 탭이 생깁니다. 두 그림을 나란히 놓고 바뀐 설정과 프롬프트의 차이를 봅니다.

### 설정

![설정](images/options-ko.png)

화면, 배경, 생성, 모델, ComfyUI, 분석, 번역, 알림, 종료를 설정합니다. 생성이 끝나면 소리와 윈도우 알림으로 알려 줍니다.

[ComfyUI-Lora-Manager](https://github.com/willmiao/ComfyUI-Lora-Manager)를 쓰고 있으면 사용 횟수, 예시 그림, 레시피를 함께 씁니다.

## 이미지 분석과 번역

### 이미지 분석

그림을 읽어 프롬프트를 만듭니다. 설정의 「분석」에서 엔진을 고릅니다.

| 엔진 | 실행 위치 | 준비 | 비용 |
|---|---|---|---|
| Ollama (기본) | 내 PC | Ollama 설치, 「모델」 탭에서 `qwen3-vl:4b-instruct-q8_0`(5.1 GB) 받기 | 없음 |
| WD14 태그 | 내 PC (CPU) | 「모델」 탭에서 태그 모델(0.4~1.3 GB) 받기 | 없음 |
| Azure OpenAI | 외부 | 엔드포인트, 배포, API 키 | 사용량 과금 |
| ChatGPT | 외부 | codex CLI 설치와 로그인 | 구독 사용량 |
| Claude | 외부 | claude CLI 설치와 로그인 | 구독 사용량 |
| Gemini | 외부 | agy CLI 설치와 로그인 | 구독 사용량 |

「태그 분석 결과 참고」를 켜면 WD14 태그 모델이 읽은 태그를 분석에 함께 씁니다.

### 번역

설정의 「번역」에서 「영어로 번역」을 켜면, 한글·가나·한자가 있는 프롬프트를 생성 직전에 영어로 옮겨 보냅니다. 작품에 적은 글은 그대로입니다. 「번역 엔진 순서」에 켠 엔진을 차례로 시도합니다. Ollama로 번역하려면 번역에 쓸 모델을 미리 받아 두고 설정에서 고르세요.

```powershell
ollama pull gemma4:e4b-it-qat
```

## 단축키

| 키 | 동작 |
|---|---|
| Ctrl+← / Ctrl+→ | 위쪽 탭 이동 |
| Ctrl+N | 새 작품 (모든 화면) |
| Ctrl+, | 설정 (모든 화면) |
| Ctrl+S | 저장 (편집) |
| Ctrl+Enter | 생성 (편집) |
| 방향키 또는 W A S D | 항목 이동. 편집에서는 위아래가 테이크, 좌우가 결과 그림 |
| Home / End, Page Up / Page Down | 처음·끝, 한 화면씩 |
| Enter | 열기 |
| Delete | 삭제 (확인 창을 거칩니다) |
| Esc | 닫기 |
| Ctrl+휠 | 갤러리 보기 크기 |
| Ctrl+V | 갤러리에 그림 붙여 넣기 |
| LoRA 강도의 ‹ › | 0.1씩, Shift는 0.5, Ctrl은 0.05 |

## 데이터, 백업, 제거

| 내용 | 위치 |
|---|---|
| 작품, 설정, 스타일, 레시피 | 앱 폴더의 `data\` |
| 결과 그림 | ComfyUI 출력 폴더의 `Atelier\<작품>\` |

- **백업·이사:** 앱을 끈 뒤 `data\` 폴더와 결과 그림 폴더를 함께 복사합니다.
- **새 버전:** 앱을 켤 때 뜨는 창에서 「업데이트」를 누릅니다. 직접 하려면 앱을 끄고 새 설치 파일을 실행하거나, 새 zip의 파일을 같은 폴더에 덮어씁니다. 둘 다 `data\`를 담고 있지 않아 그대로 남습니다.
- **삭제:** 작품과 그림을 지우면 파일은 휴지통으로 갑니다.
- **제거:** 설치 파일로 설치했으면 Windows 설정의 앱 목록에서 제거합니다. 이때 `data\`를 지울지 묻습니다. zip은 앱 폴더를 지웁니다. 저장한 키가 있으면 Windows 자격 증명 관리자에서 `PromptAtelier/`로 시작하는 항목을 지웁니다. 알림을 쓴 적이 있으면 레지스트리 `HKCU\Software\Classes\AppUserModelId\PromptAtelier`가 남습니다. 결과 그림과 받은 모델은 따로 지워야 합니다.

## 밖으로 나가는 정보

| 언제 | 보내는 곳 | 내용 |
|---|---|---|
| 외부 엔진으로 분석 | Azure OpenAI·OpenAI·Anthropic·Google | 분석할 그림과 지시문 |
| 외부 엔진으로 번역 | 위와 같음 | 번역할 프롬프트 |
| 모델 받기 | Hugging Face, CivitAI | 요청 주소와, 저장해 둔 경우 그 사이트의 토큰·키 |
| 모델 정보 받기 | CivitAI | 파일 해시와 모델 번호 |
| CivitAI에 없는 모델 | CivArchive | 파일 해시만 |
| 새 버전 확인 (누를 때만) | CivitAI | 모델 번호 |
| 앱을 켤 때와 설정의 「업데이트 확인」 | GitHub | 새 버전 정보 요청. 「업데이트」를 누르면 설치 파일을 받습니다 |

외부 분석 엔진을 고른 상태에서 분석을 누르면 확인 창 없이 전송합니다. API 키와 토큰은 Windows 자격 증명 관리자에 저장합니다. ChatGPT·Claude·Gemini는 직접 로그인한 CLI를 그대로 쓰며, 앱은 로그인 정보를 읽거나 저장하지 않습니다.

## 문제 해결

| 증상 | 확인할 것 |
|---|---|
| 생성할 수 없음 | ComfyUI가 켜져 있는지, 서버 주소가 맞는지 확인합니다. 상단의 「ComfyUI」를 눌러 상태를 봅니다 |
| 모델이 목록에 없음 | 파일이 위 표의 폴더에 있는지, 설정의 모델 폴더가 맞는지, 숨긴 모델이 아닌지 확인합니다 |
| 분석 버튼이 흐림 | 고른 엔진의 준비(설치, 로그인, 모델 받기, 키)가 끝나지 않은 상태입니다 |
| 「생성」이 흐림 (고정·증가 시드) | 같은 글과 설정, 시드로 이미 만든 그림이 있습니다. 시드나 내용을 바꾸세요 |
| 번역 실패 알림 | 알림에 적힌 까닭(로그인, 연결, 사용 한도 등)을 확인합니다 |

해결되지 않으면 [Issues](../../issues)에 `data\logs\app.log`와 함께 알려 주세요. 기록에는 프롬프트, 메모, 작품 이름, 키를 적지 않으며 사용자 폴더 경로는 `~`로 바꿉니다. 올리기 전에 한 번 열어 보세요.

## 명령줄 도구

`Prompt Atelier-cli.exe`로 작품 만들기, 고치기, 생성, 분석, 삭제를 할 수 있습니다. 도움말은 화면 언어로 나옵니다.

```powershell
& ".\Prompt Atelier-cli.exe" help
```

## 직접 빌드

Rust(MSVC 도구 모음)가 필요합니다.

```powershell
cargo build --release
.\scripts\deploy.ps1
```

`deploy.ps1`(PowerShell 7)은 실행 파일과 `resources\`를 `%LOCALAPPDATA%\Programs\Prompt Atelier`에 설치합니다. 배포용 zip과 설치 파일은 [Inno Setup 6](https://jrsoftware.org/isinfo.php)을 설치한 뒤 `.\scripts\package.ps1`로 `dist\`에 만듭니다.

| 위치 | 내용 |
|---|---|
| `crates\` | 소스. `atelier-core`(핵심), `atelier-gui`(화면), `atelier-cli`(명령줄) |
| `vendor\` | 고쳐 쓰는 egui |
| `assets\` `formats\` `scripts\` | 아이콘, 파일 형식 정의, 배포·화면 시험 스크립트 |
| `resources\` | 화면 문구, 생성 프리셋, 모델 목록, 분석 지시문, 기본 스타일 |

## 상표

ComfyUI, Ollama, CivitAI, Hugging Face, Krea, Stability AI, Microsoft Azure, OpenAI, ChatGPT, Anthropic, Claude, Google, Gemini는 각 소유자의 상표입니다. 이 프로젝트는 이들과 제휴하거나 보증을 받지 않았습니다.

## 라이선스

Prompt Atelier는 [GNU General Public License v3.0](LICENSE)(GPL-3.0-only)으로 배포합니다. 고쳐서 배포할 때는 소스도 같은 조건으로 공개해야 합니다.

함께 쓰는 남의 코드와 글꼴의 고지는 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)에 있습니다. `vendor\`의 egui와 egui-wgpu는 MIT OR Apache-2.0이며, 고친 파일 목록은 각 폴더의 `MODIFIED.md`에 있습니다.
