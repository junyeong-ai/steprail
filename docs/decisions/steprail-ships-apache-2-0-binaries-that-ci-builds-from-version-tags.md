---
id: steprail-decision-steprail-ships-apache-2-0-binaries-that-ci-builds-from-version-tags
title: Steprail ships Apache-2.0 binaries that CI builds from version tags
status: accepted
created: 2026-12-05
---

# Steprail은 CI가 버전 태그에서 빌드한 Apache-2.0 바이너리로 낸다

## Context

메인테이너가 2026-12-05에 정했다. 저장소를 공개 저장소에 올린 뒤 메인테이너가 이렇게 물었다.

> 그리고 ci 기반으로 릴리즈 빌드도 필요하진 않을까?

2026-11-29에는 메인테이너가 이 저장소에 CI와 릴리스를 두는 대신 소스에서 빌드하는 길을 골랐다. 그 결정은 네트워크의 결정과 함께
[steprail-leaves-the-network-to-the-organization.md](steprail-leaves-the-network-to-the-organization.md)에 있었고, 기계가 늘어 소스에서
설치하는 일이 부담이 되면 다시 열기로 했다. 이 기록이 그 결정을 바꾸었다.

- 보인 답: "소스 빌드와 운영자 빌드 (권장)", "이 저장소의 CI가 릴리스를 만든다"
- 고른 답: "소스 빌드와 운영자 빌드 (권장)"

그때 Steprail을 쓰려면 이 저장소를 clone하고, `rust-toolchain.toml`이 고정한 Rust 툴체인으로 소스를 빌드해야 했다. Rust를 쓰지 않는 팀의
저장소에는 그것이 가장 큰 문턱이었다. 다른 저장소의 안내는 Steprail을 커밋 해시로 가리켰는데, 모든 빌드가 `steprail --version`에서 `0.1.0`을
냈기 때문이다. 검사는 이 기계의 커밋 훅과 push 전 검사뿐이었고, Linux에서는 돌려 본 적이 없었다. 저장소의 라이선스는 `UNLICENSED`라서,
공개된 코드도 남이 쓸 권리는 없었다.

세션이 물은 질문과 메인테이너가 고른 답은 다음과 같다.

- 질문: "Steprail은 공개 저장소인데 라이선스가 UNLICENSED(LICENSE 파일 없음)다. 이대로면 남은 코드를 보기만 하고 쓰거나 바이너리를 받아
  쓸 권리가 없다. 릴리스 바이너리를 공개로 내기 전에 라이선스를 정할까?"
- 보인 답: "Apache-2.0 (권장)", "MIT", "UNLICENSED로 둔다"
- 고른 답: "Apache-2.0 (권장)"
- 질문: "CI와 릴리스를 어디까지 둘까? 검사 워크플로는 push와 PR마다 Linux와 macOS에서 mise run check를 돌린다. 릴리스 워크플로는 v* 태그에서
  macOS·Linux 바이너리 넷과 체크섬, 출처 증명을 GitHub Release로 낸다."
- 보인 답: "검사와 릴리스, 첫 릴리스까지 (권장)", "워크플로만 두고 릴리스는 나중에", "검사 워크플로만"
- 고른 답: "검사와 릴리스, 첫 릴리스까지 (권장)"

같은 때 메인테이너는 이렇게도 말했다.

> github actions 포함 docker image 나 의존성 라이브러리 까지 모두 최신으로 갱신해

## Decision

1. **Apache-2.0로 낸다.**
2. **CI가 clone과 같은 검사를 돈다.** main에 push할 때와 PR마다 Linux와 macOS에서 `mise run check`를 돌린다. 검사는 mise 작업 한 곳에만
   정의한다.
3. **릴리스는 버전 태그다.** `[workspace.package]`의 `version`을 올린 커밋이 main의 검사를 지나면, 그 커밋에 `v<version>` 태그를 단다.
   릴리스 워크플로는 태그가 그 버전과 다르거나 그 커밋의 검사가 지나지 않았으면 거절한다. 태그의 제목과 본문이 릴리스의 제목과 노트다.
4. **바이너리는 macOS(arm64, x86_64)와 Linux(x86_64, arm64)다.** Linux는 musl로 정적 링크해 배포판의 glibc를 가리지 않는다. 압축 파일마다
   네 실행 파일, SHA-256, GitHub의 빌드 출처 증명을 붙인다.
5. **설치 스크립트와 서명은 두지 않는다.** 사람은 릴리스에서 내려받거나 mise의 `github` 백엔드로 설치한다. 소스 빌드는 다른 길로 남는다.
6. **GitHub Actions는 최신 릴리스의 커밋 SHA로 고정한다.** 워크플로는 `actionlint`와 `zizmor`가 검사한다.

## Consequences

- 다른 저장소의 안내가 Steprail을 커밋이 아니라 버전으로 가리킬 수 있다.
- 릴리스마다 버전을 올리는 커밋이 하나 든다. 기계마다 설치한 버전은 다를 수 있으므로, 한 기계의 단계 도구가 남기고 다른 기계의 단계
  도구가 읽는 형식은 Steprail의 버전과 따로 공개 계약의 버전(`v0` 스키마)을 매긴다. 커밋의 트레일러가 그렇다.
- macOS 바이너리는 서명하지 않았으므로, 브라우저로 받으면 Gatekeeper가 막을 수 있다. 터미널(`gh`, `curl`, mise)로 받으면 막지 않는다.
- CI는 Linux(glibc)에서 시험을 돌리고, 0.2.0의 musl 바이너리는 alpine 컨테이너에서 실행되었다. 그러나 Linux에서 Multica 실행과 로컬
  세션을 돌려 본 적은 아직 없다.

## Alternatives

- **cargo-dist로 워크플로와 설치 스크립트를 만든다.** 쓰이는 길이지만, 실행 파일 넷인 패키지 하나에 비해 생성되는 워크플로와 설정이 크고,
  그것을 다시 만들어 맞추는 일이 따라온다.
- **설치 스크립트를 직접 둔다.** 플랫폼을 가리는 일과 그 시험을 Steprail이 떠안는다. mise와 내려받기로 같은 일이 된다.
- **macOS 서명과 공증을 한다.** Apple 개발자 계정이 있어야 하고, 터미널로 받는 사람에게는 차이가 없다.
- **릴리스 워크플로에서 검사를 다시 돈다.** 같은 커밋의 검사를 두 번 돌린다. 검사 결과를 확인하는 것으로 같은 것을 지킨다.

## What would reopen it

- 브라우저로 내려받아 쓰는 사람이 생겨 Gatekeeper가 문제가 될 때.
- Linux에서 실제로 돌려 본 결과가 CI의 시험과 다를 때.
- Windows에서 쓰려는 사람이 생길 때. 지금의 프로세스 다루기는 unix를 전제한다.
