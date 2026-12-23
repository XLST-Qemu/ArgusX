<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX 로고">

# ArgusX

**빠르고 군더더기 없이, 고급 사용자를 위한 네이티브 Windows 작업 관리자**

[简体中文](README.md) · [繁體中文](README.zh-TW.md) · [English](README.en.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [日本語](README.ja.md) · **한국어** · [Français](README.fr.md) · [Русский](README.ru.md)

[![플랫폼](https://img.shields.io/static/v1?label=%ED%94%8C%EB%9E%AB%ED%8F%BC&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![라이선스](https://img.shields.io/static/v1?label=%EB%9D%BC%EC%9D%B4%EC%84%A0%EC%8A%A4&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](LICENSE)

[주요 기능](#features) · [다운로드](#download) · [소스에서 빌드](#build-from-source) · [바로 가기 키](#keyboard-shortcuts) · [문서](#documentation)

</div>

<br>

<img src="docs/images/screenshot-en-black.png" width="1000" alt="OLED 순수 검정 테마의 ArgusX 프로세스 페이지. 앱별 그룹, 상단 리소스 개요, 프로세스 세부 정보 표시.">

<br>

**ArgusX**는 순수하고 빠른 시스템 진단과 프로세스 관리에 집중한 네이티브 Windows 작업 관리자로, 오픈 소스 [Argus](https://github.com/Ray-lea/Argus)(`AGPL-3.0-or-later`)에서 파생·발전했습니다. Rust로 Windows 네이티브 API를 직접 호출하고 GPUI Kit 네이티브 컴포넌트로 구축했으며, 낮은 오버헤드와 높은 프레임률을 유지하면서 스케줄러 제어, DPC/ISR 지연 분석, VRAM 진단, 메모리 정리와 메모리 가드, 메모리 타이밍, XLST-ACE 연동, 4-in-1 프로세스 인스펙터, 3단계 시작 프로그램 관리를 제공합니다.

## ✨ 주요 기능

### 🚀 ArgusX만의 강화 기능

> 아래 기능은 Argus 대비 ArgusX의 추가·강화 기능입니다. 모든 스크린샷은 내장 OLED 순수 검정 테마로 촬영했으며, UI는 영어입니다.

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/governor-en.png" width="390" alt="스케줄러 페이지: XLST-ACE 연동, 프로필 슬롯, 프로세스별 규칙 및 거버넌스 로그"><br><b>스케줄러 및 게임 모드</b>: 4개의 프로필 슬롯과 프로세스별 규칙(우선순위, 선호도, CPU Sets, 효율 모드, I/O·메모리 우선순위, Job Object 하드 CPU/메모리 상한, 조건부 지연 트리거, 코어 격리와 선호도 마스크). 3단계 ProBalance, 게임 모드 무손실 롤백, 드라이런, 거버넌스 로그를 제공하며 XLST-ACE를 감지해 충돌 시 양보하거나 원클릭으로 연동합니다.</td>
<td width="50%" valign="top"><img src="docs/images/features/dpc-en.gif" width="390" alt="DPC 지연 페이지: 실시간 ISR, DPC, Timer DPC, Threaded DPC 및 스케줄러 웨이크 지연"><br><b>DPC / ISR 지연</b>: 페이지가 보이는 동안 ETW 추적을 자동 예열하고 ISR, DPC, Timer DPC, Threaded DPC, 스케줄러 웨이크 지연을 실시간 표시합니다. 드라이버·루틴별 원인 귀속, 경고/심각 임계값, 이벤트 통계, 기록, DPC/Timer Fix 바로가기를 제공하며 페이지를 떠나면 수집을 중지합니다.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/vram-en.gif" width="390" alt="VRAM 페이지: 구성 분석, 추세 그래프, 프로세스별 추세 및 피크"><br><b>VRAM 진단</b>: 외장 GPU와 통합 GPU 공유 예산을 자동으로 파악하고 VRAM 구성 분석, 페이지 내 추세와 피크 표시, 프로세스별 추세·피크(기본 접힘), 안전한 VRAM 해제, 압박 알림, 관심 프로세스 연동을 제공합니다.</td>
<td width="50%" valign="top"><img src="docs/images/features/memory-en.gif" width="390" alt="메모리 정리 페이지: 메모리 구성, 정리 프리셋, 정리 항목 및 메모리 가드"><br><b>메모리 정리 및 메모리 가드</b>: 물리 메모리 구성과 회수 가능 캐시 개요, 완만/심층/작업 집합만/사용자 지정 프리셋, 항목별 정리 대상과 위험 표시. 메모리 가드는 지속적인 고사용 시 백그라운드 작업 집합을 자동으로 트림하며, 수위/타이머 자동 정리, 단축키 원키 해제, XLST-ACE 양보를 지원합니다.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/memory-timing-en.png" width="390" alt="메모리 타이밍 페이지: 주파수, 타이밍, PMIC 및 모듈 정보"><br><b>메모리 타이밍</b>: DDR5 SPD/PMIC와 AMD UMC 정보를 읽어 메모리 주파수, FCLK/UCLK, 기본·보조 타이밍, 리프레시·3차 타이밍, PMIC 전압/전류/전력, DRAM·모듈 정보, 온도 상태를 표시하며 원클릭 새로고침과 원시 데이터 보기를 제공합니다.</td>
<td width="50%" valign="top"><img src="docs/images/features/processes-en.gif" width="390" alt="프로세스 페이지: 앱, 프로세스 트리, 목록 보기 전환 및 검색"><br><b>프로세스 관리 및 4-in-1 인스펙터</b>: 앱/프로세스 트리/목록 보기, Windows/병음 이름 정렬, 브라우저 자식 프로세스 설명, 다중 선택과 일괄 작업, 종료 전 확인, Esc 최소화, 최대 100개 관심 프로세스, 프로세스 트리맵. 4-in-1 인스펙터에서 스레드, DLL 모듈, 가상 메모리 매핑, 대기 체인(교착/멈춘 창 감지)을 확인하고 작업 집합 트림과 IFEO 무오버헤드 프로그램 차단을 지원합니다.</td>
</tr>
</table>

### 🧩 더 많은 독점·강화 기능

<table>
<tr>
<td width="50%" valign="top"><b>3단계 시작 프로그램 관리</b><br>로그인 항목·서비스·예약 작업을 한곳에서 관리. 32/64비트 레지스트리, 시작 폴더, 앱 패키지, 자동 시작 서비스(재부팅 후 원래 시작 유형 기억), 트리거 열이 있는 예약 작업을 지원하며 누락 파일 감지와 원클릭 복구를 제공합니다.</td>
<td width="50%" valign="top"><b>서비스·연결·USB 장치</b><br>서비스 페이지 병음 머리글 점프, 연결 페이지 포트 검색·연결 끊기, 디스크 페이지 USB 연결 속도와 USB 브리지 NVMe 상태.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>작업 관리자 교체</b><br>시스템 작업 관리자를 교체하고 Ctrl+Shift+Esc에 응답하며 보호 디렉터리의 단일 파일 누락 감지와 원클릭 복구를 지원합니다.</td>
<td width="50%" valign="top"><b>경량 네이티브 트레이 및 외관</b><br>CPU 사용량을 실시간 표시하는 네이티브 Win32 트레이 아이콘과 오른쪽 클릭 메뉴, 트레이 아이콘 숨기기, 라이트/다크/OLED 순수 검정, Mica 소재, 9개 UI 언어.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>구성 가능한 업데이트 및 선택적 권한</b><br>`resources/app.json`에서 자체 저장소와 Minisign 공개 키를 설정(미설정 시 완전 오프라인). 선택적 권한 서비스를 켜면 기본 UI를 승격하지 않고 시스템 작업을 수행합니다.</td>
<td width="50%" valign="top"><b>세부 개선</b><br>오른쪽 클릭 규칙·우선순위 변경, 다중 선택과 일괄 작업, 브라우저 자식 프로세스 설명, 종료 전 확인, Esc 최소화, 서비스 병음 머리글 검색, 최대 100개 관심 프로세스, 프로세스 트리맵, Windows/병음 이름 정렬, 트레이 아이콘 숨기기, 예약 작업 트리거 열 등.</td>
</tr>
</table>

### 🪟 기본 기능

프로세스, 성능, 기록, 파일 잠금, 연결, 서비스, 시작 프로그램, 설정, 정보 페이지가 기본 기능을 제공하며 검색, 정렬, 다중 선택, 일괄 작업, 프로세스 트리 종료, 라이트/다크/OLED 순수 검정 테마, 9개 UI 언어를 지원합니다.

## 📦 다운로드

[GitHub Releases](https://github.com/XLST-Qemu/ArgusX/releases)에 있습니다.

| 파일 | 설명 |
| --- | --- |
| `ArgusX_<version>_x64-setup.exe` / `ArgusX_<version>_arm64-setup.exe` | **설치 버전(권장).** 모든 사용자를 위해 `Program Files`에 설치하며, 설치와 업데이트에 관리자 권한 승인이 필요합니다. 앱 내 업데이트를 지원합니다. |
| `ArgusX_<version>_x64.exe` / `ArgusX_<version>_arm64.exe` | **포터블 버전.** 단일 실행 파일로 바로 실행하며 설치 버전과 설정 및 기록을 공유합니다. 자동 업데이트는 지원하지 않습니다. |
| `SHA256SUMS.txt` | 배포 파일의 SHA-256 체크섬. |

[코드 서명 정책](#code-signing-policy) · [개인정보 처리방침(영어)](PRIVACY.md#english)

<a id="system-requirements"></a>

## 💻 시스템 요구 사항

- **운영 체제**: Windows 10 22H2(빌드 19045) 이상 및 Windows 11, x64 및 ARM64 아키텍처 지원
- **그래픽**: DirectX 11을 지원하는 그래픽 장치 및 드라이버

검증된 Windows 버전, 기능 차이와 권한 요구 사항은 [호환 범위](docs/guide/hardware-data.md#系统兼容范围)(중국어)를 참고하세요.

<a id="build-from-source"></a>

## 🔧 소스에서 빌드

빌드 전 준비할 환경:

- Rust `stable-x86_64-pc-windows-msvc` 또는 `stable-aarch64-pc-windows-msvc` 툴체인(1.100.0 이상)
- Node.js 26.13.1 이상의 26.x(또는 24.22.3 이상의 24.x LTS) 및 pnpm 12.18.0
- Visual Studio Build Tools(‘C++를 사용한 데스크톱 개발’ 워크로드 선택)

저장소 루트 디렉터리에서 PowerShell로 실행합니다.

```powershell
.\start.bat           # 개발 모드: Rust와 리소스 변경 시 자동 빌드·재시작, 빌드 실패 시 기존 인스턴스 유지
.\start.bat build     # 릴리스 빌드: target\release\argusx.exe 생성
```

코드 검사, 설치 프로그램 패키징, 캐시 정리 등 자세한 명령은 [개발 가이드](docs/development/README.md)(중국어)를 참고하세요.

<a id="keyboard-shortcuts"></a>

## 🔑 바로 가기 키

| 작업 | 키 |
| --- | --- |
| 페이지 전환 | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>8</kbd> |
| 다음 / 이전 페이지 | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| 프로세스 검색 | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| 새로 고침 일시 중지 | <kbd>Ctrl</kbd> 키를 누르는 동안 일시 중지, 떼면 재개(프로세스·성능 페이지) |
| 세부 정보 열기 | <kbd>Enter</kbd> |
| 작업 끝내기 | <kbd>Alt</kbd>+<kbd>E</kbd> 또는 <kbd>Delete</kbd>(<kbd>Shift</kbd>+<kbd>Delete</kbd>는 확인 생략) |
| 창 표시 또는 숨기기(전역) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

전체 목록은 **설정 → 바로 가기 키 → 바로 가기 키 보기**에서 확인할 수 있으며, 자세한 조작 방법은 [사용 가이드](docs/guide/README.md)(중국어)를 참고하세요.

<a id="documentation"></a>

## 📚 문서

| 문서 | 내용 요약 |
| --- | --- |
| [시작하기](docs/start/quick-start.md) | 빠른 시작, ArgusX 소개, 설치 및 업데이트, Windows 작업 관리자와의 비교 |
| [사용 가이드](docs/guide/README.md) | 화면과 조작, 트레이 상주와 바로 가기 키, 설정 안내, 하드웨어 데이터 출처와 제한 |
| [개발 가이드](docs/development/README.md) | 개발 환경과 명령, 빌드와 캐시 구조, 성능 기준선과 측정 방법 |
| [아키텍처](docs/architecture/README.md) | 시스템 계층과 데이터 흐름, 기술 스택 선택, 모듈별 역할 |
| [디자인](docs/design/README.md) | 디자인 원칙, 그래프 애니메이션 구현, 창 모양과 재질 |
| [알려진 문제](docs/known-issues.md) | 현재 버전의 알려진 제한 사항 |
| [업데이트 기록](changelog/ko-KR.md) | 버전별 상세 변경 사항 |

## 🤝 기여하기

이슈 제보와 Pull Request를 환영합니다. 참여하기 전에 [기여 가이드](.github/CONTRIBUTING.md)(중국어)를 먼저 읽어 주세요. 보안 취약점은 [보안 정책](.github/SECURITY.md)(중국어)에 따라 비공개로 제보해 주세요.

<a id="roadmap"></a>

## 🧭 로드맵

완료된 마일스톤과 전체 계획은 [로드맵](docs/roadmap.md)(중국어)에 정리되어 있습니다. 현재 진행 중이거나 계획된 주요 작업은 다음과 같습니다.

- [ ] **하드웨어 센서 확장**: 공식 PawnIO 드라이버를 바탕으로 일반 소비자용 하드웨어의 센서 지원 범위 확대([현재 지원 범위](docs/guide/hardware-data.md)(중국어) 참고)
- [ ] **바로 가기 키 확장**: 왼쪽·오른쪽 보조 키 구분, 보조 키만으로 이루어진 조합 또는 일반 키 두 개 조합 지원

## 🙏 감사의 글

ArgusX는 다음 오픈 소스 프로젝트를 바탕으로 만들어졌습니다.

| 프로젝트 | 용도 |
| --- | --- |
| [Argus](https://github.com/Ray-lea/Argus) | Upstream Windows Task Manager (`AGPL-3.0-or-later`, © 2026 Argus contributors) |
| [GPUI Kit](https://gpui-kit.com/) | 네이티브 데스크톱 구성 요소, 창, 표, 그래프 |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows 네이티브 API용 Rust 바인딩 |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | 개발 검사 및 Windows 패키징 |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) 등 Rust crate | 직렬화, 네트워크 요청 등 기반 기능 |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | 선택 사항인 커널 센서에 사용하는 서명된 드라이버와 수집 모듈 |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | AMD SMU 테이블 등 CPU 레지스터 구조 참고 자료 |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | GPU 텔레메트리 인터페이스 |

모든 타사 구성 요소와 라이선스 고지는 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)에 있습니다.

<a id="license"></a>

## 📄 라이선스

ArgusX는 자유 소프트웨어이며, [GNU Affero General Public License](LICENSE) 제3판 또는 이후 버전(`AGPL-3.0-or-later`)에 따라 배포됩니다.

<div align="center">
<br>
<sub>ArgusX · Windows 작업 관리자 · © 2026 Argus contributors</sub>
</div>
