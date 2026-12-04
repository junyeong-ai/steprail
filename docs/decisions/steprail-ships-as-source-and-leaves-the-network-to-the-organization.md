---
id: steprail-decision-steprail-ships-as-source-and-leaves-the-network-to-the-organization
title: Steprail ships as source and leaves the network to the organization
status: accepted
created: 2026-11-29
---

# Steprail은 소스로 나가고, 네트워크는 조직이 정한다

## Context

메인테이너가 2026-11-29에 정했다. 세션이 forge에 닿는 네트워크 경로를 조직의 프록시와 고정 출구 IP 가운데 어느 쪽으로 안내할지 묻자,
메인테이너는 이렇게 답했다.

> 프록시까지 우리가 다뤄야돼? 그건 조직의 상황으로 알아서 설계하면 되는거 아니야?
> 이것까지 의존성이 있는거야?

세션은 구성 요소가 표준 프록시 변수를 따를 뿐이고, 그 값과 forge의 허용 목록을 통과하는 길은 조직의 네트워크가 정한다고 정리했다. 이어서
개발자 기계에 어떻게 설치할지 묻자, 메인테이너는 이 저장소에 CI와 릴리스를 두는 대신 소스에서 빌드하는 길을 골랐다.

- 보인 답: "소스 빌드와 운영자 빌드 (권장)", "이 저장소의 CI가 릴리스를 만든다"
- 고른 답: "소스 빌드와 운영자 빌드 (권장)"

Steprail에는 서버와 이미지가 없다. 바이너리는 데몬이 도는 기계와 사람이 로컬 세션을 여는 기계에 설치된다. 로컬 세션을 여는 기계는
[people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md](people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md)가
더했다. 단계 도구가 그 세션에서 돌기 때문이다. 처음에는 Multica 워크스페이스에 올리는 플러그인도 소스에서 묶어 냈다.
[steprail-shows-its-work-in-issue-comments-and-builds-no-plugin.md](steprail-shows-its-work-in-issue-comments-and-builds-no-plugin.md)가
플러그인을 뺐다.

## Decision

1. **Steprail은 조직의 네트워크 경로를 정하지 않는다.** 래퍼와 단계 도구, 그리고 그것들이 부르는 git, 에이전트 CLI, `multica` CLI는 표준
   프록시 변수를 따른다. 그 값은 데몬을 띄우는 사람이 데몬의 환경으로, 로컬 세션을 여는 사람이 자기 셸의 환경으로 준다. 이 저장소의
   코드와 문서에는 조직의 프록시, 출구 IP, 허용 목록을 적지 않는다.
2. **Steprail은 소스로 나간다.** 데몬을 돌리는 사람과 로컬 세션을 여는 사람은 이 저장소의 checkout에서 바이너리를 설치한다. 이 저장소는
   배포처를 갖지 않는다.

## Consequences

- 데몬을 돌리는 기계와 로컬 세션을 여는 기계마다 Rust 툴체인이 필요하고, 설치에 빌드 시간이 든다.
- 기계마다 설치한 Steprail의 커밋은 다를 수 있다. 그래서 한 기계의 단계 도구가 남기고 다른 기계의 단계 도구가 읽는 형식은 버전을
  매긴다. 커밋의 트레일러가 그렇다.
- 조직의 프록시, 출구 IP, 허용 목록은 조직이 정하고, 데몬과 로컬 세션의 환경으로 들어온다.

## Alternatives

- **조직의 프록시나 고정 출구 IP를 기준으로 안내한다.** 조직마다 다른 네트워크를 Steprail이 하나로 정하게 된다.
- **이 저장소의 CI가 릴리스를 만든다.** 바이너리를 바로 받을 수 있지만, CI를 새로 두어야 하고 각 기계가 이 저장소의 릴리스에 접근할 권한이
  필요하다. 서명하지 않은 macOS 바이너리는 Gatekeeper가 막는다.

## What would reopen it

- 데몬을 돌리는 기계나 로컬 세션을 여는 기계가 늘어, 소스에서 설치하는 일이 부담이 될 때.
