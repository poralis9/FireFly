# Firefly

A Windows word processor for HWP/HWPX documents, written in Rust.

Firefly는 Rust로 만든 Windows용 워드 프로세서입니다. **HWP(5.0)** 와 **HWPX** 파일을 열고, 고치고, 저장합니다.

## 주요 기능

- HWP·HWPX 열기·편집·저장, 두 형식 사이 변환. 고치지 않은 부분은 원본 그대로 보존
- 글자·문단 모양, 스타일, 개요 번호·문단 번호·글머리표, 탭
- 표, 그림, 도형·글상자, 수식, 캡션
- 머리말·꼬리말, 쪽 번호, 각주·미주, 다단, 하이퍼링크·필드·책갈피
- 찾기·바꾸기, 인쇄, PDF로 내보내기
- 한국어 IME 입력, 자동 저장과 복구

## 1. 실행 파일 받기

[firefly-0.1.0-windows-x86_64.zip](https://github.com/poralis9/FireFly/releases/download/v0.1.0/firefly-0.1.0-windows-x86_64.zip)

## 2. 직접 빌드하기

### Rust 설치

```powershell
Invoke-WebRequest https://win.rustup.rs/x86_64 -OutFile rustup-init.exe
.\rustup-init.exe -y --default-host x86_64-pc-windows-gnu --default-toolchain stable
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
```

### Firefly 빌드

```powershell
git clone https://github.com/poralis9/FireFly.git
cd FireFly
cargo build --release
.\target\release\firefly.exe
```

## 자주 쓰는 단축키

| 하는 일 | 키 |
| --- | --- |
| 새 문서 · 열기 · 저장 · 다른 이름으로 저장 | Ctrl+N · Ctrl+O · Ctrl+S · Ctrl+Shift+S |
| 인쇄 · 끝내기 | Ctrl+P · Ctrl+Q |
| 되돌리기 · 다시 실행 | Ctrl+Z · Ctrl+Y |
| 찾기 · 바꾸기 · 다음/이전 찾기 | Ctrl+F · Ctrl+H · F3 / Shift+F3 |
| 글자 모양 · 문단 모양 · 스타일 · 쪽 설정 | Alt+L · Alt+T · F6 · F7 |
| 표 · 그림 · 각주 · 수식 | Ctrl+Alt+T · Ctrl+Alt+I · Ctrl+Alt+F · Ctrl+Alt+M |
| 쪽 나누기 · 단 나누기 | Ctrl+Enter · Ctrl+Shift+Enter |
| 메뉴 열기 | F10 |

## 라이선스

[GPL-3.0-or-later](LICENSE)

## 문제 신고

[Issues](https://github.com/poralis9/FireFly/issues)
